// Portrait (1080x1920) themes: 沉浸歌词 and 唱机.
// Geometry lives in web/js/lib/portrait-themes.js; export counterpart: studio/portrait.py.
// Every element is a free-layout group (web/layout-schema.json): drawn inside its area,
// in its chosen font and text sizes, then moved / scaled by layout.drawGroup.

import { ctx, coverFrame, video } from "./dom.js";
import { state, mediaDuration, isPlaying, videoIsSelected } from "./state.js";
import { sortedLyrics, parseTime, formatTime } from "./project.js";
import { fitText, drawCover } from "./render-common.js";

const P = window.SongcutPortrait;
const layout = window.SongcutLayout;
const hydrogenTheme = window.SongcutHydrogenTheme;
const vinylTheme = window.SongcutVinylTheme;
const W = P.SIZE.width, H = P.SIZE.height;

// 沉浸歌词 background: the flowing colour field (P.fluidColor) at 1/12 size, scaled up,
// then the blurred cover (when the cover is the picture source) and a faint dither.
const field = document.createElement("canvas");
field.width = P.FLUID_SIZE.width;
field.height = P.FLUID_SIZE.height;
const fieldCtx = field.getContext("2d");
const fieldPixels = fieldCtx.createImageData(field.width, field.height);
let fieldKey = "";

const blurredCover = document.createElement("canvas");
blurredCover.width = W / 2;
blurredCover.height = H / 2;
let blurredKey = "";

// About ±1.5 levels of zero-mean noise ("overlay" with values around middle grey) breaks the
// 8-bit steps of the slow gradient; the export dithers the same way.
const noise = document.createElement("canvas");
noise.width = noise.height = 128;
{
  const n = noise.getContext("2d"), data = n.createImageData(128, 128);
  for (let i = 0; i < data.data.length; i += 4) {
    const value = Math.random() < 0.5 ? 120 : 136;
    data.data[i] = data.data[i + 1] = data.data[i + 2] = value; data.data[i + 3] = 255;
  }
  n.putImageData(data, 0, 0);
}

// Off-screen layer for the non-current lyrics: drawn in the background tint and blurred,
// then feathered per pixel at the lyric area's edges (the export masks that layer's alpha).
const dimLayer = document.createElement("canvas");
dimLayer.width = W;
dimLayer.height = H;
const dimCtx = dimLayer.getContext("2d");

const rgb = hex => hex.slice(1).match(/../g).map(value => parseInt(value, 16));
const mix = (a, b, f) => a.map((v, i) => Math.round(v + (b[i] - v) * f));
const css = (color, alpha = 1) => `rgba(${color.join(",")},${alpha})`;
const sizesOf = (project, id) => Object.fromEntries(Object.keys(layout.groups(project.theme)[id]?.texts || {})
  .map(key => [key, layout.textSize(project, id, key)]));
const fontFor = (project, id, key, weight = 400, scale = 1) => layout.cssFont(project, id, key, weight, scale);
const immersiveColors = project => hydrogenTheme.displayColors({ ...project, hydrogenAppearance: "dark" }).map(rgb);

/** Picture blurred behind everything: the playing video (when it is the picture source and
 *  "用视频画面做模糊背景" is on) or the cover image. */
function backdropSource(project) {
  if (videoIsSelected()) {
    return project.immersiveVideoBackdrop !== false && video.readyState >= 2 && video.videoWidth
      ? { image: video, width: video.videoWidth, height: video.videoHeight, live: true } : null;
  }
  const image = state.coverImage;
  return image ? { image, width: image.naturalWidth, height: image.naturalHeight, live: false } : null;
}

