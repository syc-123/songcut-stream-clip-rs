// 黑胶歌词 preview. Export counterpart: studio/layers.py (_paint_vinyl_*) + studio/ass.py.

import { canvas, ctx, coverFrame } from "./dom.js";
import { state, mediaDuration, isPlaying, videoIsSelected } from "./state.js";
import { sortedLyrics, activeIndex, scrollCenterIndex, formatTime } from "./project.js";
import { timeFont, fitText, drawCover, drawFill } from "./render-common.js";
import { vinylBackground, vinylContrast } from "./backgrounds.js";

const layout = window.SongcutLayout;
const vinylTheme = window.SongcutVinylTheme;

function drawLabelArt() {
  ctx.save();
  ctx.translate(vinylTheme.LABEL.x, vinylTheme.LABEL.y);
  ctx.scale(vinylTheme.LABEL.size / coverFrame.size, vinylTheme.LABEL.size / coverFrame.size);
  if (videoIsSelected() || state.coverImage) {
    drawCover(0, 0, coverFrame.size);
  } else {
    const blank = ctx.createLinearGradient(0, 0, 643, 643);
    blank.addColorStop(0, "#203861"); blank.addColorStop(.55, "#a85d53"); blank.addColorStop(1, "#e4c49c");
    ctx.fillStyle = blank; ctx.fillRect(0, 0, 643, 643);
    ctx.strokeStyle = "rgba(255,244,224,.6)"; ctx.lineWidth = 8;
    for (let radius = 95; radius <= 260; radius += 50) {
      ctx.beginPath(); ctx.arc(322, 322, radius, 0, Math.PI * 2); ctx.stroke();
    }
  }
  ctx.restore();
}

