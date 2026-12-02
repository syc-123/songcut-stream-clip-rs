// Keeps the editor panel (buttons, sliders, status text) in sync with the project.

import { el, canvas, video, coverFrame } from "./dom.js";
import { state, videoIsSelected } from "./state.js";
import { formatTime } from "./project.js";
import { saveDraft } from "./draft.js";
import { drawPreview } from "./render.js";
import { updateTransport } from "./transport.js";
import { flowBackground, vinylBackground } from "./backgrounds.js";
import { refreshCoverPanel } from "./cover.js";

const { getVideoPlacement } = window.SongcutVideoFrame;
const vinylTheme = window.SongcutVinylTheme;
const hydrogenTheme = window.SongcutHydrogenTheme;

// Page accent per theme: [browser theme-color, status text colour].
const THEME_CHROME = {
  "flow-player": ["#281e27", "#e0d3d4"],
  "vinyl-player": ["#193654", "#b7d0e8"],
  "hydrogen-player": ["#202c38", "#c4ced5"],
  "center-record": ["#193654", "#c4ced5"],
  "immersive-lyrics": ["#2a2422", "#d8cdc8"],
  "turntable-player": ["#2a2a2c", "#d6d6d6"]
};

export function status(message, error = false) {
  el["export-status"].textContent = message;
  el["export-status"].style.color = error ? "#e58f82" : (THEME_CHROME[state.project.theme] || THEME_CHROME["flow-player"])[1];
}

export function updateThemeControls() {
  const project = state.project;
  const theme = project.theme;
  document.body.dataset.theme = theme;
  document.body.dataset.orientation = window.SongcutPortrait.isPortrait(theme) ? "portrait" : "landscape";
  el["theme-select"].value = theme;
  el["flow-background-controls"].classList.toggle("hidden", theme !== "flow-player");
  updateFlowBlurControl();
  // Record speed: 居中唱片 and 唱机 share the setting with 黑胶歌词.
  el["center-record-controls"].classList.toggle("hidden", !["center-record", "turntable-player"].includes(theme));
  el["center-record-title"].textContent = theme === "turntable-player" ? "唱机" : "居中唱片";
  el["immersive-controls"].classList.toggle("hidden", theme !== "immersive-lyrics");
  el["immersive-flow"].checked = state.project.immersiveFlow !== false;
  el["immersive-10bit"].checked = state.project.immersive10bit === true;
  el["immersive-video-backdrop"].checked = state.project.immersiveVideoBackdrop !== false;
  el["immersive-backdrop-blur"].value = String(window.SongcutPortrait.backdropBlur(state.project));
  el["immersive-backdrop-blur-value"].textContent = String(window.SongcutPortrait.backdropBlur(state.project));
  updateRecordSpeed("center-record");
  const portrait = window.SongcutPortrait.isPortrait(theme);
  el["canvas-eyebrow"].textContent = portrait ? "LIVE CANVAS / 9:16 竖屏" : "LIVE CANVAS / 16:9";
  const layoutSupported = Object.keys(window.SongcutLayout.groups(theme)).length > 0;
  const themeName = el["theme-select"].selectedOptions[0]?.textContent || "当前";
  el["layout-toolbar-hint"].textContent = layoutSupported
    ? "点“编辑排版”后，可拖动画面元素、拖右下角等比缩放"
    : `“${themeName}”主题不支持自由排版；除居中唱片外的主题都可以编辑。`;
  el["layout-edit"].title = layoutSupported ? "进入 / 退出排版编辑" : "当前主题不支持自由排版";
  const chrome = THEME_CHROME[theme] || THEME_CHROME["flow-player"];
  document.querySelector('meta[name="theme-color"]').content = chrome[0];
  el["export-status"].style.color = chrome[1];
  updateHydrogenControls();
  updateVinylBackgroundControls();
  updateVisualControls();
}

/** 唱片转速 slider + 不旋转 checkbox (prefix "vinyl" or "center-record"); 0 s/turn = 不旋转. */
export function updateRecordSpeed(prefix) {
  const seconds = state.project.vinylSecondsPerTurn;
  el[prefix + "-still"].checked = seconds === 0;
  el[prefix + "-speed"].disabled = seconds === 0;
  if (seconds) el[prefix + "-speed"].value = String(seconds);
  el[prefix + "-speed-value"].textContent = seconds ? `${seconds} 秒/圈` : "不旋转";
}