function drawImmersiveBackdrop(project, seconds) {
  const colors = immersiveColors(project);
  const t = project.immersiveFlow === false ? 0 : seconds;
  const key = JSON.stringify([colors, project.immersiveFlow === false ? 0 : Math.round(t * 30)]);
  if (key !== fieldKey) {
    fieldKey = key;
    const { width, height } = field, data = fieldPixels.data;
    for (let y = 0; y < height; y++) {
      for (let x = 0; x < width; x++) {
        const color = P.fluidColor(colors, (x + 0.5) / width, (y + 0.5) / height, t);
        const i = (y * width + x) * 4;
        data[i] = color[0]; data[i + 1] = color[1]; data[i + 2] = color[2]; data[i + 3] = 255;
      }
    }
    fieldCtx.putImageData(fieldPixels, 0, 0);
  }
  ctx.save();
  ctx.imageSmoothingEnabled = true; ctx.imageSmoothingQuality = "high";
  ctx.drawImage(field, 0, 0, W, H);
  const source = backdropSource(project);
  if (source) {
    const blur = P.backdropBlur(project);
    const coverKey = source.live ? `video:${video.currentTime}:${blur}`
      : `${source.image.src.length}:${source.image.src.slice(-64)}:${blur}`;
    if (coverKey !== blurredKey) {
      blurredKey = coverKey;
      const b = blurredCover.getContext("2d"), w = blurredCover.width, h = blurredCover.height;
      // Blurred at half size (blur / 2 px), drawn a little larger than the canvas so the
      // blur has no see-through edges (the export blurs with clamped edges).
      const pad = blur, k = Math.max((w + 2 * pad) / source.width, (h + 2 * pad) / source.height);
      b.clearRect(0, 0, w, h);
      b.save(); b.filter = blur ? `blur(${blur / 2}px)` : "none";
      b.drawImage(source.image, (w - source.width * k) / 2, (h - source.height * k) / 2, source.width * k, source.height * k);
      b.restore();
      b.globalCompositeOperation = "source-atop";   // darkened like the field (P.FLUID_SHADE)
      b.fillStyle = `rgba(0,0,0,${1 - P.FLUID_SHADE})`;
      b.fillRect(0, 0, w, h);
      b.globalCompositeOperation = "source-over";
    }
    ctx.globalAlpha = .45;
    ctx.drawImage(blurredCover, 0, 0, W, H);
  }
  ctx.globalAlpha = 1;
  ctx.globalCompositeOperation = "overlay";
  ctx.fillStyle = ctx.createPattern(noise, "repeat");
  ctx.fillRect(0, 0, W, H);
  ctx.restore();
}

/** The cover in a width x height area: centre of the square picture, rounded corners. */
function drawAreaCover(b, radius) {
  const side = Math.max(b.width, b.height);
  ctx.save();
  ctx.beginPath(); ctx.roundRect(b.x, b.y, b.width, b.height, radius); ctx.clip();
  ctx.fillStyle = "#172631"; ctx.fillRect(b.x, b.y, b.width, b.height);
  ctx.translate(b.x + (b.width - side) / 2, b.y + (b.height - side) / 2);
  ctx.scale(side / coverFrame.size, side / coverFrame.size);
  drawCover(0, 0, coverFrame.size);
  ctx.restore();
}

function drawPlayPause(x, y, scale, color, playing) {
  ctx.fillStyle = color;
  if (playing) {
    ctx.beginPath(); ctx.roundRect(x - 30 * scale, y - 44 * scale, 22 * scale, 88 * scale, 5 * scale); ctx.fill();
    ctx.beginPath(); ctx.roundRect(x + 8 * scale, y - 44 * scale, 22 * scale, 88 * scale, 5 * scale); ctx.fill();
  } else {
    ctx.beginPath(); ctx.moveTo(x - 34 * scale, y - 46 * scale); ctx.lineTo(x - 34 * scale, y + 46 * scale);
    ctx.lineTo(x + 46 * scale, y); ctx.closePath(); ctx.fill();
  }
}

function drawInfo(project, color, artistColor) {
  layout.drawGroup(ctx, project, "info", b => {
    const g = P.infoLayout(project.theme, b, sizesOf(project, "info"));
    ctx.fillStyle = color; ctx.font = fontFor(project, "info", "title", project.theme === "turntable-player" ? 600 : 700);
    ctx.fillText(fitText(project.title || "未命名歌曲", g.width), g.x, g.titleBaseline);
    ctx.fillStyle = artistColor; ctx.font = fontFor(project, "info", "artist");
    ctx.fillText(fitText(project.artist || "未填写主播", g.width), g.x, g.artistBaseline);
  });
}

function drawFooter(project, color) {
  layout.drawGroup(ctx, project, "footer", b => {
    if (!project.footer) return;
    const g = P.footerLayout(b, layout.textSize(project, "footer", "footer"));
    ctx.font = fontFor(project, "footer", "footer");
    ctx.fillStyle = color; ctx.textAlign = "right";
    ctx.fillText(fitText(project.footer, g.width), g.right, g.baseline);
    ctx.textAlign = "left";
  });
}

