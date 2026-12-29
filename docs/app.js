(function () {
  "use strict";

  const GITEE_API = "https://gitee.com/api/v5/repos/skyblueee_1024/Canvas-Bridge-PS-Releases/releases/latest";
  const GH_API = "https://api.github.com/repos/skyblueeelabs/Canvas-Bridge-PS/releases/latest";
  const GITEE_BASE = "https://gitee.com/skyblueee_1024/Canvas-Bridge-PS-Releases/releases";
  const GH_BASE = "https://github.com/skyblueeelabs/Canvas-Bridge-PS/releases";
  const THEME_STORAGE_KEY = "cb_site_theme";

  function applyTheme(theme) {
    const isDark = theme === "dark";
    if (isDark) {
      document.documentElement.setAttribute("data-theme", "dark");
    } else {
      document.documentElement.removeAttribute("data-theme");
    }

    const toggleBtn = document.getElementById("themeToggleBtn");
    if (toggleBtn) {
      toggleBtn.textContent = isDark ? "☀ 浅色" : "🌙 深色";
      toggleBtn.setAttribute("aria-label", isDark ? "切换到浅色主题" : "切换到深色主题");
      toggleBtn.setAttribute("aria-pressed", isDark ? "true" : "false");
    }
  }

  function setupThemeToggle() {
    let initialTheme = "light";
    try {
      if (localStorage.getItem(THEME_STORAGE_KEY) === "dark") {
        initialTheme = "dark";
      }
    } catch (_) {
      // 存储受限时回退默认浅色主题
    }

    applyTheme(initialTheme);

    const toggleBtn = document.getElementById("themeToggleBtn");
    if (!toggleBtn) return;

    toggleBtn.addEventListener("click", () => {
      const currentIsDark = document.documentElement.getAttribute("data-theme") === "dark";
      const nextTheme = currentIsDark ? "light" : "dark";
      applyTheme(nextTheme);
      try {
        localStorage.setItem(THEME_STORAGE_KEY, nextTheme);
      } catch (_) {
        // 忽略受限存储写入失败
      }
    });
  }

  function formatSize(bytes) {
    if (!bytes || bytes <= 0) return "";
    return (bytes / (1024 * 1024)).toFixed(2) + " MB";
  }

  async function fetchJsonWithTimeout(url, headers, ms) {
    const ctrl = typeof AbortController !== "undefined" ? new AbortController() : null;
    const timer = ctrl ? setTimeout(() => ctrl.abort(), ms) : null;
    try {
      const res = await fetch(url, { headers, signal: ctrl ? ctrl.signal : undefined });
      if (!res.ok) return null;
      return await res.json();
    } catch (_) {
      return null;
    } finally {
      if (timer) clearTimeout(timer);
    }
  }

  async function hydrateLatestRelease() {
    try {
      // 国内免代理优先走 Gitee Releases API，失败自动回退 GitHub Releases API
      let data = await fetchJsonWithTimeout(GITEE_API, {}, 4500);
      if (!data || !data.tag_name) {
        data = await fetchJsonWithTimeout(GH_API, { Accept: "application/vnd.github+json" }, 6000);
      }
      if (!data || !data.tag_name) return;

      const tag = data.tag_name || "";
      const assets = Array.isArray(data.assets) ? data.assets : [];
      const setupAsset = assets.find(
        (a) => typeof a.name === "string" && a.name.endsWith("-setup.exe")
      );

      const navVer = document.getElementById("navVersion");
      const giteeVer = document.getElementById("giteeVerLabel");
      const githubSize = document.getElementById("githubSizeLabel");
      const btnGithub = document.getElementById("btnGithubDownload");
      const btnGitee = document.getElementById("btnGiteeDownload");
      const navDownload = document.getElementById("navDownloadBtn");
      const latestTag = document.getElementById("latestReleaseTag");
      const latestDate = document.getElementById("latestReleaseDate");

      if (navVer) navVer.textContent = tag;
      if (latestTag) latestTag.textContent = tag;

      const pub = data.published_at || data.created_at;
      if (pub && latestDate) {
        latestDate.textContent = String(pub).slice(0, 10);
      }

      const fileName = setupAsset ? setupAsset.name : `Canvas-Bridge-PS_${tag.replace(/^v/i, "")}_x64-setup.exe`;
      const sizeText = setupAsset && setupAsset.size ? formatSize(setupAsset.size) : "";
      if (giteeVer) giteeVer.textContent = sizeText ? `${tag} · ${sizeText}` : tag;
      if (githubSize) githubSize.textContent = sizeText ? `${tag} · ${sizeText}` : `AGPL-3.0 · ${tag}`;

      const giteeDirect = `${GITEE_BASE}/download/${encodeURIComponent(tag)}/${encodeURIComponent(fileName)}`;
      const githubDirect = `${GH_BASE}/download/${encodeURIComponent(tag)}/${encodeURIComponent(fileName)}`;
      if (btnGitee) btnGitee.setAttribute("href", giteeDirect);
      if (navDownload) navDownload.setAttribute("href", giteeDirect);
      if (btnGithub) btnGithub.setAttribute("href", githubDirect);
    } catch (_) {
      // 网络受限时保留静态默认下载链接
    }
  }

  function setupLightbox() {
    const box = document.getElementById("lightbox");
    const imgEl = document.getElementById("lightboxImg");
    const capEl = document.getElementById("lightboxCaption");
    const closeBtn = document.getElementById("lightboxClose");
    if (!box || !imgEl || !capEl) return;

    function close() {
      box.hidden = true;
      imgEl.src = "";
    }

    document.querySelectorAll("img.zoomable").forEach((img) => {
      img.addEventListener("click", () => {
        imgEl.src = img.getAttribute("src") || "";
        imgEl.alt = img.getAttribute("alt") || "";
        capEl.textContent = img.getAttribute("alt") || "";
        box.hidden = false;
      });
    });

    if (closeBtn) closeBtn.addEventListener("click", close);
    box.addEventListener("click", (e) => {
      if (e.target === box) close();
    });
    document.addEventListener("keydown", (e) => {
      if (e.key === "Escape" && !box.hidden) close();
    });
  }

  setupThemeToggle();
  hydrateLatestRelease();
  setupLightbox();
})();
