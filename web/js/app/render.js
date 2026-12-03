// drawPreview(): repaint the canvas for the current project and time.
// Call it after any change that affects the picture.
//
// The picture comes from the export's own renderer compiled to WebAssembly (wasm-preview.js),
// so the preview and the exported MP4 are drawn by the same code. The 视频封面 editor
// (cover.js) still draws its own canvas: that picture is exported from the page itself.

import { canvas, el } from "./dom.js";
import { state } from "./state.js";
import { drawCoverPreview } from "./cover.js";
import { renderFrame } from "./wasm-preview.js";

export function hasCustomLayout(project) {
  return window.SongcutLayout.hasCustomLayout(project);
}

/** 16:9 themes draw on 1920x1080, portrait themes on 1080x1920. */
export function syncCanvasSize(theme) {
  const { width, height } = window.SongcutPortrait.canvasSize(theme);
  if (canvas.width !== width || canvas.height !== height) {
    canvas.width = width;
    canvas.height = height;
  }
}

export function drawPreview() {
  const project = state.project;
  if (state.coverMode) {
    drawCoverPreview();
    state.layoutUi?.refresh();
    return;
  }
  syncCanvasSize(project.theme);
  state.layoutUi?.refresh();
  el["layout-export-note"].classList.toggle("hidden", !hasCustomLayout(project));
  renderFrame();
}
