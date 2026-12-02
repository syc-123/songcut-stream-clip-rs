// 视频封面 mode: a still cover (16:9 / 4:3 / 3:4 / 9:16) made from an uploaded picture or a
// video frame, with the song title, "covered by 歌手" and optional extra text / frame.
// Positions, sizes and fonts use the free-layout editor (pseudo-themes cover-16x9 …);
// text styles and presets come from web/js/lib/cover-styles.js. The PNG / JPG export
// and the picture embedded in the MP4 are drawn by the same code as the preview.

import { canvas, ctx, video, el } from "./dom.js";
import { state } from "./state.js";
import { saveDraft } from "./draft.js";
import { fileStem } from "./project.js";

const C = window.SongcutCover;
const layout = window.SongcutLayout;
const $ = id => document.getElementById(id);
const FALLBACK = '"Noto Sans SC","Microsoft YaHei","Noto Sans CJK SC",sans-serif';

let redraw = () => {};
let bundledFonts = [];      // web/fonts/fonts.json
let installedFonts = [];    // /api/fonts
const images = new Map();   // data URI → HTMLImageElement
const requestedFonts = new Set();

const cover = () => state.project.cover;
const size = () => C.ASPECTS[cover().aspect];

/** The project as the layout editor sees it in cover mode: same data, theme = cover size. */
export function coverView(project = state.project) {
  const coverTheme = C.layoutTheme(project.cover.aspect);
  return new Proxy(project, { get: (target, key) => key === "theme" ? coverTheme : target[key] });
}

/** Load a bundled font before drawing with it (canvas does not trigger @font-face loading). */
function ensureFont(family, weight) {
  const key = weight + " " + family;
  if (requestedFonts.has(key)) return;
  requestedFonts.add(key);
  document.fonts.load(`${weight} 48px "${family}"`, "歌名Aあ").then(faces => { if (faces.length) redraw(); }).catch(() => {});
}

function fontString(family, weight, px) {
  return `${weight} ${Math.max(1, px)}px ${family ? `"${family}",` : ""}${FALLBACK}`;
}

function imageFor(data) {
  if (!data) return null;
  let image = images.get(data);
  if (!image) {
    image = new Image();
    image.onload = () => redraw();
    image.src = data;
    if (images.size > 6) images.delete(images.keys().next().value);
    images.set(data, image);
  }
  return image.complete && image.naturalWidth ? image : null;
}

const liveVideo = () => cover().source === "video" && state.mediaKind === "video" && video.readyState >= 2 && video.videoWidth;

/** The background picture: live video frame, captured frame, uploaded image, or the theme cover. */
function backgroundSource() {
  const c = cover();
  if (c.source === "video") {
    if (liveVideo()) return { source: video, width: video.videoWidth, height: video.videoHeight };
    const frame = imageFor(c.frameData);
    if (frame) return { source: frame, width: frame.naturalWidth, height: frame.naturalHeight };
    return null;
  }
  const image = imageFor(c.imageData || state.project.coverData);
  return image ? { source: image, width: image.naturalWidth, height: image.naturalHeight } : null;
}

