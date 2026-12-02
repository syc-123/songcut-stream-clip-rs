// Project data: defaults, normalization of imported / saved JSON, and time helpers.
// Pure functions only (no DOM), so they are easy to test and reuse.

const layout = window.SongcutLayout;
const vinylTheme = window.SongcutVinylTheme;
const hydrogenTheme = window.SongcutHydrogenTheme;

export const THEMES = ["flow-player", "vinyl-player", "hydrogen-player", "center-record", "immersive-lyrics", "turntable-player"];
export const DEFAULT_THEME = "flow-player";

export function blankProject() {
  return {
    version: 2,
    layouts: layout.normalizeLayouts(),
    title: "",
    artist: "",
    album: "歌回切片 / SIDE A",
    duration: 228,
    tags: "歌回 切片",
    footer: "CREATED LOCALLY",
    description: "",
    coverData: "",
    visualSource: "video",
    videoTransform: { x: 0, y: 0, scale: 1 },
    coverTransform: { x: 0, y: 0, scale: 1 },
    /** 视频封面 settings (web/js/lib/cover-styles.js). */
    cover: window.SongcutCover.normalizeCover(),
    lyrics: [],
    flowBackgroundName: "",
    flowBackgroundBlur: 0,
    flowAmbientBlur: 40,
    lyricDisplay: "timeline",
    vinylBackgroundMode: "video-color",
    vinylMotionName: "", vinylBackgroundBlur: 0,
    vinylBackgroundColors: [...vinylTheme.DEFAULT_GRADIENT],
    vinylBackgroundData: "",
    vinylSecondsPerTurn: 40,
    /** 沉浸歌词: slowly flowing background; 10-bit H.264 export. */
    immersiveFlow: true,
    immersive10bit: false,
    /** 沉浸歌词: blur the playing video behind everything (video source); blur in px. */
    immersiveVideoBackdrop: true,
    immersiveBackdropBlur: 80,
    ...hydrogenTheme.normalizeSettings(),
    theme: DEFAULT_THEME
  };
}

/** Accepts anything (old drafts, imported JSON) and returns a complete, valid project.
 *  Projects made with the removed 暖纸唱片 / 雨后便利店 themes open as 流光播放器;
 *  the removed 画面挂件 (pendants) field is dropped. */
export function normalizeProject(input) {
  const base = blankProject();
  const value = input && typeof input === "object" ? input : {};
  base.layouts = layout.normalizeLayouts(value.layouts);
  for (const key of ["title", "artist", "album", "tags", "footer", "description", "coverData", "flowBackgroundName", "vinylMotionName"]) {
    if (typeof value[key] === "string") base[key] = value[key];
  }
  const blur = Number(value.flowBackgroundBlur);
  if (Number.isFinite(blur)) base.flowBackgroundBlur = Math.max(0, Math.min(100, blur));
  const ambientBlur = Number(value.flowAmbientBlur);
  if (Number.isFinite(ambientBlur)) base.flowAmbientBlur = Math.max(0, Math.min(100, ambientBlur));
  const vinylBlur = Number(value.vinylBackgroundBlur);
  if (Number.isFinite(vinylBlur)) base.vinylBackgroundBlur = Math.max(0, Math.min(30, vinylBlur));
  if (value.visualSource === "cover") base.visualSource = "cover";
  if (value.lyricDisplay === "scroll") base.lyricDisplay = "scroll";
  if (THEMES.includes(value.theme)) base.theme = value.theme;
  Object.assign(base, hydrogenTheme.normalizeSettings(value));
  if (value.vinylBackgroundMode === "custom-image") base.vinylBackgroundMode = "custom-image";
  base.vinylBackgroundColors = vinylTheme.normalizeGradientColors(value.vinylBackgroundColors);
  base.vinylSecondsPerTurn = vinylTheme.normalizeSecondsPerTurn(value.vinylSecondsPerTurn);
  if (typeof value.vinylBackgroundData === "string" && /^data:image\/(?:png|jpeg|webp);base64,/.test(value.vinylBackgroundData)) {
    base.vinylBackgroundData = value.vinylBackgroundData;
  }
  for (const transformKey of ["videoTransform", "coverTransform"]) {
    if (value[transformKey] && typeof value[transformKey] === "object") {
      for (const key of ["x", "y", "scale"]) {
        const number = Number(value[transformKey][key]);
        if (Number.isFinite(number)) base[transformKey][key] = number;
      }
      base[transformKey].scale = Math.min(3, Math.max(1, base[transformKey].scale));
    }
  }
  const duration = Number(value.duration);
  if (Number.isFinite(duration) && duration > 0) base.duration = duration;
  if (Array.isArray(value.lyrics)) {
    base.lyrics = value.lyrics.slice(0, 1000).map((line, index) => ({
      id: Number.isFinite(Number(line.id)) ? Number(line.id) : Date.now() + index,
      time: typeof line.time === "string" ? line.time : formatTime(Number(line.time) || 0),
      text: String(line.text || ""),
      translation: String(line.translation || "")
    }));
  }
  base.cover = window.SongcutCover.normalizeCover(value.cover);
  base.immersiveFlow = value.immersiveFlow !== false;
  base.immersive10bit = value.immersive10bit === true;
  base.immersiveVideoBackdrop = value.immersiveVideoBackdrop !== false;
  base.immersiveBackdropBlur = window.SongcutPortrait.backdropBlur(value);
  return base;
}

