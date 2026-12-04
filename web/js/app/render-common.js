// Drawing helpers shared by the theme renderers.

import { ctx, video } from "./dom.js";
import { state, videoIsSelected } from "./state.js";

const { getVideoPlacement } = window.SongcutVideoFrame;

// Colours used by the canvas preview. Export colours live in studio/common.py (PALETTES).
const VINYL = {
  muted: "#c7d5ed", empty: "#d7e4f2",
  activeText: "#fffaf4", idleText: "#c9d5e7", activeTranslation: "#eef3fc", idleTranslation: "#aabbd5",
  coverStart: "#1e3765", coverMiddle: "#9c554b", coverEnd: "#e4c49c", coverRing: "rgba(255,244,224,.65)",
  coverText: "#fff7e9", coverBorder: "rgba(255,244,224,.70)"
};
export const PALETTES = {
  "flow-player": {
    muted: "#e0d3d4", empty: "#e1d6d6",
    activeText: "#fffaf7", idleText: "rgba(255,248,245,.72)", activeTranslation: "rgba(255,248,245,.82)", idleTranslation: "rgba(255,248,245,.5)",
    coverStart: "#553a50", coverMiddle: "#98677d", coverEnd: "#d0a19b", coverRing: "rgba(255,245,238,.5)",
    coverText: "#fff6f0", coverBorder: "rgba(255,255,255,.75)"
  },
  "vinyl-player": VINYL,
  "hydrogen-player": { ...VINYL, coverStart: "#14283b", coverMiddle: "#293d4c", coverEnd: "#594636",
    coverBorder: "rgba(239,241,243,.3)", coverText: "#eff1f3" },
  "center-record": VINYL,
  "immersive-lyrics": VINYL,
  "turntable-player": VINYL
};

export function themeColors() {
  return PALETTES[state.project.theme] || PALETTES["flow-player"];
}

export function timeFont(size) {
  return "700 " + size + "px Consolas, 'Microsoft YaHei', monospace";
}

/** Shorten `value` with "…" so it fits `maxWidth` in the current ctx font. */
export function fitText(value, maxWidth) {
  let text = String(value || "");
  while (text && ctx.measureText(text).width > maxWidth) text = text.slice(0, -1);
  return text === String(value || "") ? text : text + "…";
}

/** Paint the cover area: the selected video frame or cover image, or a placeholder. */
export function drawCover(x, y, size) {
  ctx.fillStyle = "#172631";
  ctx.fillRect(x, y, size, size);
  const useVideo = videoIsSelected() && video.readyState >= 2;
  const source = useVideo ? video : state.coverImage;
  const palette = themeColors();
  if (source) {
    const width = source.videoWidth || source.naturalWidth;
    const height = source.videoHeight || source.naturalHeight;
    if (width && height) {
      try {
        const transform = useVideo ? state.project.videoTransform : state.project.coverTransform;
        const placement = getVideoPlacement(width, height, size, transform);
        ctx.save();
        try {
          ctx.beginPath();
          ctx.rect(x, y, size, size);
          ctx.clip();
          ctx.drawImage(source, x + placement.dx, y + placement.dy, placement.dw, placement.dh);
        } finally {
          ctx.restore();
        }
      } catch (_) {
        // A source can be between decoded frames; the fallback stays visible.
      }
    }
  } else {
    const gradient = ctx.createLinearGradient(x, y, x + size, y + size);
    gradient.addColorStop(0, palette.coverStart);
    gradient.addColorStop(0.55, palette.coverMiddle);
    gradient.addColorStop(1, palette.coverEnd);
    ctx.fillStyle = gradient;
    ctx.fillRect(x, y, size, size);
    ctx.strokeStyle = palette.coverRing;
    ctx.lineWidth = 7;
    for (let i = 0; i < 4; i++) {
      ctx.beginPath();
      ctx.arc(x + size * .5, y + size * .55, size * (.16 + i * .14), 0, Math.PI * 2);
      ctx.stroke();
    }
    ctx.font = "700 32px Georgia, serif";
    ctx.fillStyle = palette.coverText;
    ctx.textAlign = "center";
    ctx.fillText("COVER ART", x + size / 2, y + size / 2);
    ctx.textAlign = "left";
  }
  ctx.strokeStyle = palette.coverBorder;
  ctx.lineWidth = 2;
  ctx.strokeRect(x - 1, y - 1, size + 2, size + 2);
}

/** Draw a background image/video frame cropped to fill the canvas, optionally blurred. */
export function drawFill(source, width, height, blur = 0) {
  const sw = source.videoWidth || source.width, sh = source.videoHeight || source.height;
  const scale = Math.max(width / sw, height / sh), cw = width / scale, ch = height / scale;
  ctx.drawImage(source, (sw - cw) / 2, (sh - ch) / 2, cw, ch, 0, 0, width, height);
  if (blur > 0) {
    ctx.save();
    ctx.filter = `blur(${blur}px)`;
    ctx.drawImage(source, (sw - cw) / 2, (sh - ch) / 2, cw, ch, 0, 0, width, height);
    ctx.restore();
  }
}