/** Draw the whole cover on a context of the cover's size. */
export function drawCoverTo(target, { preview = false } = {}) {
  const c = cover(), { width, height } = size(), view = coverView();
  target.save();
  target.fillStyle = "#1c1f27";
  target.fillRect(0, 0, width, height);
  const bg = backgroundSource();
  if (bg) {
    const place = C.backgroundPlacement(bg.width, bg.height, width, height, c.background);
    target.drawImage(bg.source, place.x, place.y, place.width, place.height);
  } else {
    const gradient = target.createLinearGradient(0, 0, width, height);
    gradient.addColorStop(0, "#2b3040"); gradient.addColorStop(1, "#4a3a4d");
    target.fillStyle = gradient; target.fillRect(0, 0, width, height);
    if (preview) {
      target.fillStyle = "rgba(255,255,255,.45)"; target.font = fontString("", 400, Math.round(width / 40));
      target.textAlign = "center";
      target.fillText(c.source === "video" ? "导入视频后，这里显示视频画面" : "上传底图，或在左侧选择“视频画面”", width / 2, height * 0.38);
    }
  }
  if (c.dim) { target.fillStyle = `rgba(0,0,0,${c.dim / 100})`; target.fillRect(0, 0, width, height); }
  if (c.shade) {
    const shade = target.createLinearGradient(0, height * 0.45, 0, height);
    shade.addColorStop(0, "rgba(0,0,0,0)"); shade.addColorStop(1, `rgba(0,0,0,${c.shade / 100 * .85})`);
    target.fillStyle = shade; target.fillRect(0, 0, width, height);
  }
  target.restore();

  const texts = C.coverTexts(c, state.project);
  for (const id of Object.keys(layout.groups(view.theme))) {
    if (!layout.transform(view, id).visible) continue;
    if (id === "frame") {
      if (c.frame) layout.drawGroup(target, view, "frame", box => C.drawFrame(target, box, c.frameStyle));
      continue;
    }
    if (!texts[id]) continue;
    const style = c.styles[id], family = layout.fontOf(view, id), px = layout.textSize(view, id, id);
    ensureFont(family, style.weight);
    layout.drawGroup(target, view, id, box => C.drawStyledText(target, texts[id], box, style, fontString(family, style.weight, px), px, C.ANCHORS[id]));
  }
}

/** Preview: called by drawPreview() while cover mode is on. */
export function drawCoverPreview() {
  const { width, height } = size();
  if (canvas.width !== width || canvas.height !== height) { canvas.width = width; canvas.height = height; }
  canvas.style.aspectRatio = `${width} / ${height}`;
  document.body.dataset.orientation = height > width ? "portrait" : "landscape";
  el["canvas-eyebrow"].textContent = `VIDEO COVER / ${C.ASPECTS[cover().aspect].label}`;
  el["layout-toolbar-hint"].textContent = "点“编辑排版”后可拖动、缩放歌名和歌手；不在编辑时，拖动画面调整底图、滚轮缩放";
  drawCoverTo(ctx, { preview: true });
}

async function fontsReady() {
  const c = cover(), view = coverView();
  await Promise.all(C.TEXT_IDS.map(id => document.fonts.load(`${c.styles[id].weight} 48px "${layout.fontOf(view, id)}"`).catch(() => [])));
  await document.fonts.ready;
}

/** The cover as an image Blob ("png" or "jpeg"), drawn off-screen at full size. */
export async function coverBlob(format = cover().format) {
  if (liveVideo() && cover().source === "video") captureFrame();
  await fontsReady();
  const { width, height } = size();
  const output = document.createElement("canvas");
  output.width = width; output.height = height;
  drawCoverTo(output.getContext("2d", { alpha: false }));
  return new Promise((resolve, reject) => output.toBlob(blob => blob ? resolve(blob) : reject(new Error("封面生成失败")),
    format === "jpeg" ? "image/jpeg" : "image/png", 0.92));
}

/** JPEG data URI of the cover for embedding in the MP4. */
export async function coverJpegDataUrl() {
  const blob = await coverBlob("jpeg");
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => resolve(String(reader.result));
    reader.onerror = () => reject(new Error("封面读取失败"));
    reader.readAsDataURL(blob);
  });
}

/** Keep the current video frame in the project, so the cover works without the video later. */
function captureFrame() {
  if (!liveVideo()) return false;
  const scale = Math.min(1, 1920 / Math.max(video.videoWidth, video.videoHeight));
  const shot = document.createElement("canvas");
  shot.width = Math.round(video.videoWidth * scale); shot.height = Math.round(video.videoHeight * scale);
  shot.getContext("2d").drawImage(video, 0, 0, shot.width, shot.height);
  cover().frameData = shot.toDataURL("image/jpeg", 0.92);
  cover().frameTime = video.currentTime;
  return true;
}

