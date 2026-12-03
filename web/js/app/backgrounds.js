// Dynamic (video / GIF) backgrounds for 流光播放器 and 黑胶歌词, plus the automatic
// light/dark text contrast sampled from them. Both themes share one implementation.

import { el } from "./dom.js";
import { state } from "./state.js";
import { saveDraft } from "./draft.js";
import { drawPreview } from "./render.js";
import { status, updateVinylBackgroundControls, updateFlowBlurControl } from "./ui.js";

const timing = window.SongcutBackgroundTiming;
const lyricContrast = window.SongcutLyricContrast;

function createMotionBackground({ theme, nameKey, blurKey, stillBlurKey, ids, previewId, onStatus }) {
  const videoEl = document.createElement("video");
  videoEl.muted = true; videoEl.loop = true; videoEl.playsInline = true; videoEl.hidden = true;
  videoEl.id = previewId;
  document.body.appendChild(videoEl);
  const cached = document.createElement("canvas");
  cached.width = 960; cached.height = 540;
  const cachedCtx = cached.getContext("2d");
  const bg = {
    theme, nameKey, blurKey, video: videoEl,
    file: null, url: "", loading: false, token: 0, priming: false,
    lastSeekAt: 0, cachedAt: 0, cachedValid: false,
    contrastReset: () => {}
  };

  /** Keep the background video in step with the song position. */
  bg.sync = () => {
    if (!bg.file || state.project.theme !== theme) {
      if (!videoEl.paused) videoEl.pause();
      return;
    }
    const media = state.mediaEl;
    const playing = !!media && !media.paused;
    const target = timing.backgroundTime(media ? media.currentTime : state.currentTime, videoEl.duration);
    const now = performance.now();
    const plan = timing.planSync({
      playing: playing || bg.priming, ready: videoEl.readyState, seeking: videoEl.seeking,
      paused: videoEl.paused, time: videoEl.currentTime, target, duration: videoEl.duration,
      now, lastSeek: bg.lastSeekAt
    });
    if (plan.seek !== null) { bg.lastSeekAt = now; videoEl.currentTime = plan.seek; }
    if (plan.play) videoEl.play().catch(() => {});
    if (plan.pause && !bg.priming) videoEl.pause();
  };

  bg.activeBlurKey = () => (stillBlurKey && !bg.file ? stillBlurKey : blurKey);

  bg.status = () => {
    const name = state.project[nameKey];
    el[ids.status].textContent = bg.file ? "当前背景：" + bg.file.name + "（静音循环）"
      : name ? "请重新导入背景：" + name
      : "背景静音播放，时长不足会循环；重新打开项目后需要重新选择素材。";
    onStatus?.();
  };

  bg.clear = () => {
    bg.token++; bg.loading = false;
    videoEl.pause(); videoEl.removeAttribute("src"); videoEl.load();
    if (bg.url) URL.revokeObjectURL(bg.url);
    bg.url = ""; bg.file = null; bg.cachedValid = false; bg.cachedAt = 0; bg.lastSeekAt = 0;
  };

  /** The image to paint this frame: the live video, or the last good frame while it seeks. */
  bg.frame = () => {
    if (bg.file && videoEl.readyState >= 2 && !videoEl.seeking && videoEl.videoWidth) {
      if (!bg.cachedValid || performance.now() - bg.cachedAt >= 120) {
        const sw = videoEl.videoWidth, sh = videoEl.videoHeight, k = Math.max(960 / sw, 540 / sh), cw = 960 / k, ch = 540 / k;
        cachedCtx.drawImage(videoEl, (sw - cw) / 2, (sh - ch) / 2, cw, ch, 0, 0, 960, 540);
        bg.cachedValid = true; bg.cachedAt = performance.now();
      }
      return videoEl;
    }
    return bg.file && bg.cachedValid ? cached : null;
  };

  async function load(file) {
    const token = ++bg.token;
    bg.loading = true;
    el[ids.status].textContent = "正在加载背景……";
    let url = "";
    try {
      let preview = file;
      if (file.type === "image/gif" || /\.gif$/i.test(file.name)) {
        const response = await fetch("/api/gif-preview", { method: "POST", headers: { "Content-Type": "application/octet-stream" }, body: file });
        if (!response.ok) { const err = await response.json().catch(() => ({})); throw new Error(err.error || "GIF 读取失败"); }
        preview = await response.blob();
      }
      url = URL.createObjectURL(preview);
      const probe = document.createElement("video");
      probe.muted = true; probe.preload = "auto"; probe.src = url;
      await new Promise((resolve, reject) => {
        const timer = setTimeout(() => reject(new Error("背景加载超时")), 15000);
        probe.onloadeddata = () => { clearTimeout(timer); resolve(); };
        probe.onerror = () => { clearTimeout(timer); reject(new Error("背景格式无法播放")); };
      });
      if (token !== bg.token) return;
      bg.clear();
      bg.file = file; bg.url = url; url = "";
      videoEl.src = bg.url; videoEl.load();
      state.project[nameKey] = file.name;
      bg.status(); saveDraft(); drawPreview();
    } catch (error) {
      if (token === bg.token) { bg.status(); status("背景导入失败：" + (error?.message || String(error)), true); }
    } finally {
      if (url) URL.revokeObjectURL(url);
      if (token === bg.token) bg.loading = false;
    }
  }

  bg.bind = () => {
    el[ids.input].addEventListener("change", async event => {
      const file = event.target.files?.[0];
      event.target.value = "";
      if (file) await load(file);
    });
    el[ids.blur].addEventListener("input", event => {
      // Without a dynamic background the slider adjusts the still backdrop (if the theme has one).
      const key = bg.activeBlurKey();
      const limit = stillBlurKey ? 100 : 30;
      state.project[key] = Math.max(0, Math.min(limit, Number(event.target.value) || 0));
      el[ids.blurValue].textContent = String(state.project[key]);
      bg.contrastReset(); saveDraft(); drawPreview();
    });
    el[ids.remove].addEventListener("click", () => {
      bg.clear(); state.project[nameKey] = ""; bg.status(); saveDraft(); drawPreview();
    });
    // Show the first frame right away even when the song is paused.
    videoEl.addEventListener("loadeddata", async () => {
      if (!state.mediaEl || state.mediaEl.paused) {
        bg.priming = true;
        try {
          await videoEl.play();
          await new Promise(resolve => {
            const timer = setTimeout(resolve, 400);
            if (typeof videoEl.requestVideoFrameCallback === "function") videoEl.requestVideoFrameCallback(() => { clearTimeout(timer); resolve(); });
          });
        } catch (_) { /* autoplay may need a user gesture */ }
        bg.priming = false;
      }
      bg.sync(); drawPreview();
    });
    videoEl.addEventListener("seeked", drawPreview);
  };
  return bg;
}