/** 沉浸歌词: blurred colour backdrop, small cover, big scrolling lyrics with word fill. */
export function drawImmersive() {
  const project = state.project;
  const now = state.currentTime, total = mediaDuration();
  ctx.textAlign = "left"; ctx.textBaseline = "alphabetic"; ctx.globalAlpha = 1; ctx.filter = "none";
  drawImmersiveBackdrop(project, now);

  layout.drawGroup(ctx, project, "cover", b => {
    ctx.save();
    ctx.shadowColor = "rgba(0,0,0,.35)"; ctx.shadowBlur = 24; ctx.shadowOffsetY = 8;
    ctx.fillStyle = "#172631"; ctx.beginPath(); ctx.roundRect(b.x, b.y, b.width, b.height, P.COVER_RADIUS); ctx.fill();
    ctx.restore();
    drawAreaCover(b, P.COVER_RADIUS);
  });
  drawInfo(project, "rgba(255,255,255,.95)", "rgba(255,255,255,.6)");

  layout.drawGroup(ctx, project, "lyrics", b => {
    const L = P.lyricFrame(project.theme, b, sizesOf(project, "lyrics"),
      { activeScale: layout.optionOf(project, "lyrics", "activeScale"), lineSpacing: layout.optionOf(project, "lyrics", "lineSpacing") });
    const zoom = L.activeSize / L.size;
    const activeFont = fontFor(project, "lyrics", "main", 700, zoom), idleFont = fontFor(project, "lyrics", "main", 700);
    const translationFont = fontFor(project, "lyrics", "translation");
    const measure = font => text => { ctx.font = font; return ctx.measureText(text).width; };
    const lines = sortedLyrics(project);
    if (!lines.length) {
      ctx.fillStyle = "rgba(255,255,255,.5)"; ctx.font = idleFont;
      ctx.fillText(fitText("导入歌词后，会在这里逐句显示", L.width), L.x, L.focus + L.ascent);
    }
    const tint = css(P.dimTint(immersiveColors(project)));
    const d = dimCtx;
    d.setTransform(1, 0, 0, 1, 0, 0);
    d.clearRect(0, 0, W, H);
    d.textAlign = "left"; d.textBaseline = "alphabetic";
    const blocks = P.immersiveBlocks(lines, parseTime, measure(activeFont), measure(translationFont), hydrogenTheme.wrapText, L);
    for (const block of P.immersiveLayout(blocks, now, total, L).blocks) {
      const translationY = block.top + block.rows.length * L.row + L.translationOffset;
      // Current share: grey row + white word fill, faded near the area's edges.
      if (block.active > 0.001) {
        ctx.font = activeFont;
        const fills = P.rowFills(block.rows.map(row => ctx.measureText(row).width), block.fill);
        const alpha = block.active * block.edge;
        block.rows.forEach((row, r) => {
          const baseline = block.top + L.ascent + r * L.row;
          ctx.globalAlpha = alpha;
          ctx.fillStyle = "rgba(255,255,255,.4)"; ctx.fillText(row, L.x, baseline);
          if (fills[r] > 0) {
            ctx.save(); ctx.beginPath(); ctx.rect(L.x, block.top + r * L.row, fills[r], L.row); ctx.clip();
            ctx.fillStyle = "#ffffff"; ctx.fillText(row, L.x, baseline); ctx.restore();
          }
        });
        if (block.translation) {
          ctx.globalAlpha = alpha; ctx.font = translationFont; ctx.fillStyle = "rgba(255,255,255,.7)";
          ctx.fillText(block.translation, L.x, translationY);
        }
      }
      // Dim share: background-tinted, blurred, on the additive layer.
      const dim = (1 - block.active) * block.dimAlpha;
      if (dim > 0.001) {
        d.globalAlpha = dim; d.fillStyle = tint;
        d.filter = block.blur > 0.05 ? `blur(${block.blur}px)` : "none";
        d.font = idleFont;
        block.rows.forEach((row, r) => d.fillText(row, L.x, block.top + L.ascent + r * L.row));
        if (block.translation) { d.font = translationFont; d.fillText(block.translation, L.x, translationY); }
      }
    }
    ctx.globalAlpha = 1; ctx.filter = "none";
    d.globalAlpha = 1; d.filter = "none";
    // Feather the dim layer per pixel at the top / bottom of the area, then draw it.
    const feather = d.createLinearGradient(0, L.clipTop, 0, L.clipBottom);
    const span = L.clipBottom - L.clipTop, f = Math.min(0.5, L.fade / span);
    feather.addColorStop(0, "rgba(0,0,0,0)"); feather.addColorStop(f, "rgba(0,0,0,1)");
    feather.addColorStop(1 - f, "rgba(0,0,0,1)"); feather.addColorStop(1, "rgba(0,0,0,0)");
    d.globalCompositeOperation = "destination-in";
    d.fillStyle = feather; d.fillRect(0, L.clipTop, W, span);
    d.globalCompositeOperation = "destination-out";
    d.fillStyle = "#000";
    d.fillRect(0, 0, W, L.clipTop); d.fillRect(0, L.clipBottom, W, H - L.clipBottom);
    d.globalCompositeOperation = "source-over";
    ctx.drawImage(dimLayer, 0, 0);
  });

  layout.drawGroup(ctx, project, "progress", b => {
    const G = P.progressLayout(project.theme, b, sizesOf(project, "progress"));
    const progress = Math.min(1, now / Math.max(total, 1));
    ctx.fillStyle = "rgba(255,255,255,.22)"; ctx.beginPath(); ctx.roundRect(G.x, G.y, G.width, G.height, G.height / 2); ctx.fill();
    ctx.fillStyle = "rgba(255,255,255,.72)"; ctx.fillRect(G.x, G.y, G.width * progress, G.height);
    ctx.fillStyle = "rgba(255,255,255,.55)";
    ctx.font = fontFor(project, "progress", "current"); ctx.fillText(formatTime(now), G.x, G.timeBaseline);
    ctx.font = fontFor(project, "progress", "remaining"); ctx.textAlign = "right";
    ctx.fillText("−" + formatTime(Math.max(0, total - now)), G.x + G.width, G.timeBaseline);
    ctx.textAlign = "left";
  });

  layout.drawGroup(ctx, project, "controls", b => {
    const C = P.controlsLayout(project.theme, b), k = C.scale;
    ctx.fillStyle = "#ffffff";
    for (const [x, dir] of [[C.prev, -1], [C.next, 1]]) {
      for (const shift of [0, 52]) {
        const tip = x + dir * (52 - shift) * k, back = x - dir * shift * k;
        ctx.beginPath(); ctx.moveTo(back, C.y - 30 * k); ctx.lineTo(back, C.y + 30 * k); ctx.lineTo(tip, C.y); ctx.closePath(); ctx.fill();
      }
    }
    drawPlayPause(C.play, C.y, k, "#ffffff", isPlaying());
  });
  drawFooter(project, "rgba(255,255,255,.55)");
}

