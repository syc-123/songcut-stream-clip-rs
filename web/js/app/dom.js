// Fixed page elements and canvas. Everything here exists once for the page lifetime.

export const canvas = document.getElementById("preview");
export const ctx = canvas.getContext("2d", { alpha: false });
export const audio = document.getElementById("audio-source");
export const video = document.getElementById("video-source");

/** Reference square that cover / video placement is computed against (643 px). */
export const coverFrame = { x: 92, y: 145, size: 643 };

const ids = [
  "project-import", "project-save", "export-png", "export-video", "shutdown-studio", "theme-select",
  "center-record-controls", "center-record-title", "center-record-speed", "center-record-speed-value", "media-input",
  "immersive-controls", "immersive-flow", "immersive-10bit", "immersive-video-backdrop",
  "immersive-backdrop-blur", "immersive-backdrop-blur-value",
  "hydrogen-background-controls", "hydrogen-appearance", "hydrogen-brightness", "hydrogen-brightness-value",
  "hydrogen-gradient-strength", "hydrogen-gradient-strength-value",
  "video-input", "video-name", "cover-input", "media-name", "cover-name", "song-title", "song-artist",
  "song-album", "song-duration", "song-tags", "song-footer", "song-description",
  "lyric-list", "line-count", "add-line", "clear-lyrics", "lyric-offset", "apply-lyric-offset", "lrc-text", "lrc-import",
  "lyric-style-timeline", "lyric-style-scroll",
  "lyrics-file-input", "lyrics-file-name", "prev-line",
  "play-toggle", "next-line", "time-readout", "seek", "save-state",
  "export-status", "cancel-export", "visual-source-video", "visual-source-cover",
  "video-zoom", "video-zoom-value", "video-reset", "visual-help", "remove-cover",
  "vinyl-background-controls", "vinyl-bg-video", "vinyl-bg-image", "vinyl-bg-input", "vinyl-bg-remove", "vinyl-bg-status",
  "vinyl-speed", "vinyl-speed-value", "vinyl-still", "center-record-still",
  "flow-background-controls", "flow-bg-input", "flow-bg-blur", "flow-bg-blur-value", "flow-bg-blur-target", "flow-bg-remove", "flow-bg-status",
  "vinyl-motion-input", "vinyl-motion-blur", "vinyl-motion-blur-value", "vinyl-motion-remove", "vinyl-motion-status",
  "translation-text", "translation-import", "translation-file", "translation-result",
  "export-hint", "layout-export-note", "shutdown-screen", "layout-toolbar-hint", "layout-edit", "canvas-eyebrow"
];

/** el["some-id"] -> element. Missing ids fail loudly at start-up instead of later. */
export const el = Object.fromEntries(ids.map(id => {
  const node = document.getElementById(id);
  if (!node) throw new Error("页面缺少元素 #" + id);
  return [id, node];
}));
