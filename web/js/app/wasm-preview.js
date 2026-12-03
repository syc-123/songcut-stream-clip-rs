// The preview renderer: the export's own frame code (crates/wasm, songcut_wasm.wasm).
// The page tells it the project and what moves (video frames, the dynamic background's
// brightness); it draws the same picture the exported MP4 has at that moment.
//
// It runs on the page's thread so a redraw is finished when drawPreview() returns (the UI
// tests read pixels right after a click). A build (scene + frame plan) happens only when the
// project or the media setup changes; playing just renders.

import { canvas, ctx, video, coverFrame } from "./dom.js";
import { state, mediaDuration, videoIsSelected } from "./state.js";
import { backgroundFor, contrastFor } from "./backgrounds.js";

const { getVideoPlacement } = window.SongcutVideoFrame;
const encoder = new TextEncoder();
const decoder = new TextDecoder();
const ROLE_IDS = { ambient: 0, backdrop: 1, background: 2, cover: 3 };

let api = null;
let failure = "";
/** The current build: {key, width, height, needs, frame}. */
let built = null;
let lastContrast = "";
/** Font files asked for and their state ("loading" | "done" | "failed"). */
const fonts = new Map();
const fontWaiters = new Set();
/** Redraws the preview (fonts arrived, a video frame became available). */
let redraw = () => {};
/** One scratch canvas and one wasm buffer per moving input. */
const scratch = new Map();

// ---- WebAssembly plumbing ----

function memory() {
  return new Uint8Array(api.memory.buffer);
}

/** Copy bytes into a fresh wasm allocation; returns [pointer, length]. */
function put(bytes) {
  const ptr = api.alloc(bytes.length);
  memory().set(bytes, ptr);
  return [ptr, bytes.length];
}

/** Call `fn(ptr, len, ...)` with `text` as UTF-8, freeing it afterwards. */
function withText(text, fn) {
  const [ptr, len] = put(encoder.encode(text));
  try {
    return fn(ptr, len);
  } finally {
    api.dealloc(ptr, len);
  }
}

function outJson(len) {
  return JSON.parse(decoder.decode(memory().slice(api.out_ptr(), api.out_ptr() + len)));
}

// ---- loading ----

/** Load the renderer and the studio's font list. Call once before the first drawPreview(). */
export async function loadRenderer(redrawPreview) {
  redraw = redrawPreview || redraw;
  try {
    const response = await fetch("/wasm/songcut_wasm.wasm", { cache: "no-cache" });
    if (!response.ok) {
      const body = await response.json().catch(() => ({}));
      throw new Error(body.error || "HTTP " + response.status);
    }
    const { instance } = await WebAssembly.instantiate(await response.arrayBuffer(), {});
    api = instance.exports;
    const registry = await (await fetch("/api/font-registry", { cache: "no-store" })).text();
    withText(registry, (ptr, len) => api.fonts_init(ptr, len));
  } catch (error) {
    api = null;
    failure = error?.message || String(error);
  }
}

export function rendererFailure() {
  return failure;
}

/** Fetch font files the renderer asked for; rebuild and redraw once they are in. */
function requestFonts(paths) {
  const fresh = paths.filter(path => !fonts.has(path));
  if (!fresh.length) return;
  for (const path of fresh) fonts.set(path, "loading");
  const loading = Promise.all(fresh.map(async path => {
    try {
      const response = await fetch("/api/font-file?path=" + encodeURIComponent(path));
      if (!response.ok) throw new Error(String(response.status));
      const data = new Uint8Array(await response.arrayBuffer());
      const [dataPtr, dataLen] = put(data);   // taken over by the renderer
      withText(path, (ptr, len) => api.fonts_provide(ptr, len, dataPtr, dataLen));
      fonts.set(path, "done");
    } catch (_) {
      fonts.set(path, "failed");
    }
  })).then(() => {
    fontWaiters.delete(loading);
    built = null;   // the still layers were painted without these fonts
    redraw();
  });
  fontWaiters.add(loading);
}

/** Resolves when every font asked for so far has arrived (and the picture was redrawn). */
export async function fontsSettled() {
  while (fontWaiters.size) await Promise.all([...fontWaiters]);
}

// ---- building ----

/** What the export would be given right now (export.js sends the same). */
function currentRequest() {
  const project = state.project;
  const useVideo = videoIsSelected();
  const bg = backgroundFor(project.theme);
  const placement = useVideo && video.videoWidth && video.videoHeight
    ? getVideoPlacement(video.videoWidth, video.videoHeight, coverFrame.size, project.videoTransform)
    : null;
  return {
    project: { ...project, coverData: useVideo ? "" : project.coverData, cover: undefined },
    options: { duration: mediaDuration(), useVideo, backgroundVideo: !!bg?.file, placement }
  };
}

/** A cheap identity for long strings (pictures as data URLs) in the build key. */
function keyOf(request) {
  return JSON.stringify(request, (_, value) => {
    if (typeof value !== "string" || value.length < 4096) return value;
    let hash = 0;
    for (let i = 0; i < value.length; i += 61) hash = (hash * 31 + value.charCodeAt(i)) | 0;
    return `#${value.length}:${hash}:${value.slice(-64)}`;
  });
}