// ------------------------------------------------------------------ mode ----

export function setCoverMode(on) {
  state.coverMode = !!on;
  document.body.dataset.mode = on ? "cover" : "video";
  $("mode-video").setAttribute("aria-pressed", String(!on));
  $("mode-cover").setAttribute("aria-pressed", String(!!on));
  if (!on) { canvas.style.aspectRatio = ""; restoreTheme(); }
  if (on && cover().source === "image" && !cover().imageData && !state.project.coverData && state.mediaKind === "video") {
    cover().source = "video";
  }
  updateFontList();
  refreshCoverPanel();
}

/** Cover mode offers every bundled font (variable ones too); video themes use the export-safe list. */
export function updateFontList() {
  if (!state.layoutUi) return;
  if (!state.coverMode) return state.layoutUi.setFonts(installedFonts);
  const bundled = bundledFonts.map(item => ({ family: item.family, label: `★ ${item.label}`, bundled: true }));
  const seen = new Set(bundled.map(item => item.family));
  state.layoutUi.setFonts([...bundled, ...installedFonts.filter(item => !seen.has(item.family))]);
}

export function setInstalledFonts(list) {
  installedFonts = (Array.isArray(list) ? list : []).map(item => item.bundled ? { ...item, label: `★ ${item.label}` } : item);
  updateFontList();
}

// --------------------------------------------------------------- panel ----

function edited() { redraw(); saveDraft(); }

function fieldControl(field, value, onInput) {
  const label = document.createElement("label");
  label.className = "cover-field";
  const name = document.createElement("span");
  name.textContent = field.label;
  label.append(name);
  let input;
  if (field.type === "select") {
    input = document.createElement("select");
    for (const [optionValue, text] of field.options) input.add(new Option(text, String(optionValue)));
    input.value = String(value);
    input.addEventListener("change", () => onInput(field.options.find(option => String(option[0]) === input.value)[0]));
  } else if (field.type === "color") {
    input = document.createElement("input");
    input.type = "color"; input.value = value;
    input.addEventListener("input", () => onInput(input.value));
  } else {
    input = document.createElement("input");
    input.type = "range"; input.min = field.min; input.max = field.max; input.step = field.step; input.value = value;
    const output = document.createElement("output");
    output.textContent = value + field.unit;
    name.append(" ", output);
    input.addEventListener("input", () => { output.textContent = input.value + field.unit; onInput(Number(input.value)); });
  }
  input.dataset.key = field.key;
  if (field.hint) label.title = field.hint;
  label.append(input);
  return label;
}

/** Rebuild the style fields for the selected element (or the frame). */
function renderStyleFields() {
  const target = $("cover-style-target").value;
  const box = $("cover-style-fields");
  box.replaceChildren();
  if (target === "frame") {
    for (const field of C.FRAME_FIELDS) {
      box.append(fieldControl(field, cover().frameStyle[field.key], value => { cover().frameStyle[field.key] = value; edited(); }));
    }
    return;
  }
  let group = "";
  for (const field of C.STYLE_FIELDS) {
    if (field.group && field.group !== group) {
      group = field.group;
      const heading = document.createElement("strong");
      heading.className = "cover-field-group";
      heading.textContent = group;
      box.append(heading);
    }
    box.append(fieldControl(field, cover().styles[target][field.key], value => {
      cover().styles[target][field.key] = value;
      edited();
    }));
  }
}

/** Apply a one-click look to the title, artist and extra text (fonts for every cover size). */
export function applyPreset(presetId) {
  const c = cover(), texts = C.coverTexts(c, state.project);
  c.preset = presetId;
  state.project.layouts = layout.normalizeLayouts(state.project.layouts);
  for (const id of C.TEXT_IDS) {
    const look = C.presetFor(presetId, id, texts[id] || texts.title);
    c.styles[id] = look.style;
    for (const aspect of Object.keys(C.ASPECTS)) {
      const key = C.layoutTheme(aspect);
      state.project.layouts[key][id] = { ...state.project.layouts[key][id], font: look.font };
    }
  }
  refreshCoverPanel();
  state.layoutUi?.refresh();
  edited();
}