/** 唱机: light backdrop with a colour tint, silver turntable, spinning cover, one-line lyric. */
export function drawTurntable() {
  const project = state.project, T = P.TURNTABLE;
  const now = state.currentTime, total = mediaDuration();
  ctx.textAlign = "left"; ctx.textBaseline = "alphabetic"; ctx.globalAlpha = 1; ctx.filter = "none";
  const tint = mix(rgb(hydrogenTheme.normalizeSettings(project).hydrogenBackgroundColors[2]), [255, 255, 255], .5);
  const background = ctx.createLinearGradient(0, 0, 0, H);
  background.addColorStop(0, "#f7f7f8"); background.addColorStop(.5, "#f2f1f0"); background.addColorStop(1, css(tint));
  ctx.fillStyle = background; ctx.fillRect(0, 0, W, H);

  layout.drawGroup(ctx, project, "deck", () => drawDeck(T));
  layout.drawGroup(ctx, project, "cover", () => {
    const Q = T.platter;
    ctx.fillStyle = "#121214"; ctx.beginPath(); ctx.arc(Q.cx, Q.cy, Q.vinyl, 0, Math.PI * 2); ctx.fill();
    ctx.lineWidth = 1;
    for (let r = 222; r < Q.vinyl - 6; r += 6) {
      ctx.strokeStyle = r % 30 === 0 ? "rgba(255,255,255,.07)" : "rgba(255,255,255,.03)";
      ctx.beginPath(); ctx.arc(Q.cx, Q.cy, r, 0, Math.PI * 2); ctx.stroke();
    }
    ctx.fillStyle = "#1b1b1d"; ctx.beginPath(); ctx.arc(Q.cx, Q.cy, Q.rim, 0, Math.PI * 2); ctx.fill();
    const Lb = T.label;
    ctx.save();
    ctx.beginPath(); ctx.arc(Lb.cx, Lb.cy, Lb.radius, 0, Math.PI * 2); ctx.clip();
    ctx.translate(Lb.cx, Lb.cy); ctx.rotate(vinylTheme.rotationAngle(now, project.vinylSecondsPerTurn)); ctx.translate(-Lb.cx, -Lb.cy);
    ctx.translate(Lb.x, Lb.y); ctx.scale(Lb.size / coverFrame.size, Lb.size / coverFrame.size);
    drawCover(0, 0, coverFrame.size);
    ctx.restore();
  });
  layout.drawGroup(ctx, project, "arm", () => drawArm(T));
  drawInfo(project, "#141414", "#5f5f5f");

  layout.drawGroup(ctx, project, "lyrics", b => {
    const Y = P.lyricFrame(project.theme, b, sizesOf(project, "lyrics"));
    const lines = sortedLyrics(project), times = lines.map(line => parseTime(line.time));
    const index = P.activeLine(times, now);
    ctx.font = fontFor(project, "lyrics", "main");
    if (!lines.length) {
      ctx.fillStyle = "#b8b8b8"; ctx.fillText(fitText("导入歌词后，会在这里逐句显示", Y.width), Y.x, Y.baseline);
    } else if (index >= 0) {
      const text = fitText(lines[index].text || "（空白歌词）", Y.width);
      const filled = ctx.measureText(text).width * P.lineFill(times, index, now, total);
      ctx.fillStyle = "#b8b8b8"; ctx.fillText(text, Y.x, Y.baseline);
      if (filled > 0) {
        ctx.save(); ctx.beginPath(); ctx.rect(Y.x, Y.baseline - Y.size * 1.2, filled, Y.size * 1.6); ctx.clip();
        ctx.fillStyle = "#141414"; ctx.fillText(text, Y.x, Y.baseline); ctx.restore();
      }
      if (lines[index].translation) {
        ctx.fillStyle = "#8a8a8a"; ctx.font = fontFor(project, "lyrics", "translation");
        ctx.fillText(fitText(lines[index].translation, Y.width), Y.x, Y.translationBaseline);
      }
    }
  });

  layout.drawGroup(ctx, project, "progress", b => {
    const G = P.progressLayout(project.theme, b, sizesOf(project, "progress"));
    const progress = Math.min(1, now / Math.max(total, 1));
    ctx.fillStyle = "#cfcfcf"; ctx.fillRect(G.x, G.y, G.width, G.height);
    ctx.fillStyle = "#1f1f1f"; ctx.fillRect(G.x, G.y, G.width * progress, G.height);
    ctx.fillStyle = "#111111"; ctx.beginPath(); ctx.arc(G.x + G.width * progress, G.y + G.height / 2, G.knob, 0, Math.PI * 2); ctx.fill();
    ctx.fillStyle = "#707070";
    ctx.font = fontFor(project, "progress", "current"); ctx.fillText(formatTime(now), G.x, G.timeBaseline);
    ctx.font = fontFor(project, "progress", "total"); ctx.textAlign = "right";
    ctx.fillText(formatTime(total), G.x + G.width, G.timeBaseline); ctx.textAlign = "left";
  });

  layout.drawGroup(ctx, project, "controls", b => {
    const C = P.controlsLayout(project.theme, b), k = C.scale;
    ctx.fillStyle = "#151515"; ctx.beginPath(); ctx.arc(C.play, C.y, C.playRadius, 0, Math.PI * 2); ctx.fill();
    drawPlayPause(C.play + (isPlaying() ? 0 : 4 * k), C.y, .8 * k, "#ffffff", isPlaying());
    ctx.fillStyle = "#151515";
    ctx.fillRect(C.prev - 34 * k, C.y - 32 * k, 10 * k, 64 * k);
    ctx.beginPath(); ctx.moveTo(C.prev + 30 * k, C.y - 34 * k); ctx.lineTo(C.prev + 30 * k, C.y + 34 * k); ctx.lineTo(C.prev - 22 * k, C.y); ctx.closePath(); ctx.fill();
    ctx.fillRect(C.next + 24 * k, C.y - 32 * k, 10 * k, 64 * k);
    ctx.beginPath(); ctx.moveTo(C.next - 30 * k, C.y - 34 * k); ctx.lineTo(C.next - 30 * k, C.y + 34 * k); ctx.lineTo(C.next + 22 * k, C.y); ctx.closePath(); ctx.fill();
  });
  drawFooter(project, "#8a8a8a");
}

