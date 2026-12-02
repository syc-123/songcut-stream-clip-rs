// 流光播放器 preview. Export counterpart: studio/layers.py (_paint_flow_*) + studio/ass.py.

import { canvas, ctx, video, coverFrame } from "./dom.js";
import { state, mediaDuration, isPlaying, videoIsSelected } from "./state.js";
import { sortedLyrics, activeIndex, scrollCenterIndex, formatTime } from "./project.js";
import { themeColors, fitText, drawCover, drawFill } from "./render-common.js";
import { flowBackground, flowContrast } from "./backgrounds.js";

const layout = window.SongcutLayout;
const hydrogenTheme = window.SongcutHydrogenTheme;
const flowTextCache = window.SongcutFlowTextCache.createFlowTextCache(() => document.createElement("canvas"));

// Blurred copy of the cover / video used as the ambient backdrop.
const backdropCanvas = document.createElement("canvas");
backdropCanvas.width = 960;
backdropCanvas.height = 540;
const backdropCtx = backdropCanvas.getContext("2d");
let cachedBackdropImage = null, cachedBackdropBlur = -1;

function drawBackdrop() {
  const project = state.project;
  const background = flowBackground.frame();
  if (background) {
    drawFill(background, canvas.width, canvas.height, project.flowBackgroundBlur);
    return;
  }
  const source = videoIsSelected() && video.readyState >= 2 ? video : (!videoIsSelected() && state.coverImage ? state.coverImage : null);
  const sw = source && (source.videoWidth || source.naturalWidth);
  const sh = source && (source.videoHeight || source.naturalHeight);
  if (sw && sh) {
    const scale = Math.max(backdropCanvas.width / sw, backdropCanvas.height / sh);
    const cw = backdropCanvas.width / scale;
    const ch = backdropCanvas.height / scale;
    const blur = project.flowAmbientBlur;   // px at 1920x1080; the backdrop is drawn at half size
    if (source !== state.coverImage || cachedBackdropImage !== source || cachedBackdropBlur !== blur) {
      backdropCtx.fillStyle = "#172631";
      backdropCtx.fillRect(0, 0, backdropCanvas.width, backdropCanvas.height);
      backdropCtx.save();
      backdropCtx.filter = `blur(${blur / 2}px) saturate(.75)`;
      backdropCtx.drawImage(source, (sw - cw) / 2, (sh - ch) / 2, cw, ch, 0, 0, backdropCanvas.width, backdropCanvas.height);
      backdropCtx.restore();
      cachedBackdropImage = source === state.coverImage ? source : null;
      cachedBackdropBlur = blur;
    }
    ctx.drawImage(backdropCanvas, 0, 0, canvas.width, canvas.height);
  } else {
    ctx.fillStyle = "#172631";
    ctx.fillRect(0, 0, canvas.width, canvas.height);
  }
  // Colour wash sampled from the cover / video (shared with the hydrogen theme).
  const colors = hydrogenTheme.normalizeSettings(project).hydrogenBackgroundColors;
  const wash = ctx.createLinearGradient(0, 0, canvas.width, canvas.height);
  colors.forEach((color, index) => {
    const rgb = color.slice(1).match(/../g).map(value => parseInt(value, 16));
    wash.addColorStop([0, .56, 1][index], "rgba(" + rgb.join(",") + ",.8)");
  });
  ctx.fillStyle = wash;
  ctx.fillRect(0, 0, canvas.width, canvas.height);
}

/** Positions inside the 进度、时间与播放装饰 element (shared logic with studio/layers.py). */
export function flowProgressGeometry(b, currentSize, remainingSize) {
  const timeBaseline = b.y + 6 + Math.max(currentSize, remainingSize);
  const left = b.x + 10, barWidth = Math.max(0, b.width - 22);
  const bar = timeBaseline + 10;
  return {
    timeBaseline, left, right: b.x + b.width - 12, barWidth, bar,
    // Buttons sit midway between the bar and the bottom of the element (never closer than 40 px).
    controlsY: Math.max(bar + 40, (bar + b.y + b.height) / 2),
    controlsX: [0.1774, 0.4731, 0.7724].map(f => left + barWidth * f)
  };
}