/** Switching size keeps a customised layout in proportion (if the new size has none of its own). */
function changeAspect(next) {
  const c = cover(), from = c.aspect;
  if (next === from || !C.ASPECTS[next]) return;
  const project = state.project;
  project.layouts = layout.normalizeLayouts(project.layouts);
  const oldTheme = C.layoutTheme(from), newTheme = C.layoutTheme(next);
  const oldSize = C.ASPECTS[from], newSize = C.ASPECTS[next];
  const kx = newSize.width / oldSize.width, ky = newSize.height / oldSize.height, k = Math.min(kx, ky);
  const untouched = !Object.keys(layout.groups(newTheme)).some(id => layout.isCustom(newTheme, id, project.layouts[newTheme][id]));
  if (untouched) {
    for (const [id, def] of Object.entries(layout.groups(oldTheme))) {
      const t = project.layouts[oldTheme][id], target = layout.groups(newTheme)[id];
      if (!target || !layout.isCustom(oldTheme, id, t)) continue;
      const width = (t.width ?? def.width) * kx, height = (t.height ?? def.height) * ky;
      const sizes = Object.fromEntries(Object.entries(t.sizes || {}).map(([key, value]) => [key, Math.round(value * k)]));
      project.layouts[newTheme][id] = layout.normalizeTransform(target, { ...t, sizes,
        x: (def.x + t.x) * kx - target.x, y: (def.y + t.y) * ky - target.y, width, height });
    }
  }
  c.aspect = next;
  state.layoutUi?.refresh();
  refreshCoverPanel();
  edited();
}

export function refreshCoverPanel() {
  const c = cover();
  $("cover-aspect").value = c.aspect;
  $("cover-source-image").setAttribute("aria-pressed", String(c.source === "image"));
  $("cover-source-video").setAttribute("aria-pressed", String(c.source === "video"));
  $("cover-use-frame").disabled = state.mediaKind !== "video";
  $("cover-zoom").value = String(c.background.zoom);
  $("cover-zoom-value").textContent = Math.round(c.background.zoom * 100) + "%";
  $("cover-dim").value = String(c.dim); $("cover-dim-value").textContent = c.dim + "%";
  $("cover-shade").value = String(c.shade); $("cover-shade-value").textContent = c.shade + "%";
  if (document.activeElement !== $("cover-title")) $("cover-title").value = c.title;
  $("cover-title").placeholder = state.project.title || "留空则使用“歌曲名”";
  $("cover-show-artist").checked = c.showArtist;
  $("cover-artist-prefix").value = c.artistPrefix;
  if (document.activeElement !== $("cover-artist")) $("cover-artist").value = c.artist;
  $("cover-artist").placeholder = state.project.artist || "留空则使用“主播 / 歌手”";
  $("cover-extra").value = c.extra;
  $("cover-frame").checked = c.frame;
  $("cover-format").value = c.format;
  $("cover-embed").checked = c.embed;
  for (const button of $("cover-presets").querySelectorAll("button")) {
    button.setAttribute("aria-pressed", String(button.dataset.preset === c.preset));
  }
  const note = c.source === "video"
    ? (state.mediaKind === "video" ? "拖动下方进度条或播放到想要的画面，暂停后自动记下这一帧。" :
      c.frameData ? "使用之前记下的视频画面。重新导入视频后可以换一帧。" : "请先在“素材”里导入视频。")
    : (c.imageData ? "使用上传的底图。" : state.project.coverData ? "未上传底图，暂用“素材”里的自定义封面。" : "请上传一张底图。");
  $("cover-source-note").textContent = note;
  renderStyleFields();
}