export function parseTime(raw) {
  if (typeof raw === "number") return Number.isFinite(raw) ? Math.max(0, raw) : 0;
  const parts = String(raw || "").trim().split(":").map(Number);
  if (!parts.length || parts.some(part => !Number.isFinite(part) || part < 0)) return 0;
  if (parts.length === 1) return parts[0];
  if (parts.length === 2) return parts[0] * 60 + parts[1];
  return parts[0] * 3600 + parts[1] * 60 + parts[2];
}

export function formatTime(seconds, precise = false) {
  const safe = Math.max(0, Number(seconds) || 0);
  const hours = Math.floor(safe / 3600);
  const minutes = Math.floor((safe % 3600) / 60);
  const sec = Math.floor(safe % 60);
  const stamp = (hours ? String(hours).padStart(2, "0") + ":" : "") +
    String(minutes).padStart(2, "0") + ":" + String(sec).padStart(2, "0");
  return precise ? stamp + "." + String(Math.floor((safe % 1) * 100 + 1e-7)).padStart(2, "0") : stamp;
}

export function sortedLyrics(project) {
  return [...project.lyrics].sort((a, b) => parseTime(a.time) - parseTime(b.time));
}

/** Index of the line being sung at `seconds` (-1 before the first line). */
export function activeIndex(lines, seconds) {
  let index = -1;
  for (let i = 0; i < lines.length; i++) {
    if (parseTime(lines[i].time) <= seconds + 0.02) index = i;
    else break;
  }
  return index;
}

/** Fractional row index for the 0.3 s eased scroll (mirrored by studio/common.py). */
export function scrollCenterIndex(lines, seconds) {
  if (!lines.length) return 0;
  const times = lines.map(line => parseTime(line.time));
  if (seconds <= times[0]) return 0;
  let target = 0;
  for (let index = 1; index < times.length; index++) {
    if (times[index] <= seconds) target = index;
    else break;
  }
  if (target === 0) return 0;
  const transitionStart = times[target];
  if (transitionStart <= times[target - 1]) return target;
  const progress = Math.max(0, Math.min(1, (seconds - transitionStart) / 0.3));
  const eased = 1 - Math.pow(1 - progress, 3);
  return target - 1 + eased;
}

export function fileStem(project) {
  return (project.title || "歌切视频").replace(/[\\/:*?"<>|]/g, "_").slice(0, 60);
}