/** Samples the background brightness under each layout group (5x per second) and eases
 *  text between light (0) and dark (1). The export samples its own (contrast.rs). */
function createGroupContrast(bg, regions) {
  const sampler = document.createElement("canvas");
  sampler.width = 320; sampler.height = 180;
  const samplerCtx = sampler.getContext("2d", { willReadFrequently: true });
  const states = Object.create(null);
  let lastSampleAt = 0;
  bg.contrastReset = () => { lastSampleAt = 0; };

  return function groupContrast(group) {
    const s = states[group] || (states[group] = { source: null, tone: "light", amount: 0, sampleAt: 0, lastAt: 0 });
    const videoEl = bg.video;
    if (!bg.file) { s.source = null; return null; }
    if (videoEl.readyState < 2 || videoEl.seeking) return s.source === bg.file ? s.amount : null;
    const now = performance.now(), fresh = s.source !== bg.file;
    const transform = state.project.layouts?.[bg.theme]?.[group];
    const geometry = JSON.stringify(transform || {});
    const moved = s.geometry !== geometry;
    if (fresh || moved || !lastSampleAt || now - s.sampleAt >= 200) {
      try {
        const sw = videoEl.videoWidth, sh = videoEl.videoHeight;
        const k = Math.max(320 / sw, 180 / sh), cw = 320 / k, ch = 180 / k;
        samplerCtx.clearRect(0, 0, 320, 180); samplerCtx.save();
        const blur = state.project[bg.blurKey];
        if (blur > 0) samplerCtx.filter = `blur(${blur / 6}px)`;
        samplerCtx.drawImage(videoEl, (sw - cw) / 2, (sh - ch) / 2, cw, ch, 0, 0, 320, 180); samplerCtx.restore();
        const region = typeof regions === "function" ? regions(group) : regions[group], t = transform || { x: 0, y: 0, scale: 1 };
        const scale = Number(t.scale) || 1, sample = region.sample || [region.x, region.y, region.width, region.height];
        const x = region.x + (Number(t.x) || 0) + (sample[0] - region.x) * scale, y = region.y + (Number(t.y) || 0) + (sample[1] - region.y) * scale;
        const l = Math.max(0, Math.min(319, Math.floor(x / 6))), top = Math.max(0, Math.min(179, Math.floor(y / 6)));
        const right = Math.max(l + 1, Math.min(320, Math.floor((x + sample[2] * scale) / 6)));
        const bottom = Math.max(top + 1, Math.min(180, Math.floor((y + sample[3] * scale) / 6)));
        const data = samplerCtx.getImageData(l, top, right - l, bottom - top).data;
        let sum = 0;
        for (let i = 0; i < data.length; i += 4) sum += .2126 * data[i] + .7152 * data[i + 1] + .0722 * data[i + 2];
        s.tone = lyricContrast.chooseTone(sum / (data.length / 4) / 255, s.tone);
        if (fresh || (moved && (!state.mediaEl || state.mediaEl.paused))) s.amount = s.tone === "dark" ? 1 : 0;
        s.geometry = geometry; s.source = bg.file; s.sampleAt = now; lastSampleAt = now;
      } catch (_) { return null; }
    }
    s.amount = lyricContrast.blendTone(s.amount, s.tone === "dark" ? 1 : 0, (now - s.lastAt) / 1000);
    s.lastAt = now;
    return s.amount;
  };
}