/** Deck body, platter ring, lever, light and pitch slider. */
function drawDeck(T) {
  const D = T.deck, Q = T.platter;
  ctx.save();
  ctx.shadowColor = "rgba(0,0,0,.18)"; ctx.shadowBlur = 40; ctx.shadowOffsetY = 18;
  const deck = ctx.createLinearGradient(D.x, D.y, D.x + D.width, D.y + D.height);
  deck.addColorStop(0, "#dcdddf"); deck.addColorStop(1, "#b9bbbe");
  ctx.fillStyle = deck; ctx.beginPath(); ctx.roundRect(D.x, D.y, D.width, D.height, D.radius); ctx.fill();
  ctx.restore();
  ctx.strokeStyle = "rgba(0,0,0,.08)"; ctx.lineWidth = 2;
  ctx.beginPath(); ctx.roundRect(D.x, D.y, D.width, D.height, D.radius); ctx.stroke();
  const ring = ctx.createLinearGradient(Q.cx - Q.ring, Q.cy - Q.ring, Q.cx + Q.ring, Q.cy + Q.ring);
  ring.addColorStop(0, "#c6c8cb"); ring.addColorStop(1, "#8f9194");
  ctx.fillStyle = ring; ctx.beginPath(); ctx.arc(Q.cx, Q.cy, Q.ring, 0, Math.PI * 2); ctx.fill();
  ctx.fillStyle = "#44b553"; ctx.beginPath(); ctx.arc(152, 830, 18, 0, Math.PI * 2); ctx.fill();
  ctx.fillStyle = "#2b2b2b"; ctx.beginPath(); ctx.roundRect(136, 864, 32, 92, 16); ctx.fill();
  ctx.fillStyle = "#2f2f2f"; ctx.beginPath(); ctx.roundRect(872, 860, 48, 120, 10); ctx.fill();
  ctx.fillStyle = "#5a5a5c"; ctx.fillRect(880, 900, 32, 22);
}

