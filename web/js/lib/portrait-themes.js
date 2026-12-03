// The portrait (1080x1920) themes 沉浸歌词 and 唱机, for the editor: which themes are
// portrait, their canvas size and the backdrop blur setting. The picture itself (and all its
// geometry) is drawn by the renderer (crates/render, crates/core/src/themes/portrait.rs).
(function (root) {
  "use strict";
  const SIZE = Object.freeze({ width: 1080, height: 1920 });
  const PORTRAIT_THEMES = ["immersive-lyrics", "turntable-player"];

  function isPortrait(theme) { return PORTRAIT_THEMES.includes(theme); }
  function canvasSize(theme) { return isPortrait(theme) ? SIZE : { width: 1920, height: 1080 }; }

  /** 沉浸歌词 backdrop blur in px (0-200, default 80). */
  function backdropBlur(project) {
    const value = Number(project?.immersiveBackdropBlur);
    return Number.isFinite(value) ? Math.max(0, Math.min(200, Math.round(value))) : 80;
  }

  const api = { SIZE, PORTRAIT_THEMES, isPortrait, canvasSize, backdropBlur };
  root.SongcutPortrait = api;
  if (typeof module !== "undefined" && module.exports) module.exports = api;
})(typeof window !== "undefined" ? window : globalThis);