export function drawVinyl() {
  ctx.textAlign = "left"; ctx.textBaseline = "alphabetic"; ctx.globalAlpha = 1; ctx.filter = "none";
  const project = state.project;
  const W = canvas.width;
  const H = canvas.height;
  const now = state.currentTime;
  const background = vinylBackground.frame();
  if (background) drawFill(background, W, H, project.vinylBackgroundBlur);
  else vinylTheme.drawBackground(ctx, project, state.vinylBackgroundImage, W, H);
  const lyricContrast = vinylContrast("lyrics"), infoContrast = vinylContrast("info");
  const progressContrast = vinylContrast("progress"), controlContrast = vinylContrast("controls");
  const footerContrast = vinylContrast("footer");

  layout.drawGroup(ctx, project, "cover", () => {
    vinylTheme.drawRecord(ctx, drawLabelArt, vinylTheme.rotationAngle(now, project.vinylSecondsPerTurn), false);
  });
  layout.drawGroup(ctx, project, "arm", () => vinylTheme.drawArm(ctx));

  layout.drawGroup(ctx, project, "info", () => {
    ctx.textAlign = "left";
    ctx.fillStyle = infoContrast ? infoContrast.active : "rgba(255,250,244,.94)";
    ctx.font = "700 48px 'Microsoft YaHei',sans-serif";
    ctx.fillText(fitText(project.title || "未命名歌曲", 670), 1055, 170);
    ctx.fillStyle = infoContrast ? infoContrast.activeTranslation : "rgba(221,233,250,.77)";
    ctx.font = "25px 'Microsoft YaHei',sans-serif";
    ctx.fillText(fitText(project.artist || "未填写主播", 665), 1058, 220);
    ctx.fillStyle = infoContrast ? infoContrast.activeTranslation : "rgba(217,231,249,.57)";
    ctx.font = "20px 'Microsoft YaHei',sans-serif";
    ctx.fillText(fitText(project.album || "歌回切片", 670), 1058, 258);
  });

  layout.drawGroup(ctx, project, "lyrics", () => {
    const lines = sortedLyrics(project);
    const scrolling = project.lyricDisplay === "scroll";
    const selected = Math.max(0, activeIndex(lines, now));
    const center = scrolling ? scrollCenterIndex(lines, now) : selected;
    const first = Math.floor(center);
    const fraction = center - first;
    ctx.save();
    ctx.beginPath();
    ctx.rect(1030, 296, 730, 520);
    ctx.clip();
    if (!lines.length) {
      ctx.fillStyle = lyricContrast ? lyricContrast.active : "rgba(236,243,255,.74)";
      ctx.font = "30px 'Microsoft YaHei',sans-serif";
      ctx.fillText("导入歌词后，会在这里逐句浮现", 1058, 557);
    } else {
      for (let offset = -3; offset <= 3; offset++) {
        const index = first + offset;
        if (index < 0 || index >= lines.length) continue;
        const line = lines[index];
        const y = 555 + (offset - fraction) * 88;
        const active = index === selected;
        const edge = Math.max(0, Math.min(1, (y - 300) / 85, (817 - y) / 85));
        const entering = active && scrolling && selected > 0 ? Math.max(0, Math.min(1, center - selected + 1)) : 1;
        ctx.globalAlpha = edge * (active ? entering : Math.max(.16, .52 - Math.abs(index - center) * .1));
        ctx.fillStyle = lyricContrast ? (active ? lyricContrast.active : lyricContrast.idle) : (active ? "#fffaf4" : "#d1dded");
        ctx.font = (active ? "700 36px " : "500 29px ") + "'Microsoft YaHei',sans-serif";
        ctx.fillText(fitText(line.text || "（空白歌词）", 650), 1058, y);
        if (line.translation) {
          ctx.fillStyle = lyricContrast ? (active ? lyricContrast.activeTranslation : lyricContrast.idleTranslation) : (active ? "#f0e3cf" : "#b9cbe1");
          ctx.font = "20px 'Microsoft YaHei',sans-serif";
          ctx.fillText(fitText(line.translation, 650), 1060, y + 30);
        }
      }
    }
    ctx.restore();
    ctx.globalAlpha = 1;
  });

  layout.drawGroup(ctx, project, "progress", () => {
    const total = mediaDuration();
    const progress = Math.min(1, now / Math.max(total, 1));
    ctx.fillStyle = progressContrast ? progressContrast.color([244, 249, 255], [21, 28, 36], .55) : "rgba(244,249,255,.40)";
    ctx.fillRect(110, 946, 1700, 3);
    ctx.fillStyle = progressContrast ? progressContrast.active : "#f2d99f";
    ctx.fillRect(110, 946, 1700 * progress, 3);
    ctx.beginPath(); ctx.arc(110 + 1700 * progress, 947, 7, 0, Math.PI * 2); ctx.fill();
    ctx.fillStyle = progressContrast ? progressContrast.active : "rgba(238,246,255,.83)";
    ctx.font = timeFont(20);
    ctx.textAlign = "left"; ctx.fillText(formatTime(now), 110, 922);
    ctx.textAlign = "right"; ctx.fillText(formatTime(total), 1810, 922);
    ctx.textAlign = "left";
  });

  layout.drawGroup(ctx, project, "controls", () => {
    ctx.fillStyle = controlContrast ? controlContrast.active : "rgba(255,250,244,.9)";
    ctx.beginPath(); ctx.moveTo(876, 994); ctx.lineTo(854, 1008); ctx.lineTo(876, 1022); ctx.closePath(); ctx.fill();
    ctx.fillRect(850, 995, 4, 27);
    ctx.beginPath(); ctx.arc(960, 1008, 33, 0, Math.PI * 2); ctx.fill();
    ctx.fillStyle = controlContrast ? controlContrast.color([34, 54, 87], [255, 255, 255], 1) : "#223657";
    if (isPlaying()) {
      ctx.beginPath(); ctx.roundRect(951, 993, 7, 30, 3.5); ctx.fill();
      ctx.beginPath(); ctx.roundRect(963, 993, 7, 30, 3.5); ctx.fill();
    } else {
      ctx.beginPath(); ctx.moveTo(954, 993); ctx.quadraticCurveTo(954, 990, 957, 992);
      ctx.lineTo(973, 1005); ctx.quadraticCurveTo(977, 1008, 973, 1011);
      ctx.lineTo(957, 1024); ctx.quadraticCurveTo(954, 1026, 954, 1023); ctx.closePath(); ctx.fill();
    }
    ctx.fillStyle = controlContrast ? controlContrast.active : "rgba(255,250,244,.9)";
    ctx.beginPath(); ctx.moveTo(1044, 994); ctx.lineTo(1066, 1008); ctx.lineTo(1044, 1022); ctx.closePath(); ctx.fill();
    ctx.fillRect(1067, 995, 4, 27);
  });

  layout.drawGroup(ctx, project, "footer", () => {
    ctx.textAlign = "left";
    ctx.fillStyle = footerContrast ? footerContrast.active : "rgba(238,246,255,.58)";
    ctx.font = "18px 'Microsoft YaHei',sans-serif";
    ctx.fillText(fitText(project.footer || "", 500), 110, 1022);
  });
}