/** Tonearm with its pivot and head. */
function drawArm(T) {
  const A = T.arm;
  ctx.fillStyle = "#6c6e71"; ctx.beginPath(); ctx.roundRect(A.pivotX - 26, 100, 52, 48, 8); ctx.fill();
  ctx.save();
  ctx.shadowColor = "rgba(0,0,0,.3)"; ctx.shadowBlur = 10; ctx.shadowOffsetY = 6;
  ctx.strokeStyle = "#a9abae"; ctx.lineWidth = 16; ctx.lineCap = "round"; ctx.lineJoin = "round";
  ctx.beginPath(); ctx.moveTo(A.pivotX, A.pivotY); ctx.lineTo(A.pivotX, A.elbowY); ctx.lineTo(A.headX, A.headY); ctx.stroke();
  ctx.restore();
  ctx.save();
  ctx.translate(A.headX, A.headY); ctx.rotate(-Math.PI * 0.18);
  ctx.fillStyle = "#3a3a3c"; ctx.beginPath(); ctx.roundRect(-38, -20, 76, 40, 6); ctx.fill();
  ctx.restore();
  ctx.fillStyle = "#2c2c2e"; ctx.beginPath(); ctx.arc(A.pivotX, A.pivotY, 72, 0, Math.PI * 2); ctx.fill();
  ctx.fillStyle = "#9b9da0"; ctx.beginPath(); ctx.arc(A.pivotX, A.pivotY, 46, 0, Math.PI * 2); ctx.fill();
  ctx.fillStyle = "#c9cbce"; ctx.beginPath(); ctx.arc(A.pivotX, A.pivotY, 22, 0, Math.PI * 2); ctx.fill();
}

/** Where the picture can be dragged / zoomed in the portrait themes (unscaled coordinates). */
export function portraitCoverFrame(theme) {
  if (theme === "immersive-lyrics") {
    const b = layout.box(state.project, "cover");
    return { x: b.x, y: b.y, width: b.width, height: b.height, size: Math.max(b.width, b.height) };
  }
  const l = P.TURNTABLE.label;
  return { cx: l.cx, cy: l.cy, radius: l.radius, size: l.size, x: l.x, y: l.y };
}
