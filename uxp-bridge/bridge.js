/*
 * Canvas Bridge PS - Clean-room Minimal Photoshop UXP Bridge
 * Written purely against Adobe Photoshop UXP official public APIs.
 */
(function () {
  "use strict";

  const BRIDGE_BASE = "http://127.0.0.1:27182";
  const BRIDGE_WS = "ws://127.0.0.1:27182/bridge/ws";
  const ps = require("photoshop");
  const uxp = require("uxp");
  const app = ps.app;
  const core = ps.core;
  const action = ps.action;
  const imaging = ps.imaging;
  const lfs = uxp.storage.localFileSystem;
  const formats = uxp.storage.formats;

  const statusDot = document.getElementById("statusDot");
  const statusText = document.getElementById("statusText");
  const docText = document.getElementById("docText");
  const logText = document.getElementById("logText");
  const btnReconnect = document.getElementById("btnReconnect");
  const btnPingDoc = document.getElementById("btnPingDoc");

  let running = true;
  let pollGeneration = 0;
  let activePollAbort = null;
  let retrySleepTimer = null;
  let retrySleepResolve = null;

  function sleepInterruptible(ms) {
    return new Promise((resolve) => {
      retrySleepResolve = resolve;
      retrySleepTimer = setTimeout(() => {
        retrySleepTimer = null;
        retrySleepResolve = null;
        resolve();
      }, ms);
    });
  }

  function wakeReconnect() {
    if (retrySleepTimer) {
      clearTimeout(retrySleepTimer);
      retrySleepTimer = null;
    }
    if (retrySleepResolve) {
      const fn = retrySleepResolve;
      retrySleepResolve = null;
      fn();
    }
  }

  function setStatus(state, text) {
    if (statusDot) {
      statusDot.className = "dot" + (state === "ok" ? " ok" : state === "busy" ? " busy" : "");
    }
    if (statusText) statusText.textContent = text;
  }

  function setLog(msg) {
    if (logText) logText.textContent = msg;
  }

  function fetchWithTimeout(url, options, ms, label, externalController) {
    const controller =
      externalController ||
      (typeof AbortController !== "undefined" ? new AbortController() : null);
    const opts = Object.assign({}, options || {});
    if (controller && controller.signal) {
      opts.signal = controller.signal;
    }
    return new Promise((resolve, reject) => {
      let settled = false;
      const timer = setTimeout(() => {
        if (settled) return;
        settled = true;
        if (controller) {
          try { controller.abort(); } catch (_) {}
        }
        reject(new Error(`${label}超时`));
      }, ms);
      Promise.resolve(fetch(url, opts)).then(
        (value) => {
          if (settled) return;
          settled = true;
          clearTimeout(timer);
          resolve(value);
        },
        (err) => {
          if (settled) return;
          settled = true;
          clearTimeout(timer);
          reject(err);
        }
      );
    });
  }

  function toPxExact(val, resolution) {
    const res = Number(resolution) > 0 ? Number(resolution) : 72;
    if (typeof val === "number") return val;
    if (val && typeof val === "object") {
      const num =
        typeof val._value === "number"
          ? val._value
          : typeof val.value === "number"
            ? val.value
            : Number(val);
      if (!Number.isFinite(num)) return 0;
      const unit = String(val._unit || val.unit || "").toLowerCase();
      if (!unit || unit.includes("pixel")) return num;
      if (unit.includes("point") || unit.includes("distance")) return (num * res) / 72;
      if (unit.includes("inch")) return num * res;
      if (unit.includes("centimeter") || unit === "cm") return (num * res) / 2.54;
      if (unit.includes("millimeter") || unit === "mm") return (num * res) / 25.4;
      return num;
    }
    const n = Number(val);
    return Number.isFinite(n) ? n : 0;
  }

  function toPx(val, resolution) {
    return Math.round(toPxExact(val, resolution));
  }

  function readBounds(b, resolution) {
    if (!b) return null;
    const left = toPxExact(b.left, resolution);
    const top = toPxExact(b.top, resolution);
    const right = toPxExact(b.right, resolution);
    const bottom = toPxExact(b.bottom, resolution);
    if (right <= left || bottom <= top) return null;
    return { left, top, right, bottom, width: right - left, height: bottom - top };
  }

  function clampBoundsToDoc(b, docW, docH) {
    const left = Math.max(0, Math.min(docW - 1, Math.round(b.left)));
    const top = Math.max(0, Math.min(docH - 1, Math.round(b.top)));
    const right = Math.max(left + 1, Math.min(docW, Math.round(b.right)));
    const bottom = Math.max(top + 1, Math.min(docH, Math.round(b.bottom)));
    return { left, top, right, bottom, width: right - left, height: bottom - top };
  }

  function getDocSnapshot() {
    const doc = app.activeDocument;
    if (!doc) {
      if (docText) docText.textContent = "当前文档：未打开";
      return { hasDocument: false };
    }
    const resolution = Number(doc.resolution) || 72;
    const width = toPx(doc.width, resolution);
    const height = toPx(doc.height, resolution);
    let selBounds = null;
    try {
      if (doc.selection && doc.selection.bounds) {
        const rawSel = readBounds(doc.selection.bounds, resolution);
        if (rawSel) selBounds = clampBoundsToDoc(rawSel, width, height);
      }
    } catch (_) {
      selBounds = null;
    }
    const title = String(doc.title || "Untitled");
    if (docText) {
      docText.textContent = `文档：${title} (${width}×${height}${selBounds ? " · 有选区" : ""})`;
    }
    return {
      hasDocument: true,
      documentId: doc.id,
      title,
      width,
      height,
      resolution,
      hasSelection: !!selBounds,
      selectionBounds: selBounds
    };
  }

  async function handleCapture(cmdId, payload) {
    const doc = app.activeDocument;
    if (!doc) {
      throw new Error("Photoshop 当前没有打开的文档");
    }
    const mode = (payload && payload.mode) || "auto";
    const maxEdge = Math.max(256, Math.min(4096, Number((payload && payload.maxEdge) || 1536)));
    const snap = getDocSnapshot();
    const contextPaddingPct = Math.max(
      0,
      Math.min(60, Math.round(Number(payload?.contextPaddingPct) || 0))
    );

    let useSelection = false;
    let rawSelBounds = null;
    let srcBounds = { left: 0, top: 0, right: snap.width, bottom: snap.height };
    if (mode === "selection") {
      if (!snap.selectionBounds) {
        throw new Error("当前文档没有活动选区，请先框选区域或切换为整图捕获");
      }
      useSelection = true;
      rawSelBounds = clampBoundsToDoc(snap.selectionBounds, snap.width, snap.height);
      srcBounds = rawSelBounds;
    } else if (mode === "auto" && snap.selectionBounds) {
      useSelection = true;
      rawSelBounds = clampBoundsToDoc(snap.selectionBounds, snap.width, snap.height);
      srcBounds = rawSelBounds;
    }
    if (useSelection && rawSelBounds && contextPaddingPct > 0) {
      const pad = Math.round(
        (Math.max(rawSelBounds.width, rawSelBounds.height) * contextPaddingPct) / 100
      );
      srcBounds = clampBoundsToDoc(
        {
          left: rawSelBounds.left - pad,
          top: rawSelBounds.top - pad,
          right: rawSelBounds.right + pad,
          bottom: rawSelBounds.bottom + pad
        },
        snap.width,
        snap.height
      );
    }

    const srcW = Math.max(1, srcBounds.right - srcBounds.left);
    const srcH = Math.max(1, srcBounds.bottom - srcBounds.top);
    let targetW = srcW;
    let targetH = srcH;
    const longest = Math.max(srcW, srcH);
    if (longest > maxEdge) {
      const scale = maxEdge / longest;
      targetW = Math.max(1, Math.round(srcW * scale));
      targetH = Math.max(1, Math.round(srcH * scale));
    }

    let pixelBytes = null;
    let outW = targetW;
    let outH = targetH;
    let components = 4;
    let selectionBytes = null;
    let maskW = 0;
    let maskH = 0;
    let maskComp = 1;
    let maskImageId = null;

    await core.executeAsModal(async () => {
      const res = await imaging.getPixels({
        documentID: doc.id,
        sourceBounds: srcBounds,
        targetSize: { width: targetW, height: targetH },
        componentSize: 8,
        colorSpace: "RGB",
        applyAlpha: true
      });
      const imgData = res.imageData;
      try {
        outW = imgData.width;
        outH = imgData.height;
        components = imgData.components || 4;
        const raw = await imgData.getData({ chunky: true });
        pixelBytes = new Uint8Array(raw.buffer, raw.byteOffset, raw.byteLength);
      } finally {
        if (typeof imgData.dispose === "function") imgData.dispose();
      }

      if (useSelection) {
        let selImg = null;
        try {
          if (typeof imaging.getSelection === "function") {
            const selRes = await imaging.getSelection({
              documentID: doc.id,
              sourceBounds: srcBounds,
              targetSize: { width: outW, height: outH }
            });
            selImg = selRes && selRes.imageData ? selRes.imageData : selRes;
            if (selImg && typeof selImg.getData === "function") {
              const raw = await selImg.getData({ chunky: true });
              maskW = Number(selImg.width) || outW;
              maskH = Number(selImg.height) || outH;
              maskComp = Number(selImg.components) || 1;
              const rawBytes = new Uint8Array(raw.buffer, raw.byteOffset, raw.byteLength);
              selectionBytes = rawBytes.slice();
            }
          }
        } catch (_) {
          selectionBytes = null;
        } finally {
          if (selImg && typeof selImg.dispose === "function") {
            try { selImg.dispose(); } catch (_) {}
          }
        }
      }
    }, { commandName: "Canvas Bridge 捕获画布" });

    // 模态锁外再上传选区蒙版，失败只降级跳过，不阻塞主捕获
    if (useSelection && selectionBytes && maskW > 0 && maskH > 0) {
      try {
        const comp = maskComp || 1;
        let uploadBytes = selectionBytes;
        let uploadChannels = comp;
        if (comp !== 1 && comp !== 4) {
          const count = Math.floor(selectionBytes.length / comp);
          const gray = new Uint8Array(count);
          for (let i = 0; i < count; i++) {
            gray[i] = selectionBytes[i * comp];
          }
          uploadBytes = gray;
          uploadChannels = 1;
        }
        const maskUp = await fetchWithTimeout(
          `${BRIDGE_BASE}/bridge/upload-mask?width=${maskW}&height=${maskH}&channels=${uploadChannels}`,
          {
            method: "POST",
            headers: { "Content-Type": "application/octet-stream" },
            body: uploadBytes
          },
          30000,
          "上传选区蒙版"
        );
        if (maskUp.ok) {
          const maskJson = await maskUp.json();
          if (maskJson && maskJson.maskImageId) {
            maskImageId = String(maskJson.maskImageId);
          }
        } else {
          setLog(`选区蒙版上传失败（HTTP ${maskUp.status}），已跳过蒙版`);
        }
      } catch (err) {
        const msg = err && err.message ? err.message : String(err);
        setLog(`选区蒙版上传失败：${msg}，已跳过蒙版`);
      }
    }

    const qs = new URLSearchParams({
      cmdId: String(cmdId),
      width: String(outW),
      height: String(outH),
      channels: String(components),
      docWidth: String(snap.width),
      docHeight: String(snap.height),
      left: String(srcBounds.left),
      top: String(srcBounds.top),
      right: String(srcBounds.right),
      bottom: String(srcBounds.bottom),
      isSelection: useSelection ? "1" : "0",
      docTitle: snap.title,
      docId: snap.documentId != null ? String(snap.documentId) : "",
      contextPaddingPct: String(contextPaddingPct)
    });
    if (rawSelBounds) {
      qs.set("selLeft", String(rawSelBounds.left));
      qs.set("selTop", String(rawSelBounds.top));
      qs.set("selRight", String(rawSelBounds.right));
      qs.set("selBottom", String(rawSelBounds.bottom));
    }
    if (maskImageId) {
      qs.set("maskImageId", maskImageId);
    }

    const uploadUrl = `${BRIDGE_BASE}/bridge/upload-capture?${qs.toString()}`;
    let meta = null;
    let lastError = null;
    for (let attempt = 0; attempt < 3 && !meta; attempt++) {
      try {
        const up = await fetchWithTimeout(
          uploadUrl,
          {
            method: "POST",
            headers: { "Content-Type": "application/octet-stream" },
            body: pixelBytes
          },
          30000,
          "上传捕获像素"
        );
        if (up.ok) {
          meta = await up.json();
          break;
        }
        if (up.status === 413) {
          throw new Error("整图像素超过上传上限（HTTP 413），请在桌面端「设置 → 整图上传体积上限」中调高");
        }
        let detail = "";
        try {
          const errBody = await up.json();
          detail = errBody && errBody.error ? `：${errBody.error}` : "";
        } catch (_) {}
        lastError = new Error(`上传捕获像素失败 (HTTP ${up.status})${detail}`);
        if (up.status >= 400 && up.status < 500 && up.status !== 408 && up.status !== 429) {
          break;
        }
      } catch (err) {
        const msg = err && err.message ? err.message : String(err);
        lastError = err instanceof Error ? err : new Error(msg);
        if (msg.includes("HTTP 413")) {
          break;
        }
      }
      if (attempt < 2) {
        await new Promise((resolve) => setTimeout(resolve, 700 * (attempt + 1)));
      }
    }
    if (!meta) {
      throw lastError || new Error("上传捕获像素失败");
    }
    setLog(`已捕获 ${useSelection ? "选区" : "整图"} ${outW}×${outH}`);
    return meta;
  }

  async function handlePlaceImage(payload) {
    let doc = app.activeDocument;
    if (!doc) {
      throw new Error("Photoshop 当前没有打开的文档，无法回贴图层");
    }
    const imageId = payload && payload.imageId;
    if (!imageId) throw new Error("缺少 imageId");
    const layerName = String((payload && payload.layerName) || "Canvas Bridge AI");
    const fitMode = String((payload && payload.fitMode) || "selection");
    const targetBounds = payload && payload.bounds ? payload.bounds : null;
    const expectedDocId =
      payload && typeof payload.expectedDocId === "number" ? payload.expectedDocId : null;
    const preserveAspect = !!(payload && payload.preserveAspect);
    const replaceLayerId =
      payload && typeof payload.replaceLayerId === "number" ? payload.replaceLayerId : null;
    const applyMask = !!(payload && payload.applyMask);
    const maskFeatherPx = Math.max(
      0,
      Math.min(64, Number(payload?.maskFeatherPx ?? 0) || 0)
    );
    const maskImageId = (payload && payload.maskImageId) || null;
    const selectionBounds = (payload && payload.selectionBounds) || null;

    function readBoundsRect(b) {
      if (!b) return null;
      const left = Number(b.left);
      const top = Number(b.top);
      const right = Number(b.right);
      const bottom = Number(b.bottom);
      if (![left, top, right, bottom].every((n) => Number.isFinite(n))) return null;
      if (right <= left || bottom <= top) return null;
      return {
        left: Math.round(left),
        top: Math.round(top),
        right: Math.round(right),
        bottom: Math.round(bottom)
      };
    }

    function boundsMatchWithin(a, b, tol) {
      return !!(
        a &&
        b &&
        Math.abs(a.left - b.left) <= tol &&
        Math.abs(a.top - b.top) <= tol &&
        Math.abs(a.right - b.right) <= tol &&
        Math.abs(a.bottom - b.bottom) <= tol
      );
    }

    if (expectedDocId !== null && doc.id !== expectedDocId) {
      let matched = null;
      try {
        const docs = app.documents || [];
        for (let i = 0; i < docs.length; i++) {
          if (docs[i] && docs[i].id === expectedDocId) {
            matched = docs[i];
            break;
          }
        }
      } catch (_) {}
      if (!matched) {
        throw new Error("原捕获文档已关闭，请切换到目标文档后手动回贴，避免贴错文档");
      }
      await core.executeAsModal(
        async () => {
          app.activeDocument = matched;
        },
        { commandName: "Canvas Bridge 切换目标文档" }
      );
      doc = app.activeDocument;
    }

    const res = await fetchWithTimeout(
      `${BRIDGE_BASE}/bridge/image/${encodeURIComponent(imageId)}`,
      {},
      20000,
      "拉取生成图片"
    );
    if (!res.ok) throw new Error(`拉取生成图片失败 (HTTP ${res.status})`);
    const arrayBuf = await res.arrayBuffer();

    const tempFolder = await lfs.getTemporaryFolder();
    const safeName = `cb_place_${Date.now()}.png`;
    const file = await tempFolder.createFile(safeName, { overwrite: true });
    await file.write(arrayBuf, { format: formats.binary });
    const token = lfs.createSessionToken(file);

    const docRes = Number(doc.resolution) || 72;
    const docW = toPx(doc.width, docRes);
    const docH = toPx(doc.height, docRes);
    let placedLayerId = null;
    let placedBounds = null;
    let targetBox = null;
    let deltaInfo = null;
    let placedAboveLayerName = null;
    let maskApplied = false;
    let maskMode = "none";
    let maskError = null;

    // 预取兜底蒙版原始字节，避免在 executeAsModal 内阻塞等待网络 I/O
    let maskRawBuf = null;
    let maskFetchError = null;
    let maskOrigW = 0;
    let maskOrigH = 0;
    if (
      applyMask &&
      maskImageId &&
      fitMode === "selection" &&
      targetBounds &&
      targetBounds.right > targetBounds.left &&
      targetBounds.bottom > targetBounds.top
    ) {
      const preDesired = clampBoundsToDoc(targetBounds, docW, docH);
      const preW = preDesired.right - preDesired.left;
      const preH = preDesired.bottom - preDesired.top;
      if (preW > 0 && preH > 0) {
        try {
          const maskRes = await fetchWithTimeout(
            `${BRIDGE_BASE}/bridge/mask-raw/${encodeURIComponent(maskImageId)}?w=${preW}&h=${preH}`,
            {},
            15000,
            "拉取选区蒙版"
          );
          if (maskRes.ok) {
            maskRawBuf = await maskRes.arrayBuffer();
            const ow = Number(maskRes.headers.get("X-CB-Mask-Orig-Width"));
            const oh = Number(maskRes.headers.get("X-CB-Mask-Orig-Height"));
            maskOrigW = Number.isFinite(ow) ? ow : 0;
            maskOrigH = Number.isFinite(oh) ? oh : 0;
          } else {
            maskFetchError = `HTTP ${maskRes.status}`;
          }
        } catch (err) {
          maskFetchError = err && err.message ? err.message : String(err);
        }
      }
    }

    function findLayerInTree(targetId, container) {
      const list = container && container.layers ? container.layers : [];
      for (let i = 0; i < list.length; i++) {
        const item = list[i];
        if (!item) continue;
        if (item.id === targetId) {
          return { parent: container, index: i, layer: item };
        }
        if (item.layers && item.layers.length > 0) {
          const nested = findLayerInTree(targetId, item);
          if (nested) return nested;
        }
      }
      return null;
    }

    async function ensureDirectlyAboveAnchor(placedId, anchorId) {
      if (placedId == null || anchorId == null || placedId === anchorId) return false;
      const curDoc = app.activeDocument;
      if (!curDoc) return false;
      const placedInfo = findLayerInTree(placedId, curDoc);
      const anchorInfo = findLayerInTree(anchorId, curDoc);
      if (!placedInfo || !anchorInfo) return false;
      if (placedInfo.parent === anchorInfo.parent && placedInfo.index === anchorInfo.index - 1) {
        return true;
      }
      const placeBefore =
        (ps.constants &&
          ps.constants.ElementPlacement &&
          ps.constants.ElementPlacement.PLACEBEFORE) ||
        "placeBefore";
      try {
        // 仅调整图层层级与父级组归属，不改变图片位置、尺寸、透明度、混合模式及其他图层
        await Promise.resolve(placedInfo.layer.move(anchorInfo.layer, placeBefore));
      } catch (_) {}
      const afterPlaced = findLayerInTree(placedId, curDoc);
      const afterAnchor = findLayerInTree(anchorId, curDoc);
      return !!(
        afterPlaced &&
        afterAnchor &&
        afterPlaced.parent === afterAnchor.parent &&
        afterPlaced.index === afterAnchor.index - 1
      );
    }

    async function scaleLayerInPlace(scaleX, scaleY) {
      // 仅执行缩放（offset 固定为 0，彻底规避非 72 DPI 文档下 batchPlay transform offset 的 DPI 乘数偏移 Bug）
      await action.batchPlay(
        [
          {
            _obj: "transform",
            _target: [{ _ref: "layer", _enum: "ordinal", _value: "targetEnum" }],
            freeTransformCenterState: { _enum: "quadCenterState", _value: "QCSAverage" },
            offset: {
              _obj: "offset",
              horizontal: { _unit: "pixelsUnit", _value: 0 },
              vertical: { _unit: "pixelsUnit", _value: 0 }
            },
            width: { _unit: "percentUnit", _value: scaleX },
            height: { _unit: "percentUnit", _value: scaleY },
            linked: false,
            interfaceIconFrameDimmed: { _enum: "interpolationType", _value: "bicubicAutomatic" }
          }
        ],
        {}
      );
    }

    async function moveLayerPixels(layer, dx, dy) {
      if (Math.abs(dx) < 0.25 && Math.abs(dy) < 0.25) return;
      if (typeof layer.translate === "function") {
        try {
          await layer.translate(dx, dy);
          return;
        } catch (_) {}
      }
      // 兜底：若 DOM translate 不可用，按 72/docRes 修正 batchPlay move 偏移
      const factor = 72 / docRes;
      await action.batchPlay(
        [
          {
            _obj: "move",
            _target: [{ _ref: "layer", _enum: "ordinal", _value: "targetEnum" }],
            to: {
              _obj: "offset",
              horizontal: { _unit: "pixelsUnit", _value: dx * factor },
              vertical: { _unit: "pixelsUnit", _value: dy * factor }
            }
          }
        ],
        {}
      );
    }

    await core.executeAsModal(async () => {
      // 在暂存选区或置入之前，先记录用户当前选中的最上方图层（多选时 activeLayers[0] 为最靠上的选中图层）
      const preActiveLayers = doc.activeLayers ? Array.from(doc.activeLayers) : [];
      const anchorLayer = preActiveLayers.length > 0 ? preActiveLayers[0] : null;
      const anchorLayerId = anchorLayer ? anchorLayer.id : null;
      const anchorLayerName = anchorLayer ? String(anchorLayer.name || "") : null;

      // 若当前存在活动选区，先暂存到临时通道并取消选区，防止 placeEvent 受选区蒙版/中心偏移干扰，结束后原样恢复
      const tmpChanName = `__cb_sel_${Date.now()}`;
      const hadPreSelection = !!(doc.selection && doc.selection.bounds);
      let savedSelection = false;
      let createdTempChannel = false;
      let preSelBounds = null;
      if (hadPreSelection) {
        const preB = readBounds(doc.selection.bounds, docRes);
        if (preB) {
          preSelBounds = {
            left: Math.round(preB.left),
            top: Math.round(preB.top),
            right: Math.round(preB.right),
            bottom: Math.round(preB.bottom)
          };
        }
        try {
          await action.batchPlay(
            [
              {
                _obj: "duplicate",
                _target: [{ _ref: "channel", _property: "selection" }],
                name: tmpChanName
              }
            ],
            {}
          );
          createdTempChannel = true;
          savedSelection = true;
        } catch (_) {
          savedSelection = false;
        }
        if (createdTempChannel) {
          try {
            await action.batchPlay(
              [
                {
                  _obj: "set",
                  _target: [{ _ref: "channel", _property: "selection" }],
                  to: { _enum: "ordinal", _value: "none" }
                }
              ],
              {}
            );
          } catch (_) {}
        }
      }

      try {
        // 暂存选区通道可能改变当前焦点，若存在目标锚点图层则先无副作用切回该图层（不改动其可见性）
        if (savedSelection && anchorLayerId != null) {
          try {
            await action.batchPlay(
              [
                {
                  _obj: "select",
                  _target: [{ _ref: "layer", _id: anchorLayerId }],
                  makeVisible: false
                }
              ],
              {}
            );
          } catch (_) {}
        }

        await action.batchPlay(
          [
            {
              _obj: "placeEvent",
              null: { _path: token, _kind: "local" },
              freeTransformCenterState: { _enum: "quadCenterState", _value: "QCSAverage" },
              offset: {
                _obj: "offset",
                horizontal: { _unit: "pixelsUnit", _value: 0 },
                vertical: { _unit: "pixelsUnit", _value: 0 }
              }
            }
          ],
          {}
        );

        const layer = app.activeDocument.activeLayers && app.activeDocument.activeLayers[0];
        if (!layer) return;
        placedLayerId = layer.id;
        try { layer.name = layerName; } catch (_) {}

        let desired = null;
        if (
          fitMode === "selection" &&
          targetBounds &&
          targetBounds.right > targetBounds.left &&
          targetBounds.bottom > targetBounds.top
        ) {
          desired = clampBoundsToDoc(targetBounds, docW, docH);
        } else if (fitMode === "canvas") {
          desired = { left: 0, top: 0, right: docW, bottom: docH, width: docW, height: docH };
        }
        targetBox = desired;

        if (desired) {
          const wantW = desired.right - desired.left;
          const wantH = desired.bottom - desired.top;
          const wantCx = desired.left + wantW / 2;
          const wantCy = desired.top + wantH / 2;

          // 第 1 步：纯缩放（不含位移）
          let cur = readBounds(layer.boundsNoEffects || layer.bounds, docRes);
          if (cur && cur.width > 0 && cur.height > 0) {
            let scaleX = (wantW / cur.width) * 100;
            let scaleY = (wantH / cur.height) * 100;
            if (preserveAspect) {
              const uniform = Math.min(scaleX, scaleY);
              scaleX = uniform;
              scaleY = uniform;
            }
            if (Math.abs(scaleX - 100) > 0.05 || Math.abs(scaleY - 100) > 0.05) {
              await scaleLayerInPlace(scaleX, scaleY);
            }

            // 尺寸二次微调（仅非等比精确贴合时，消除智能对象大幅缩放后的 1–3px 像素网格取整残差）
            cur = readBounds(layer.boundsNoEffects || layer.bounds, docRes);
            if (!preserveAspect && cur && cur.width > 0 && cur.height > 0) {
              if (Math.abs(cur.width - wantW) >= 1 || Math.abs(cur.height - wantH) >= 1) {
                const fineX = (wantW / cur.width) * 100;
                const fineY = (wantH / cur.height) * 100;
                await scaleLayerInPlace(fineX, fineY);
              }
            }

            // 第 2 步：闭环自适应像素平移（最多 4 轮，实测步进比例并校正至 0px 误差，完全免疫 DPI 差异）
            let gainX = 1;
            let gainY = 1;
            for (let iter = 0; iter < 4; iter++) {
              const before = readBounds(layer.boundsNoEffects || layer.bounds, docRes);
              if (!before) break;
              const errX = preserveAspect
                ? wantCx - (before.left + before.width / 2)
                : desired.left - before.left;
              const errY = preserveAspect
                ? wantCy - (before.top + before.height / 2)
                : desired.top - before.top;
              if (Math.abs(errX) < 0.5 && Math.abs(errY) < 0.5) {
                break;
              }
              const reqX = errX / gainX;
              const reqY = errY / gainY;
              await moveLayerPixels(layer, reqX, reqY);
              const after = readBounds(layer.boundsNoEffects || layer.bounds, docRes);
              if (!after) break;
              const movedX = after.left - before.left;
              const movedY = after.top - before.top;
              if (Math.abs(reqX) >= 1 && Math.abs(movedX) >= 0.5) {
                const gx = movedX / reqX;
                if (gx > 0.05 && gx < 50) gainX = gx;
              }
              if (Math.abs(reqY) >= 1 && Math.abs(movedY) >= 0.5) {
                const gy = movedY / reqY;
                if (gy > 0.05 && gy < 50) gainY = gy;
              }
            }
          }

          // 仅调整图层层级归属至当前选中图层正上方（含同图层组内），保持位置、尺寸、透明度与混合模式不变
          if (anchorLayerId != null) {
            const aligned = await ensureDirectlyAboveAnchor(layer.id, anchorLayerId);
            if (aligned && anchorLayerName) {
              placedAboveLayerName = anchorLayerName;
            }
          }

          // 可选无损替换：若用户开启“替换上次图层”，先归位新图层再删除旧的 AI 图层，避免反复抽卡堆积废图层
          if (replaceLayerId != null && replaceLayerId !== layer.id) {
            try {
              const oldInfo = findLayerInTree(replaceLayerId, app.activeDocument);
              if (oldInfo && oldInfo.layer && typeof oldInfo.layer.delete === "function") {
                await Promise.resolve(oldInfo.layer.delete());
              }
            } catch (_) {}
          }

          // 非破坏性选区蒙版：完全不影响上方 0px 精准缩放/平移与图层层级
          if (applyMask) {
            try {
              const expectedSel =
                readBoundsRect(selectionBounds) || readBoundsRect(targetBounds);
              const activeSelectionMatches = !!(
                savedSelection &&
                preSelBounds &&
                boundsMatchWithin(preSelBounds, expectedSel, 2)
              );
              let fastPathError = null;
              let savedMaskError = null;
              let activeSelectionTried = false;

              const tryActiveSelectionMask = async () => {
                if (activeSelectionTried || !activeSelectionMatches) return;
                activeSelectionTried = true;
                try {
                  await action.batchPlay(
                    [
                      {
                        _obj: "select",
                        _target: [{ _ref: "layer", _id: layer.id }],
                        makeVisible: false
                      },
                      {
                        _obj: "set",
                        _target: [{ _ref: "channel", _property: "selection" }],
                        to: { _ref: "channel", _name: tmpChanName }
                      }
                    ],
                    {}
                  );
                  await action.batchPlay(
                    [
                      {
                        _obj: "make",
                        _target: [
                          { _ref: "channel", _enum: "channel", _value: "mask" }
                        ],
                        using: {
                          _enum: "userMaskEnabled",
                          _value: "revealSelection"
                        }
                      }
                    ],
                    {}
                  );
                  maskApplied = true;
                  maskMode = "active-selection";
                } catch (fastErr) {
                  fastPathError = fastErr;
                }
              };

              const savedMaskUsable = !!(
                maskImageId &&
                maskRawBuf &&
                maskRawBuf.byteLength >= wantW * wantH &&
                typeof imaging.createImageDataFromBuffer === "function" &&
                typeof imaging.putLayerMask === "function"
              );
              const maskWasDownscaled =
                maskOrigW > 0 &&
                maskOrigH > 0 &&
                (maskOrigW < wantW || maskOrigH < wantH);
              const preferActiveSelection =
                activeSelectionMatches && (!savedMaskUsable || maskWasDownscaled);

              if (preferActiveSelection) {
                await tryActiveSelectionMask();
              }

              if (!maskApplied && savedMaskUsable) {
                let savedMaskCreated = false;
                let maskImgData = null;
                try {
                  await action.batchPlay(
                    [
                      {
                        _obj: "select",
                        _target: [{ _ref: "layer", _id: layer.id }],
                        makeVisible: false
                      },
                      {
                        _obj: "make",
                        _target: [
                          { _ref: "channel", _enum: "channel", _value: "mask" }
                        ],
                        using: { _enum: "userMaskEnabled", _value: "hideAll" }
                      }
                    ],
                    {}
                  );
                  savedMaskCreated = true;
                  maskImgData = await imaging.createImageDataFromBuffer(
                    new Uint8Array(maskRawBuf),
                    {
                      width: wantW,
                      height: wantH,
                      components: 1,
                      colorSpace: "Grayscale",
                      colorProfile: "Gray Gamma 2.2"
                    }
                  );
                  await imaging.putLayerMask({
                    documentID: doc.id,
                    layerID: layer.id,
                    imageData: maskImgData,
                    targetBounds: { left: desired.left, top: desired.top },
                    replace: false
                  });
                  maskApplied = true;
                  maskMode = "saved-mask";
                } catch (savedErr) {
                  savedMaskError = savedErr;
                  if (savedMaskCreated) {
                    try {
                      await action.batchPlay(
                        [
                          {
                            _obj: "delete",
                            _target: [
                              { _ref: "channel", _enum: "channel", _value: "mask" }
                            ]
                          }
                        ],
                        {}
                      );
                    } catch (_) {}
                  }
                } finally {
                  if (maskImgData && typeof maskImgData.dispose === "function") {
                    try { maskImgData.dispose(); } catch (_) {}
                  }
                }
              }

              if (!maskApplied) {
                await tryActiveSelectionMask();
              }

              if (!maskApplied) {
                const rect = readBoundsRect(selectionBounds);
                if (rect && hadPreSelection && !savedSelection) {
                  // 原有选区未能成功暂存到临时通道：保留用户当前选区，绝不覆盖或取消
                } else if (rect) {
                  await action.batchPlay(
                    [
                      {
                        _obj: "select",
                        _target: [{ _ref: "layer", _id: layer.id }],
                        makeVisible: false
                      },
                      {
                        _obj: "set",
                        _target: [{ _ref: "channel", _property: "selection" }],
                        to: {
                          _obj: "rectangle",
                          top: { _unit: "pixelsUnit", _value: rect.top },
                          left: { _unit: "pixelsUnit", _value: rect.left },
                          bottom: { _unit: "pixelsUnit", _value: rect.bottom },
                          right: { _unit: "pixelsUnit", _value: rect.right }
                        }
                      },
                      {
                        _obj: "make",
                        _target: [
                          { _ref: "channel", _enum: "channel", _value: "mask" }
                        ],
                        using: {
                          _enum: "userMaskEnabled",
                          _value: "revealSelection"
                        }
                      }
                    ],
                    {}
                  );
                  maskApplied = true;
                  maskMode = "bounds-rect";
                  if (!hadPreSelection) {
                    try {
                      await action.batchPlay(
                        [
                          {
                            _obj: "set",
                            _target: [{ _ref: "channel", _property: "selection" }],
                            to: { _enum: "ordinal", _value: "none" }
                          }
                        ],
                        {}
                      );
                    } catch (_) {}
                  }
                } else if (fastPathError) {
                  maskError = fastPathError && fastPathError.message
                    ? fastPathError.message
                    : String(fastPathError);
                } else if (savedMaskError) {
                  maskError = savedMaskError && savedMaskError.message
                    ? savedMaskError.message
                    : String(savedMaskError);
                } else if (maskFetchError) {
                  maskError = `蒙版拉取失败: ${maskFetchError}`;
                }
              }

              if (maskApplied && maskFeatherPx > 0) {
                await action.batchPlay(
                  [
                    {
                      _obj: "set",
                      _target: [
                        { _ref: "layer", _enum: "ordinal", _value: "targetEnum" }
                      ],
                      to: {
                        _obj: "layer",
                        userMaskFeather: { _unit: "pixelsUnit", _value: maskFeatherPx }
                      }
                    }
                  ],
                  {}
                );
              }
            } catch (err) {
              maskError = err && err.message ? err.message : String(err);
              setLog(`蒙版应用失败（图层回贴不受影响）：${maskError}`);
            }
          }

          const finalB = readBounds(layer.boundsNoEffects || layer.bounds, docRes);
          if (finalB) {
            placedBounds = {
              left: Math.round(finalB.left),
              top: Math.round(finalB.top),
              right: Math.round(finalB.right),
              bottom: Math.round(finalB.bottom),
              width: Math.round(finalB.width),
              height: Math.round(finalB.height)
            };
            deltaInfo = {
              dx: Math.round(
                preserveAspect
                  ? (finalB.left + finalB.width / 2) - (desired.left + wantW / 2)
                  : finalB.left - desired.left
              ),
              dy: Math.round(
                preserveAspect
                  ? (finalB.top + finalB.height / 2) - (desired.top + wantH / 2)
                  : finalB.top - desired.top
              ),
              dw: Math.round(finalB.width - wantW),
              dh: Math.round(finalB.height - wantH)
            };
          }
        } else if (anchorLayerId != null) {
          // 居中模式（无缩放/平移）同样归位到当前选中图层正上方
          const aligned = await ensureDirectlyAboveAnchor(layer.id, anchorLayerId);
          if (aligned && anchorLayerName) {
            placedAboveLayerName = anchorLayerName;
          }
        }
      } finally {
        if (savedSelection) {
          try {
            await action.batchPlay(
              [
                {
                  _obj: "set",
                  _target: [{ _ref: "channel", _property: "selection" }],
                  to: { _ref: "channel", _name: tmpChanName }
                }
              ],
              {}
            );
          } catch (_) {}
        }
        if (createdTempChannel) {
          try {
            await action.batchPlay(
              [
                {
                  _obj: "delete",
                  _target: [{ _ref: "channel", _name: tmpChanName }]
                }
              ],
              {}
            );
          } catch (_) {}
        }
      }
    }, { commandName: "Canvas Bridge 精准回贴图层" });

    try { await file.delete(); } catch (_) {}
    setLog(`已回贴图层：${layerName}`);
    return {
      ok: true,
      layerId: placedLayerId,
      layerName,
      placedAboveLayerName,
      docResolution: docRes,
      targetBounds: targetBox,
      actualBounds: placedBounds,
      delta: deltaInfo,
      maskApplied,
      maskMode,
      maskFeatherPx,
      maskError: maskError || null
    };
  }

  let activeWs = null;
  let wsPingTimer = null;
  let docPushTimer = null;
  let lastDocSig = "";

  function docSignature(snap) {
    if (!snap || !snap.hasDocument) return "none";
    const b = snap.selectionBounds;
    return [
      snap.documentId,
      snap.title,
      snap.width,
      snap.height,
      snap.hasSelection ? 1 : 0,
      b ? `${b.left},${b.top},${b.right},${b.bottom}` : ""
    ].join("|");
  }

  async function pushDocSnapshot(force) {
    const snap = getDocSnapshot();
    const sig = docSignature(snap);
    if (!force && sig === lastDocSig) return;
    lastDocSig = sig;
    if (activeWs && activeWs.readyState === 1) {
      try {
        activeWs.send(JSON.stringify({ type: "doc", doc: snap }));
        return;
      } catch (_) {}
    }
    try {
      await fetchWithTimeout(
        `${BRIDGE_BASE}/bridge/doc-event`,
        {
          method: "POST",
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify({ doc: snap })
        },
        3000,
        "推送文档状态"
      );
    } catch (_) {}
  }

  function scheduleDocPush() {
    if (docPushTimer) clearTimeout(docPushTimer);
    docPushTimer = setTimeout(() => {
      docPushTimer = null;
      pushDocSnapshot(false);
    }, 80);
  }

  function installPsEventListeners() {
    if (!action || typeof action.addNotificationListener !== "function") return;
    const events = [
      "select",
      "set",
      "make",
      "open",
      "close",
      "hostFocusChanged",
      "delete",
      "crop",
      "canvasSize",
      "imageSize"
    ];
    try {
      action.addNotificationListener(events, () => {
        // 若正在等待重连桌面端，PS 有任何交互/切焦点时立即唤醒重连，无需等待退避计时
        if (!activeWs) wakeReconnect();
        scheduleDocPush();
      });
    } catch (_) {}
  }

  async function executeBridgeCommand(msg) {
    setStatus("busy", `执行：${msg.action}`);
    let ok = true;
    let data = null;
    let errText = null;
    try {
      if (msg.action === "get_doc_info") {
        data = getDocSnapshot();
      } else if (msg.action === "capture") {
        data = await handleCapture(msg.id, msg.payload || {});
      } else if (msg.action === "place_image") {
        data = await handlePlaceImage(msg.payload || {});
      } else {
        throw new Error(`未知桥接命令: ${msg.action}`);
      }
    } catch (err) {
      ok = false;
      errText = err && err.message ? err.message : String(err);
      setLog(`失败：${errText}`);
    }
    if (activeWs && activeWs.readyState === 1) {
      try {
        activeWs.send(
          JSON.stringify({
            type: "reply",
            id: msg.id,
            ok,
            data: ok ? data : null,
            error: ok ? null : errText
          })
        );
      } catch (_) {
        await replyCommand(msg.id, ok, data, errText);
      }
    } else {
      await replyCommand(msg.id, ok, data, errText);
    }
    setStatus("ok", "已连接桌面端");
  }

  async function replyCommand(id, ok, data, error) {
    await fetchWithTimeout(
      `${BRIDGE_BASE}/bridge/reply`,
      {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({
          id,
          ok,
          data: ok ? data : null,
          error: ok ? null : String(error || "Unknown error")
        })
      },
      10000,
      "回传结果"
    );
  }

  function connectWebSocketOnce(gen) {
    if (typeof WebSocket === "undefined") {
      return Promise.resolve(false);
    }
    return new Promise((resolve) => {
      let opened = false;
      let done = false;
      const finish = (everOpened) => {
        if (done) return;
        done = true;
        if (wsPingTimer) {
          clearInterval(wsPingTimer);
          wsPingTimer = null;
        }
        if (activeWs === ws) activeWs = null;
        resolve(everOpened);
      };
      let ws = null;
      try {
        ws = new WebSocket(BRIDGE_WS);
      } catch (_) {
        finish(false);
        return;
      }
      const openTimeout = setTimeout(() => {
        if (!opened) {
          try { ws.close(); } catch (_) {}
          finish(false);
        }
      }, 1200);

      ws.onopen = () => {
        clearTimeout(openTimeout);
        if (gen !== pollGeneration) {
          try { ws.close(); } catch (_) {}
          finish(false);
          return;
        }
        opened = true;
        activeWs = ws;
        setStatus("ok", "已实时连接桌面端");
        pushDocSnapshot(true);
        wsPingTimer = setInterval(() => {
          if (ws.readyState === 1) {
            try { ws.send(JSON.stringify({ type: "ping" })); } catch (_) {}
          }
        }, 12000);
      };

      ws.onmessage = (ev) => {
        if (gen !== pollGeneration) return;
        try {
          const msg = JSON.parse(String(ev.data || ""));
          if (!msg || msg.type === "pong" || !msg.id) return;
          executeBridgeCommand(msg);
        } catch (_) {}
      };

      ws.onerror = () => {
        clearTimeout(openTimeout);
      };

      ws.onclose = () => {
        clearTimeout(openTimeout);
        finish(opened);
      };
    });
  }

  async function checkDesktopHealth() {
    try {
      const res = await fetchWithTimeout(`${BRIDGE_BASE}/bridge/health`, {}, 600, "健康检查");
      return !!res && res.ok;
    } catch (_) {
      return false;
    }
  }

  async function pollLoop(gen) {
    let missCount = 0;
    let httpConnected = false;
    while (running && gen === pollGeneration) {
      // 优先建立全双工 WebSocket（<15ms 实时选区推送 + 零延迟指令下发）
      const usedWs = await connectWebSocketOnce(gen);
      if (gen !== pollGeneration) return;
      if (usedWs) {
        missCount = 0;
        httpConnected = false;
        setStatus("idle", "等待桌面端重连...");
        await sleepInterruptible(250);
        continue;
      }

      // 先做 600ms 快速健康探测：若桌面端未启动，直接短退避重试，避免连续撞击 2 次拒绝端口耗时 5~6s
      const serverAlive = await checkDesktopHealth();
      if (gen !== pollGeneration) return;
      if (!serverAlive) {
        httpConnected = false;
        missCount += 1;
        setStatus("idle", "等待桌面端启动...");
        const delay = missCount <= 8 ? 350 : missCount <= 20 ? 600 : 900;
        await sleepInterruptible(delay);
        continue;
      }

      // 桌面端在线但 WS 握手未成功，自动回退 HTTP 长轮询（首包 initial=true 毫秒级确认连接）
      missCount = 0;
      try {
        const snap = getDocSnapshot();
        const ctrl = typeof AbortController !== "undefined" ? new AbortController() : null;
        activePollAbort = ctrl;
        const res = await fetchWithTimeout(
          `${BRIDGE_BASE}/bridge/poll`,
          {
            method: "POST",
            headers: { "Content-Type": "application/json" },
            body: JSON.stringify({ doc: snap, initial: !httpConnected })
          },
          24000,
          "桥接轮询",
          ctrl
        );
        if (activePollAbort === ctrl) activePollAbort = null;
        if (gen !== pollGeneration) return;
        if (!res.ok) throw new Error(`HTTP ${res.status}`);
        httpConnected = true;
        setStatus("ok", "已连接桌面端");
        const msg = await res.json();
        if (!msg || !msg.id) continue;
        await executeBridgeCommand(msg);
      } catch (_) {
        if (gen !== pollGeneration) return;
        httpConnected = false;
        setStatus("idle", "等待桌面端启动...");
        await sleepInterruptible(450);
      }
    }
  }

  function restartPoll() {
    pollGeneration += 1;
    wakeReconnect();
    if (activeWs) {
      try { activeWs.close(); } catch (_) {}
      activeWs = null;
    }
    if (activePollAbort) {
      try { activePollAbort.abort(); } catch (_) {}
      activePollAbort = null;
    }
    setStatus("idle", "正在重连...");
    pollLoop(pollGeneration);
  }

  if (btnReconnect) btnReconnect.addEventListener("click", restartPoll);
  if (btnPingDoc) btnPingDoc.addEventListener("click", () => {
    const s = getDocSnapshot();
    pushDocSnapshot(true);
    setLog(s.hasDocument ? `已刷新：${s.title} (${s.width}×${s.height})` : "未检测到打开的文档");
  });

  installPsEventListeners();
  getDocSnapshot();
  pollLoop(pollGeneration);
})();