function bindCanvasFraming() {
  let drag = null;
  const point = event => {
    const rect = canvas.getBoundingClientRect();
    return { x: (event.clientX - rect.left) / rect.width, y: (event.clientY - rect.top) / rect.height };
  };
  const active = () => state.coverMode && !state.exportState && !state.layoutUi?.editing() && backgroundSource();
  canvas.addEventListener("pointerdown", event => {
    if (!active() || event.button !== 0) return;
    const p = point(event), bg = cover().background;
    drag = { id: event.pointerId, x: p.x, y: p.y, originX: bg.x, originY: bg.y };
    canvas.setPointerCapture(event.pointerId);
    canvas.classList.add("is-panning");
    event.preventDefault();
  });
  canvas.addEventListener("pointermove", event => {
    if (!drag || drag.id !== event.pointerId) return;
    const p = point(event), bg = cover().background, src = backgroundSource();
    if (!src) return;
    // Pan, then clamp to what the zoomed picture allows (so the drag never runs away).
    const { width, height } = size();
    bg.x = drag.originX + (p.x - drag.x);
    bg.y = drag.originY + (p.y - drag.y);
    const place = C.backgroundPlacement(src.width, src.height, width, height, bg);
    bg.x = Math.max(-1, Math.min(1, (place.x - (width - place.width) / 2) / width));
    bg.y = Math.max(-1, Math.min(1, (place.y - (height - place.height) / 2) / height));
    redraw();
  });
  const finish = event => {
    if (!drag || drag.id !== event.pointerId) return;
    drag = null;
    canvas.classList.remove("is-panning");
    saveDraft();
  };
  canvas.addEventListener("pointerup", finish);
  canvas.addEventListener("pointercancel", finish);
  canvas.addEventListener("wheel", event => {
    if (!active()) return;
    event.preventDefault();
    const bg = cover().background;
    bg.zoom = Math.max(1, Math.min(4, bg.zoom * Math.exp(-event.deltaY * 0.001)));
    refreshCoverPanel();
    edited();
  }, { passive: false });
}

async function exportCover() {
  if (state.exportState) return;
  const format = cover().format;
  try {
    const blob = await coverBlob(format);
    const url = URL.createObjectURL(blob);
    const link = document.createElement("a");
    link.href = url;
    link.download = `${fileStem(state.project)}-封面-${cover().aspect.replace("x", "比")}.${format === "jpeg" ? "jpg" : "png"}`;
    document.body.append(link); link.click(); link.remove();
    setTimeout(() => URL.revokeObjectURL(url), 30000);
    el["export-status"].textContent = `已导出封面 ${format === "jpeg" ? "JPG" : "PNG"}（${size().width}×${size().height}）。`;
  } catch (error) {
    el["export-status"].textContent = "封面导出失败：" + (error?.message || String(error));
  }
}

function readImage(file) {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => {
      const image = new Image();
      image.onload = () => {
        // Keep the project light: at most 2560 px on the long side.
        const scale = Math.min(1, 2560 / Math.max(image.naturalWidth, image.naturalHeight));
        if (scale === 1 && /^data:image\/(png|jpeg|webp)/.test(String(reader.result))) return resolve(String(reader.result));
        const shot = document.createElement("canvas");
        shot.width = Math.round(image.naturalWidth * scale); shot.height = Math.round(image.naturalHeight * scale);
        shot.getContext("2d").drawImage(image, 0, 0, shot.width, shot.height);
        resolve(shot.toDataURL("image/jpeg", 0.92));
      };
      image.onerror = () => reject(new Error("图片无法读取"));
      image.src = String(reader.result);
    };
    reader.onerror = () => reject(new Error("图片读取失败"));
    reader.readAsDataURL(file);
  });
}

let restoreTheme = () => {};