/** The 流光 blur slider shows the value of whichever background is on screen. */
export function updateFlowBlurControl() {
  const key = flowBackground.activeBlurKey();
  el["flow-bg-blur"].value = String(state.project[key]);
  el["flow-bg-blur-value"].textContent = String(state.project[key]);
  el["flow-bg-blur-target"].textContent = flowBackground.file
    ? "当前调整：导入的动态背景。0 为清晰原画。"
    : "当前调整：封面 / 视频的柔焦背景。0 为清晰原画。";
}

export function updateHydrogenControls() {
  const project = state.project;
  el["hydrogen-background-controls"].classList.toggle("hidden", project.theme !== "hydrogen-player");
  el["hydrogen-appearance"].value = project.hydrogenAppearance;
  for (const [id, key] of [["hydrogen-brightness", "hydrogenBrightness"], ["hydrogen-gradient-strength", "hydrogenGradientStrength"]]) {
    el[id].value = String(project[key]);
    el[id + "-value"].textContent = Math.round(project[key] * 100) + "%";
  }
}

/** Re-sample the background colours from the current cover / video frame. */
export function refreshHydrogenPalette(reset = false) {
  const source = videoIsSelected() ? (video.readyState >= 2 ? video : null) : state.coverImage;
  if (source) {
    try { state.project.hydrogenBackgroundColors = hydrogenTheme.sampleSource(source); }
    catch (_) { return; }
  } else if (reset) {
    state.project.hydrogenBackgroundColors = [...hydrogenTheme.DEFAULT_GRADIENT];
  } else return;
  saveDraft();
}

/** Set position / zoom of the video or cover inside the cover area (clamped to stay filled). */
export function applyVisualTransform(next) {
  const project = state.project;
  const useVideo = videoIsSelected();
  const key = useVideo ? "videoTransform" : "coverTransform";
  const width = useVideo ? video.videoWidth : state.coverImage?.naturalWidth;
  const height = useVideo ? video.videoHeight : state.coverImage?.naturalHeight;
  if (width && height) {
    const placement = getVideoPlacement(width, height, coverFrame.size, next);
    project[key] = { x: placement.x, y: placement.y, scale: placement.scale };
  } else {
    project[key] = {
      x: Number.isFinite(Number(next.x)) ? Number(next.x) : 0,
      y: Number.isFinite(Number(next.y)) ? Number(next.y) : 0,
      scale: Math.min(3, Math.max(1, Number(next.scale) || 1))
    };
  }
  el["video-zoom"].value = String(project[key].scale);
  el["video-zoom-value"].textContent = Math.round(project[key].scale * 100) + "%";
  drawPreview();
}

export function updateVisualControls() {
  const project = state.project;
  const hasVideo = state.mediaKind === "video";
  const hasCover = !!project.coverData;
  const coverSelected = project.visualSource === "cover" && hasCover;
  const adjustable = videoIsSelected() || coverSelected;
  const transform = videoIsSelected() ? project.videoTransform : project.coverTransform;
  el["visual-source-video"].disabled = !hasVideo;
  el["visual-source-cover"].disabled = !hasCover;
  el["remove-cover"].disabled = !hasCover;
  el["visual-source-video"].setAttribute("aria-pressed", String(videoIsSelected()));
  el["visual-source-cover"].setAttribute("aria-pressed", String(coverSelected));
  el["video-zoom"].disabled = !adjustable;
  el["video-reset"].disabled = !adjustable;
  el["video-zoom"].value = String(transform.scale);
  el["video-zoom-value"].textContent = Math.round(transform.scale * 100) + "%";
  const frameName = ["vinyl-player", "center-record", "turntable-player"].includes(project.theme) ? "唱片中央的圆形画面" : "预览中的方形画面";
  el["visual-help"].textContent = adjustable
    ? `在${frameName}按住拖动；图片刚好铺满时，先放大到 100% 以上再拖动。用滑杆或鼠标滚轮缩放。`
    : `导入视频或封面后，可在${frameName}上拖动，并用滑杆或鼠标滚轮缩放。`;
  canvas.classList.toggle("can-pan", adjustable);
}