export const flowBackground = createMotionBackground({
  theme: "flow-player", nameKey: "flowBackgroundName", blurKey: "flowBackgroundBlur", stillBlurKey: "flowAmbientBlur",
  previewId: "flow-background-preview-video", onStatus: () => updateFlowBlurControl(),
  ids: { input: "flow-bg-input", blur: "flow-bg-blur", blurValue: "flow-bg-blur-value", remove: "flow-bg-remove", status: "flow-bg-status" }
});

export const vinylBackground = createMotionBackground({
  theme: "vinyl-player", nameKey: "vinylMotionName", blurKey: "vinylBackgroundBlur",
  previewId: "vinyl-motion-preview-video",
  ids: { input: "vinyl-motion-input", blur: "vinyl-motion-blur", blurValue: "vinyl-motion-blur-value", remove: "vinyl-motion-remove", status: "vinyl-motion-status" },
  onStatus: () => updateVinylBackgroundControls()
});

// Sampling rectangles in canvas pixels; `sample` narrows lyrics to the focus line.
// Flow-player elements can be resized, so their rectangles come from the layout.
export const flowContrast = createGroupContrast(flowBackground, group => {
  const b = window.SongcutLayout.box(state.project, group);
  return group === "lyrics" ? { ...b, sample: [b.x + 75, b.y + b.height / 2 - 80, b.width - 235, 110] } : b;
});

export const vinylContrast = createGroupContrast(vinylBackground, {
  lyrics: { x: 1030, y: 296, width: 730, height: 520, sample: [1058, 500, 650, 110] },
  info: { x: 1040, y: 110, width: 700, height: 165 },
  progress: { x: 100, y: 896, width: 1720, height: 66 },
  controls: { x: 838, y: 970, width: 250, height: 72 },
  footer: { x: 100, y: 997, width: 530, height: 36 }
});

/** {group: tone} for the contrast-adaptive elements over the dynamic background (lyrics,
 *  info, progress, controls, footer), or null without one. */
export function contrastFor(theme) {
  const bg = backgroundFor(theme);
  if (!bg?.file) return null;
  const sample = theme === "flow-player" ? flowContrast : vinylContrast;
  const groups = Object.keys(window.SongcutLayout.groups(theme))
    .filter(group => ["lyrics", "info", "progress", "controls", "footer"].includes(group));
  const tones = {};
  for (const group of groups) {
    const tone = sample(group);
    if (tone !== null && tone !== undefined) tones[group] = Math.round(tone * 255) / 255;
  }
  return tones;
}

export function backgroundFor(theme) {
  return theme === "flow-player" ? flowBackground : theme === "vinyl-player" ? vinylBackground : null;
}