export function drawFlow() {
  ctx.textAlign = "left"; ctx.textBaseline = "alphabetic"; ctx.globalAlpha = 1; ctx.filter = "none";
  const project = state.project;
  const W = canvas.width;
  const H = canvas.height;
  const palette = themeColors();
  const now = state.currentTime;
  const total = mediaDuration();
  const progress = Math.min(1, now / Math.max(total, 1));
  const size = (id, key) => layout.textSize(project, id, key);
  const font = (id, key, weight, scale) => layout.cssFont(project, id, key, weight, scale);
  drawBackdrop();
  const contrast = flowContrast("lyrics");
  const infoContrast = flowContrast("info"), progressContrast = flowContrast("progress"), footerContrast = flowContrast("footer");
  ctx.fillStyle = "rgba(255,255,255,.025)";
  ctx.fillRect(0, 0, W, H);

  layout.drawGroup(ctx, project, "cover", b => {
    // A rectangular area shows the centre of the square picture (no stretching).
    const side = Math.max(b.width, b.height);
    ctx.save();
    ctx.beginPath();
    ctx.roundRect(b.x, b.y, b.width, b.height, 12);
    ctx.clip();
    ctx.fillStyle = "#172631";
    ctx.fillRect(b.x, b.y, b.width, b.height);
    ctx.translate(b.x + (b.width - side) / 2, b.y + (b.height - side) / 2);
    ctx.scale(side / coverFrame.size, side / coverFrame.size);
    drawCover(0, 0, coverFrame.size);
    ctx.restore();
    ctx.save();
    ctx.shadowColor = "rgba(0,0,0,.32)";
    ctx.shadowBlur = 34;
    ctx.shadowOffsetY = 18;
    ctx.strokeStyle = "rgba(255,255,255,.28)";
    ctx.lineWidth = 1;
    ctx.beginPath();
    ctx.roundRect(b.x, b.y, b.width, b.height, 12);
    ctx.stroke();
    ctx.restore();
  });

  layout.drawGroup(ctx, project, "info", b => {
    const inner = Math.max(0, b.width - 20);
    const titleBaseline = b.y + 8 + size("info", "title");
    const lineBaseline = titleBaseline + 14 + Math.max(size("info", "artist"), size("info", "album"));
    ctx.textAlign = "left";
    ctx.fillStyle = infoContrast ? infoContrast.color([255, 255, 255], [21, 28, 36], .95) : "rgba(255,255,255,.82)";
    ctx.font = font("info", "title", 600);
    ctx.fillText(fitText(project.title || "未命名歌曲", inner), b.x + 6, titleBaseline);
    ctx.fillStyle = infoContrast ? infoContrast.color([255, 255, 255], [21, 28, 36], .85) : "rgba(255,255,255,.66)";
    ctx.font = font("info", "artist", 400);
    ctx.fillText(fitText(project.artist || "未填写主播", inner * 360 / 560), b.x + 6, lineBaseline);
    ctx.textAlign = "right";
    ctx.fillStyle = infoContrast ? infoContrast.color([255, 255, 255], [21, 28, 36], .95) : "rgba(255,255,255,.80)";
    ctx.font = font("info", "album", 700);
    ctx.fillText(fitText(project.album || "歌回切片 / SIDE A", inner * 260 / 560), b.x + b.width - 16, lineBaseline);
    ctx.textAlign = "left";
  });

  layout.drawGroup(ctx, project, "lyrics", b => {
    const lines = sortedLyrics(project);
    const scrolling = project.lyricDisplay === "scroll";
    const selected = activeIndex(lines, now);
    const center = scrolling && lines.length ? scrollCenterIndex(lines, now) : selected;
    const activeProgress = scrolling && selected > 0 ? Math.max(0, Math.min(1, center - selected + 1)) : 1;
    const base = scrolling ? Math.floor(center) : selected;
    const frac = scrolling ? center - base : 0;
    // Sizes are for the other lines; the current line is enlarged by 当前歌词放大 (%).
    // 行间距 (%) multiplies the default line distance, which follows the text size.
    const zoom = layout.optionOf(project, "lyrics", "activeScale") / 100;
    const lineSpacing = layout.optionOf(project, "lyrics", "lineSpacing") / 100;
    const activeMain = size("lyrics", "main") * zoom, activeTranslation = size("lyrics", "translation") * zoom;
    const x = b.x + 75, centerY = b.y + b.height / 2 - 20, maxWidth = Math.max(0, b.width - 235);
    const spacing = 148 * activeMain / 39 * lineSpacing, translationGap = 17 * activeMain / 39 + activeTranslation;
    if (!lines.length) {
      ctx.fillStyle = contrast ? contrast.active : palette.empty;
      ctx.font = font("lyrics", "main", 400, zoom * 34 / 39);
      ctx.fillText("导入歌词后，会在这里逐句浮现", x, centerY);
      return;
    }
    for (let offset = -3; offset <= 3; offset++) {
      const index = base + offset;
      if (index < 0 || index >= lines.length) continue;
      const line = lines[index];
      const y = centerY + (offset - frac) * spacing;
      const distance = Math.abs(offset - frac);
      const blur = Math.min(5, distance * 1.35);
      const active = index === selected;
      ctx.globalAlpha = active ? activeProgress : Math.max(.13, 1 - distance * .25);
      ctx.filter = "none";
      ctx.fillStyle = contrast ? (active ? contrast.active : contrast.idle) : (active ? palette.activeText : palette.idleText);
      ctx.font = font("lyrics", "main", active ? 700 : 600, active ? zoom : 1);
      const lyricText = fitText(line.text || "（空白歌词）", maxWidth);
      if (active) ctx.fillText(lyricText, x, y);
      else flowTextCache.draw(ctx, lyricText, x, y, blur);
      if (line.translation) {
        ctx.fillStyle = contrast ? (active ? contrast.activeTranslation : contrast.idleTranslation) : (active ? palette.activeTranslation : palette.idleTranslation);
        ctx.font = font("lyrics", "translation", 400, active ? zoom : 1);
        const translationText = fitText(line.translation, maxWidth);
        if (active) ctx.fillText(translationText, x + 2, y + translationGap);
        else flowTextCache.draw(ctx, translationText, x + 2, y + translationGap, blur);
      }
    }
    ctx.globalAlpha = 1;
    ctx.filter = "none";
  });

  layout.drawGroup(ctx, project, "progress", b => {
    const g = flowProgressGeometry(b, size("progress", "current"), size("progress", "remaining"));
    const tone = (light, alpha) => progressContrast ? progressContrast.color(light, [21, 28, 36], alpha) : `rgba(${light.join(",")},${alpha})`;
    ctx.fillStyle = progressContrast ? progressContrast.color([255, 248, 245], [21, 28, 36], .95) : palette.muted;
    ctx.font = font("progress", "current", 700);
    ctx.fillText(formatTime(now), g.left, g.timeBaseline);
    ctx.textAlign = "right";
    ctx.font = font("progress", "remaining", 700);
    ctx.fillText("−" + formatTime(Math.max(0, total - now)), g.right, g.timeBaseline);
    ctx.textAlign = "left";
    ctx.fillStyle = tone([255, 255, 255], .38);
    ctx.fillRect(g.left, g.bar, g.barWidth, 3);
    ctx.fillStyle = tone([255, 255, 255], .96);
    ctx.fillRect(g.left, g.bar, g.barWidth * progress, 3);
    // Playback decoration: previous / play-pause / next, spread along the bar.
    const [prev, play, next] = g.controlsX, cy = g.controlsY;
    ctx.fillStyle = tone([255, 255, 255], .52);
    ctx.fillRect(prev - 19, cy - 10, 4, 22);
    ctx.beginPath(); ctx.moveTo(prev + 19, cy - 11); ctx.lineTo(prev - 3, cy); ctx.lineTo(prev + 19, cy + 11); ctx.closePath(); ctx.fill();
    ctx.fillStyle = progressContrast ? progressContrast.color([255, 248, 244], [21, 28, 36], 1) : "#fff8f4";
    ctx.beginPath(); ctx.arc(play, cy, 29, 0, Math.PI * 2); ctx.fill();
    ctx.fillStyle = progressContrast ? progressContrast.color([64, 53, 65], [255, 255, 255], 1) : "#403541";
    if (isPlaying()) {
      ctx.fillRect(play - 8, cy - 11, 6, 22); ctx.fillRect(play + 3, cy - 11, 6, 22);
    } else {
      ctx.beginPath(); ctx.moveTo(play - 5, cy - 12); ctx.lineTo(play - 5, cy + 12); ctx.lineTo(play + 12, cy); ctx.closePath(); ctx.fill();
    }
    ctx.fillStyle = tone([255, 255, 255], .92);
    ctx.fillRect(next + 15, cy - 10, 4, 22);
    ctx.beginPath(); ctx.moveTo(next - 19, cy - 11); ctx.lineTo(next + 3, cy); ctx.lineTo(next - 19, cy + 11); ctx.closePath(); ctx.fill();
  });

  layout.drawGroup(ctx, project, "footer", b => {
    ctx.fillStyle = footerContrast ? footerContrast.color([255, 255, 255], [21, 28, 36], .9) : "rgba(255,255,255,.76)";
    ctx.font = font("footer", "footer", 600);
    ctx.fillText(fitText(project.footer || "", Math.max(0, b.width - 15)), b.x + 6, b.y + 10 + size("footer", "footer"));
  });
}