export function updateVinylBackgroundControls() {
  const project = state.project;
  el["vinyl-motion-blur"].value = String(project.vinylBackgroundBlur);
  el["vinyl-motion-blur-value"].textContent = String(project.vinylBackgroundBlur);
  const custom = project.vinylBackgroundMode === "custom-image";
  el["vinyl-background-controls"].classList.toggle("hidden", project.theme !== "vinyl-player");
  const motion = !!vinylBackground.file;
  el["vinyl-bg-video"].setAttribute("aria-pressed", String(!custom && !motion));
  el["vinyl-bg-image"].setAttribute("aria-pressed", String(custom && !motion));
  el["vinyl-bg-remove"].disabled = !project.vinylBackgroundData;
  updateRecordSpeed("vinyl");
  el["vinyl-bg-status"].textContent = motion ? "正在使用动态背景；可切换回取色渐变或背景图片。" : custom
    ? project.vinylBackgroundData ? "正在使用自定义背景图片。" : "请导入背景图片；当前暂用视频渐变。"
    : state.mediaKind === "video" ? state.vinylPaletteStatus : "未导入视频时使用内置深蓝渐变。";
}

export function loadVinylBackgroundData(data) {
  if (!data) {
    state.vinylBackgroundImage = null;
    updateVinylBackgroundControls();
    drawPreview();
    return;
  }
  const image = new Image();
  image.onload = () => {
    if (state.project.vinylBackgroundData !== data) return;
    state.vinylBackgroundImage = image;
    updateVinylBackgroundControls();
    drawPreview();
  };
  image.onerror = () => {
    if (state.project.vinylBackgroundData !== data) return;
    state.vinylBackgroundImage = null;
    status("背景图片无法打开，已使用渐变背景。", true);
    drawPreview();
  };
  image.src = data;
}

export async function sampleVinylBackground(sourceURL) {
  const token = ++state.vinylSampleToken;
  state.vinylPaletteStatus = "正在从视频画面提取颜色……";
  updateVinylBackgroundControls();
  try {
    const colors = await vinylTheme.sampleGradientFromVideo(sourceURL);
    if (token !== state.vinylSampleToken || state.mediaURL !== sourceURL || state.mediaKind !== "video") return;
    state.project.vinylBackgroundColors = colors;
    state.vinylPaletteStatus = "已根据导入视频生成纯色渐变。";
    updateVinylBackgroundControls();
    saveDraft();
    drawPreview();
  } catch (_) {
    if (token !== state.vinylSampleToken) return;
    state.vinylPaletteStatus = "无法从视频取色，当前使用上次色调或内置渐变。";
    updateVinylBackgroundControls();
  }
}

export function updateLyricDisplayButtons() {
  const scrolling = state.project.lyricDisplay === "scroll";
  el["lyric-style-timeline"].setAttribute("aria-pressed", String(!scrolling));
  el["lyric-style-scroll"].setAttribute("aria-pressed", String(scrolling));
}

export function updateMetadataFields() {
  const project = state.project;
  el["song-title"].value = project.title;
  el["song-artist"].value = project.artist;
  el["song-album"].value = project.album;
  el["song-duration"].value = formatTime(project.duration);
  el["song-tags"].value = project.tags;
  el["song-footer"].value = project.footer;
  el["song-description"].value = project.description;
  el.seek.max = String(project.duration);
  updateTransport();
}

export function loadCoverData(data) {
  if (!data) {
    state.coverImage = null;
    el["cover-name"].textContent = "视频也可使用 · PNG、JPG、WebP";
    updateVisualControls();
    return;
  }
  const image = new Image();
  image.onload = () => {
    if (state.project.coverData !== data) return;
    state.coverImage = image;
    refreshHydrogenPalette();
    if (state.project.visualSource === "cover") applyVisualTransform(state.project.coverTransform);
    else drawPreview();
  };
  image.onerror = () => {
    state.coverImage = null;
    status("封面图片无法打开。", true);
  };
  image.src = data;
  el["cover-name"].textContent = "已载入封面";
  updateVisualControls();
}

/** Refresh every panel after the whole project changed (start-up or JSON import). */
export function refreshAll() {
  flowBackground.status();
  vinylBackground.status();
  loadCoverData(state.project.coverData);
  loadVinylBackgroundData(state.project.vinylBackgroundData);
  updateThemeControls();
  updateVisualControls();
  updateLyricDisplayButtons();
  updateMetadataFields();
  refreshCoverPanel();
}