export function bindCover({ drawPreview, restoreTheme: restore }) {
  redraw = drawPreview;
  restoreTheme = restore;
  fetch("fonts/fonts.json", { cache: "no-cache" }).then(response => response.json())
    .then(list => { bundledFonts = Array.isArray(list) ? list : []; updateFontList(); }).catch(() => {});

  const aspect = $("cover-aspect");
  for (const [key, value] of Object.entries(C.ASPECTS)) aspect.add(new Option(`${value.label}（${value.width}×${value.height}）`, key));
  aspect.addEventListener("change", () => changeAspect(aspect.value));
  for (const [id, preset] of Object.entries(C.PRESETS)) {
    const button = document.createElement("button");
    button.type = "button"; button.dataset.preset = id; button.title = preset.hint;
    button.innerHTML = `<strong></strong><small></small>`;
    button.querySelector("strong").textContent = preset.label;
    button.querySelector("small").textContent = preset.hint;
    button.addEventListener("click", () => applyPreset(id));
    $("cover-presets").append(button);
  }
  const target = $("cover-style-target");
  for (const id of C.TEXT_IDS) target.add(new Option(C.TEXT_LABELS[id], id));
  target.add(new Option("装饰线框", "frame"));
  target.addEventListener("change", renderStyleFields);

  $("mode-video").addEventListener("click", () => { setCoverMode(false); redraw(); });
  $("mode-cover").addEventListener("click", () => { setCoverMode(true); redraw(); });
  $("cover-source-image").addEventListener("click", () => { cover().source = "image"; refreshCoverPanel(); edited(); });
  $("cover-source-video").addEventListener("click", () => {
    cover().source = "video";
    captureFrame();
    refreshCoverPanel(); edited();
  });
  $("cover-image-input").addEventListener("change", async () => {
    const file = $("cover-image-input").files?.[0];
    if (!file) return;
    try {
      cover().imageData = await readImage(file);
      cover().source = "image";
      cover().background = { x: 0, y: 0, zoom: 1 };
      refreshCoverPanel(); edited();
    } catch (error) {
      el["export-status"].textContent = error.message;
    }
    $("cover-image-input").value = "";
  });
  $("cover-use-frame").addEventListener("click", () => {
    if (!captureFrame()) return;
    cover().source = "video";
    refreshCoverPanel(); edited();
  });
  const slider = (id, apply) => $(id).addEventListener("input", () => { apply(Number($(id).value)); refreshCoverPanel(); edited(); });
  slider("cover-zoom", value => { cover().background.zoom = value; });
  slider("cover-dim", value => { cover().dim = value; });
  slider("cover-shade", value => { cover().shade = value; });
  $("cover-bg-reset").addEventListener("click", () => { cover().background = { x: 0, y: 0, zoom: 1 }; refreshCoverPanel(); edited(); });
  const text = (id, key) => $(id).addEventListener("input", () => { cover()[key] = $(id).value; edited(); });
  text("cover-title", "title");
  text("cover-artist-prefix", "artistPrefix");
  text("cover-artist", "artist");
  text("cover-extra", "extra");
  $("cover-show-artist").addEventListener("change", () => { cover().showArtist = $("cover-show-artist").checked; edited(); });
  $("cover-frame").addEventListener("change", () => { cover().frame = $("cover-frame").checked; edited(); });
  $("cover-format").addEventListener("change", () => { cover().format = $("cover-format").value === "jpeg" ? "jpeg" : "png"; saveDraft(); });
  $("cover-embed").addEventListener("change", () => { cover().embed = $("cover-embed").checked; saveDraft(); });
  $("cover-export").addEventListener("click", exportCover);

  // Remember the chosen video frame whenever playback stops on it.
  let timer = 0;
  const remember = () => {
    if (!state.coverMode || cover().source !== "video") return;
    clearTimeout(timer);
    timer = setTimeout(() => { if (video.paused && captureFrame()) { refreshCoverPanel(); saveDraft(); } }, 250);
  };
  video.addEventListener("seeked", remember);
  video.addEventListener("pause", remember);
  video.addEventListener("loadeddata", () => { if (state.coverMode) { refreshCoverPanel(); redraw(); } });
  bindCanvasFraming();
  setCoverMode(false);
}
