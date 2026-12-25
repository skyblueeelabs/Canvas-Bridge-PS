/*
 * Canvas Bridge PS - Clean-room Minimal Photoshop UXP Bridge
 * Written purely against Adobe Photoshop UXP official public APIs.
 */
(function () {
  "use strict";

  const BRIDGE_BASE = "http://127.0.0.1:27182";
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

  function toPx(val) {
    if (typeof val === "number") return Math.round(val);
    if (val && typeof val._value === "number") return Math.round(val._value);
    if (val && typeof val.value === "number") return Math.round(val.value);
    return Number(val) || 0;
  }

  function readBounds(b) {
    if (!b) return null;
    const left = toPx(b.left);
    const top = toPx(b.top);
    const right = toPx(b.right);
    const bottom = toPx(b.bottom);
    if (right <= left || bottom <= top) return null;
    return { left, top, right, bottom, width: right - left, height: bottom - top };
  }

  function getDocSnapshot() {
    const doc = app.activeDocument;
    if (!doc) {
      if (docText) docText.textContent = "当前文档：未打开";
      return { hasDocument: false };
    }
    let selBounds = null;
    try {
      if (doc.selection && doc.selection.bounds) {
        selBounds = readBounds(doc.selection.bounds);
      }
    } catch (_) {
      selBounds = null;
    }
    const width = toPx(doc.width);
    const height = toPx(doc.height);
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
      resolution: Number(doc.resolution) || 72,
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

    let useSelection = false;
    let srcBounds = { left: 0, top: 0, right: snap.width, bottom: snap.height };
    if (mode === "selection") {
      if (!snap.selectionBounds) {
        throw new Error("当前文档没有活动选区，请先框选区域或切换为整图捕获");
      }
      useSelection = true;
      srcBounds = {
        left: snap.selectionBounds.left,
        top: snap.selectionBounds.top,
        right: snap.selectionBounds.right,
        bottom: snap.selectionBounds.bottom
      };
    } else if (mode === "auto" && snap.selectionBounds) {
      useSelection = true;
      srcBounds = {
        left: snap.selectionBounds.left,
        top: snap.selectionBounds.top,
        right: snap.selectionBounds.right,
        bottom: snap.selectionBounds.bottom
      };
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
    }, { commandName: "Canvas Bridge 捕获画布" });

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
      docId: snap.documentId != null ? String(snap.documentId) : ""
    });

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

    const docW = toPx(doc.width);
    const docH = toPx(doc.height);
    let placedLayerId = null;

    await core.executeAsModal(async () => {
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
      if (fitMode === "selection" && targetBounds && targetBounds.right > targetBounds.left && targetBounds.bottom > targetBounds.top) {
        desired = targetBounds;
      } else if (fitMode === "canvas") {
        desired = { left: 0, top: 0, right: docW, bottom: docH };
      }

      if (desired) {
        const cur = readBounds(layer.boundsNoEffects || layer.bounds);
        if (cur && cur.width > 0 && cur.height > 0) {
          const wantW = desired.right - desired.left;
          const wantH = desired.bottom - desired.top;
          let scaleX = (wantW / cur.width) * 100;
          let scaleY = (wantH / cur.height) * 100;
          if (preserveAspect) {
            const uniform = Math.min(scaleX, scaleY);
            scaleX = uniform;
            scaleY = uniform;
          }
          const curCx = cur.left + cur.width / 2;
          const curCy = cur.top + cur.height / 2;
          const wantCx = desired.left + wantW / 2;
          const wantCy = desired.top + wantH / 2;
          const dx = wantCx - curCx;
          const dy = wantCy - curCy;

          await action.batchPlay(
            [
              {
                _obj: "transform",
                _target: [{ _ref: "layer", _enum: "ordinal", _value: "targetEnum" }],
                freeTransformCenterState: { _enum: "quadCenterState", _value: "QCSAverage" },
                offset: {
                  _obj: "offset",
                  horizontal: { _unit: "pixelsUnit", _value: dx },
                  vertical: { _unit: "pixelsUnit", _value: dy }
                },
                width: { _unit: "percentUnit", _value: scaleX },
                height: { _unit: "percentUnit", _value: scaleY },
                interfaceIconFrameDimmed: { _enum: "interpolationType", _value: "bicubicAutomatic" }
              }
            ],
            {}
          );
        }
      }
    }, { commandName: "Canvas Bridge 回贴图层" });

    try { await file.delete(); } catch (_) {}
    setLog(`已回贴图层：${layerName}`);
    return { ok: true, layerId: placedLayerId, layerName };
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

  async function pollLoop(gen) {
    while (running && gen === pollGeneration) {
      try {
        const snap = getDocSnapshot();
        const ctrl = typeof AbortController !== "undefined" ? new AbortController() : null;
        activePollAbort = ctrl;
        const res = await fetchWithTimeout(
          `${BRIDGE_BASE}/bridge/poll`,
          {
            method: "POST",
            headers: { "Content-Type": "application/json" },
            body: JSON.stringify({ doc: snap })
          },
          28000,
          "桥接轮询",
          ctrl
        );
        if (activePollAbort === ctrl) activePollAbort = null;
        if (gen !== pollGeneration) return;
        if (!res.ok) throw new Error(`HTTP ${res.status}`);
        setStatus("ok", "已连接桌面端");
        const msg = await res.json();
        if (!msg || !msg.id) continue;

        setStatus("busy", `执行：${msg.action}`);
        try {
          let result = null;
          if (msg.action === "get_doc_info") {
            result = getDocSnapshot();
          } else if (msg.action === "capture") {
            result = await handleCapture(msg.id, msg.payload || {});
          } else if (msg.action === "place_image") {
            result = await handlePlaceImage(msg.payload || {});
          } else {
            throw new Error(`未知桥接命令: ${msg.action}`);
          }
          await replyCommand(msg.id, true, result, null);
        } catch (err) {
          const errText = err && err.message ? err.message : String(err);
          setLog(`失败：${errText}`);
          await replyCommand(msg.id, false, null, errText);
        }
        setStatus("ok", "已连接桌面端");
      } catch (_) {
        if (gen !== pollGeneration) return;
        setStatus("idle", "等待桌面端启动...");
        await new Promise((r) => setTimeout(r, 1500));
      }
    }
  }

  function restartPoll() {
    pollGeneration += 1;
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
    setLog(s.hasDocument ? `已刷新：${s.title} (${s.width}×${s.height})` : "未检测到打开的文档");
  });

  getDocSnapshot();
  pollLoop(pollGeneration);
})();
