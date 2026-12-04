// drawPreview(): repaint the 16:9 canvas for the current theme and time.
// Call it after any change that affects the picture.

import { canvas, ctx, el } from "./dom.js";
import { state, mediaDuration, isPlaying } from "./state.js";
import { sortedLyrics, parseTime } from "./project.js";
import { drawCover } from "./render-common.js";
import { drawFlow } from "./render-flow.js";
import { drawVinyl } from "./render-vinyl.js";
import { drawImmersive, drawTurntable } from "./render-portrait.js";
import { drawCoverPreview } from "./cover.js";

/** Bundled fonts chosen in the free layout must be loaded before the canvas can use them. */
const requested = new Set();
function ensureLayoutFonts(project) {
  const layout = window.SongcutLayout;
  for (const id of Object.keys(layout.groups(project.theme))) {
    const family = layout.fontOf(project, id);
    if (!family || requested.has(family)) continue;
    requested.add(family);
    for (const weight of [400, 700]) {
      document.fonts.load(`${weight} 40px "${family}"`).then(faces => { if (faces.length) drawPreview(); }).catch(() => {});
    }
  }
}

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
  ensureLayoutFonts(project);
  state.layoutUi?.refresh();
  el["layout-export-note"].classList.toggle("hidden", !hasCustomLayout(project));
  const options = { lines: sortedLyrics(project), seconds: state.currentTime, duration: mediaDuration(), drawCover, parseTime };
  switch (project.theme) {
    case "center-record":
      window.SongcutCenterRecord.draw(ctx, project, options);
      break;
    case "hydrogen-player":
      window.SongcutHydrogenTheme.draw(ctx, project, { ...options, playing: isPlaying() });
      break;
    case "vinyl-player":
      drawVinyl();
      break;
    case "immersive-lyrics":
      drawImmersive();
      break;
    case "turntable-player":
      drawTurntable();
      break;
    default:
      drawFlow();
  }
}