function build(request, key) {
  const len = withText(JSON.stringify(request.project), (projectPtr, projectLen) =>
    withText(JSON.stringify(request.options), (optionsPtr, optionsLen) =>
      api.preview_build(projectPtr, projectLen, optionsPtr, optionsLen)));
  built = { key, ...outJson(len) };
  lastContrast = "";
}

// ---- moving inputs ----

function scratchFor(need) {
  let entry = scratch.get(need.role);
  if (!entry || entry.canvas.width !== need.width || entry.canvas.height !== need.height) {
    const surface = document.createElement("canvas");
    surface.width = need.width;
    surface.height = need.height;
    if (entry) api.dealloc(entry.ptr, entry.len);
    const len = need.width * need.height * 4;
    entry = { canvas: surface, g: surface.getContext("2d", { willReadFrequently: true }), ptr: api.alloc(len), len };
    scratch.set(need.role, entry);
  }
  return entry;
}

/** The picture a need is cut from, or null while it is not decoded. */
function sourceFor(role) {
  if (role === "background") return backgroundFor(state.project.theme)?.frame() || null;
  if (!videoIsSelected() || video.readyState < 2 || !video.videoWidth) return null;
  return video;
}

/** Draw `source` the way the export prepares that input: cover-fit and blurred, or placed. */
function capture(need, source) {
  const { g, ptr } = scratchFor(need);
  const W = need.width, H = need.height;
  const sw = source.videoWidth || source.width, sh = source.videoHeight || source.height;
  if (!sw || !sh) return;
  g.save();
  g.fillStyle = "#000";
  g.fillRect(0, 0, W, H);
  if (need.rect) {
    g.drawImage(source, need.rect[0], need.rect[1], need.rect[2], need.rect[3]);
  } else {
    const k = Math.max(W / sw, H / sh), cw = W / k, ch = H / k;
    const draw = () => g.drawImage(source, (sw - cw) / 2, (sh - ch) / 2, cw, ch, 0, 0, W, H);
    draw();
    // Blurring over the sharp copy keeps the edges filled (FFmpeg's blur repeats the edge).
    if (need.blur > 0) {
      g.filter = `blur(${need.blur}px)`;
      draw();
    }
  }
  g.restore();
  memory().set(g.getImageData(0, 0, W, H).data, ptr);
  scratch.get(need.role).valid = true;
  api.preview_set_input(ROLE_IDS[need.role], ptr, W, H);
}

/** Redraw once `element` has a frame to show (it was seeking or still loading). */
let waiting = null;
function redrawWhenReady(element) {
  if (!element?.addEventListener || waiting === element) return;
  waiting = element;
  const done = () => {
    for (const name of ["seeked", "loadeddata", "canplay"]) element.removeEventListener(name, done);
    waiting = null;
    redraw();
  };
  for (const name of ["seeked", "loadeddata", "canplay"]) element.addEventListener(name, done);
}

function supplyInputs() {
  for (const need of built.needs) {
    const source = sourceFor(need.role);
    if (!source) {
      // Keep the last frame (a rebuild starts without inputs) and redraw when a new one is in.
      const entry = scratch.get(need.role);
      if (entry?.valid && entry.canvas.width === need.width && entry.canvas.height === need.height) {
        api.preview_set_input(ROLE_IDS[need.role], entry.ptr, need.width, need.height);
      }
      redrawWhenReady(need.role === "background" ? backgroundFor(state.project.theme)?.video : video);
      continue;
    }
    try {
      capture(need, source);
    } catch (_) {
      // A frame can be between decodes; the previous one stays.
    }
  }
}

/** Light / dark text over the dynamic background, as the page samples it. */
function supplyContrast() {
  const tones = contrastFor(state.project.theme);
  const text = tones ? JSON.stringify(tones) : "";
  if (!text || text === lastContrast) return;
  lastContrast = text;
  withText(text, (ptr, len) => api.preview_set_contrast(ptr, len));
}

// ---- drawing ----

function paintFailure() {
  ctx.fillStyle = "#101820";
  ctx.fillRect(0, 0, canvas.width, canvas.height);
  ctx.fillStyle = "#e8eef5";
  ctx.font = "32px 'Microsoft YaHei', sans-serif";
  ctx.textAlign = "center";
  ctx.fillText("预览渲染器未能载入", canvas.width / 2, canvas.height / 2 - 24);
  ctx.font = "22px 'Microsoft YaHei', sans-serif";
  ctx.fillText(failure || "正在载入……", canvas.width / 2, canvas.height / 2 + 24);
  ctx.textAlign = "left";
}

/** Draw the current moment into the preview canvas. */
export function renderFrame() {
  if (!api) {
    paintFailure();
    return;
  }
  const request = currentRequest();
  const key = keyOf(request);
  if (!built || built.key !== key) build(request, key);
  supplyInputs();
  supplyContrast();
  const ptr = api.preview_render(state.currentTime);
  if (!ptr || canvas.width !== built.width || canvas.height !== built.height) return;
  const pixels = new Uint8ClampedArray(api.memory.buffer, ptr, built.width * built.height * 4);
  ctx.putImageData(new ImageData(pixels, built.width, built.height), 0, 0);
  const missing = outJson(api.fonts_missing());
  if (missing.length) requestFonts(missing);
}

/** Where the picture (cover / video) sits for dragging and zooming it: {x, y, width, height,
 *  size} and, for round covers, {cx, cy, radius}; null before the first build. */
export function pictureFrame() {
  return built?.frame || null;
}
