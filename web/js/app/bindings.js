// Event wiring for the media, song info, picture framing and theme panels.

import { el, canvas, audio, video } from "./dom.js";
import { state, videoIsSelected } from "./state.js";
import { sortedLyrics, parseTime, formatTime } from "./project.js";
import { saveDraft } from "./draft.js";
import { drawPreview } from "./render.js";
import {
  status, updateThemeControls, updateHydrogenControls, refreshHydrogenPalette, applyVisualTransform,
  updateVisualControls, updateVinylBackgroundControls, loadVinylBackgroundData, sampleVinylBackground,
  updateLyricDisplayButtons, loadCoverData, updateRecordSpeed
} from "./ui.js";
import { updateTransport, onTimeChange, cancelVideoFrameDraw, onMediaPlay, onMediaPause, setCurrentTime } from "./transport.js";
import { vinylBackground } from "./backgrounds.js";
import { portraitCoverFrame } from "./render-portrait.js";

const layout = window.SongcutLayout;
const vinylTheme = window.SongcutVinylTheme;
const hydrogenTheme = window.SongcutHydrogenTheme;
const centerRecord = window.SongcutCenterRecord;

function edited() {
  saveDraft();
  drawPreview();
}

function bindMetadata() {
  const pairs = [
    ["song-title", "title"], ["song-artist", "artist"], ["song-album", "album"],
    ["song-tags", "tags"], ["song-footer", "footer"], ["song-description", "description"]
  ];
  for (const [id, key] of pairs) {
    el[id].addEventListener("input", () => { state.project[key] = el[id].value; edited(); });
  }
  el["song-duration"].addEventListener("change", () => {
    const duration = parseTime(el["song-duration"].value);
    if (duration > 0) {
      state.project.duration = duration;
      updateTransport();
      edited();
    } else {
      el["song-duration"].value = formatTime(state.project.duration);
    }
  });
}

function importMedia(file, kind) {
  if (!file) return;
  const project = state.project;
  const replacingMedia = !!state.mediaURL;
  if (state.mediaEl === video) cancelVideoFrameDraw();
  if (state.mediaEl) state.mediaEl.pause();
  if (state.mediaURL) URL.revokeObjectURL(state.mediaURL);
  state.mediaKind = kind;
  state.mediaFile = file;
  if (replacingMedia) project.videoTransform = { x: 0, y: 0, scale: 1 };
  if (kind === "audio" || replacingMedia || !project.coverData) project.visualSource = kind === "video" ? "video" : "cover";
  state.mediaEl = kind === "video" ? video : audio;
  state.mediaURL = URL.createObjectURL(file);
  state.mediaEl.src = state.mediaURL;
  state.mediaEl.load();
  if (kind === "video") {
    sampleVinylBackground(state.mediaURL);
  } else {
    state.vinylSampleToken++;
    state.vinylPaletteStatus = "未导入视频时使用内置深蓝渐变。";
    updateVinylBackgroundControls();
  }
  el["media-name"].textContent = kind === "audio" ? file.name : "MP3、WAV 等格式";
  el["video-name"].textContent = kind === "video" ? file.name : "MP4、WebM 等格式";
  updateVisualControls();
  edited();
  status("已载入本地素材：" + file.name);
}

function bindMedia() {
  el["media-input"].addEventListener("change", () => importMedia(el["media-input"].files?.[0], "audio"));
  el["video-input"].addEventListener("change", () => importMedia(el["video-input"].files?.[0], "video"));
  for (const element of [audio, video]) {
    element.addEventListener("loadedmetadata", () => {
      if (element !== state.mediaEl) return;
      if (Number.isFinite(element.duration) && element.duration > 0) {
        state.project.duration = element.duration;
        el["song-duration"].value = formatTime(element.duration);
        saveDraft();
      }
      state.currentTime = 0;
      if (element === video && videoIsSelected()) applyVisualTransform(state.project.videoTransform);
      updateTransport();
      drawPreview();
    });
    element.addEventListener("loadeddata", () => {
      if (element !== state.mediaEl) return;
      refreshHydrogenPalette();
      drawPreview();
    });
    element.addEventListener("timeupdate", onTimeChange);
    element.addEventListener("seeked", () => {
      if (element !== state.mediaEl) return;
      state.currentTime = element.currentTime;
      updateTransport();
      drawPreview();
    });
    element.addEventListener("play", () => onMediaPlay(element));
    element.addEventListener("pause", () => onMediaPause(element));
    element.addEventListener("ended", () => onMediaPause(element));
  }
  el["cover-input"].addEventListener("change", () => {
    const file = el["cover-input"].files?.[0];
    if (!file) return;
    const reader = new FileReader();
    reader.onload = () => {
      state.project.coverData = String(reader.result || "");
      state.project.coverTransform = { x: 0, y: 0, scale: 1 };
      state.project.visualSource = "cover";
      loadCoverData(state.project.coverData);
      el["cover-name"].textContent = file.name;
      saveDraft();
    };
    reader.onerror = () => status("封面读取失败。", true);
    reader.readAsDataURL(file);
  });
}

/** Square / circle that the cover or video occupies for the current theme. */
function activeFrame() {
  switch (state.project.theme) {
    case "flow-player": {
      const b = layout.box(state.project, "cover");
      return { x: b.x, y: b.y, width: b.width, height: b.height, size: Math.max(b.width, b.height) };
    }
    case "center-record": return centerRecord.LABEL;
    case "immersive-lyrics":
    case "turntable-player": return portraitCoverFrame(state.project.theme);
    case "vinyl-player": return vinylTheme.LABEL;
    default: return hydrogenTheme.ART;
  }
}

function canAdjustPicture() {
  return videoIsSelected() || (state.project.visualSource === "cover" && !!state.project.coverData);
}

function bindPictureFraming() {
  const project = () => state.project;
  const currentTransform = () => videoIsSelected() ? project().videoTransform : project().coverTransform;
  el["visual-source-video"].addEventListener("click", () => {
    if (state.mediaKind !== "video") return;
    project().visualSource = "video";
    refreshHydrogenPalette();
    updateVisualControls();
    edited();
  });
  el["visual-source-cover"].addEventListener("click", () => {
    if (!project().coverData) return;
    project().visualSource = "cover";
    refreshHydrogenPalette();
    updateVisualControls();
    edited();
  });
  el["remove-cover"].addEventListener("click", () => {
    project().coverData = "";
    project().visualSource = "video";
    el["cover-input"].value = "";
    loadCoverData("");
    refreshHydrogenPalette(true);
    edited();
  });
  el["video-zoom"].addEventListener("input", () => {
    if (!canAdjustPicture()) return;
    applyVisualTransform({ ...currentTransform(), scale: Number(el["video-zoom"].value) });
    saveDraft();
  });
  el["video-reset"].addEventListener("click", () => {
    if (!canAdjustPicture()) return;
    applyVisualTransform({ x: 0, y: 0, scale: 1 });
    saveDraft();
  });

  // Drag inside the cover area to pan; wheel to zoom.
  const canvasPoint = event => {
    const rect = canvas.getBoundingClientRect();
    return layout.unmapPoint(project(), "cover", {
      x: (event.clientX - rect.left) * canvas.width / rect.width,
      y: (event.clientY - rect.top) * canvas.height / rect.height
    });
  };
  const isRecord = () => ["vinyl-player", "center-record", "turntable-player"].includes(project().theme);
  const insideCover = point => {
    if (state.layoutUi?.editing() || !layout.transform(project(), "cover").visible) return false;
    const frame = activeFrame();
    if (isRecord()) return Math.hypot(point.x - frame.cx, point.y - frame.cy) <= frame.radius;
    return point.x >= frame.x && point.x <= frame.x + (frame.width ?? frame.size) &&
      point.y >= frame.y && point.y <= frame.y + (frame.height ?? frame.size);
  };
  canvas.addEventListener("pointerdown", event => {
    if (state.exportState || state.coverMode) return;   // cover mode pans its own background (cover.js)
    const point = canvasPoint(event);
    if (!canAdjustPicture() || !insideCover(point)) {
      // Outside edit mode a drag only pans the picture inside the cover; say how to move elements.
      if (!state.layoutUi?.editing() && Object.keys(layout.groups(project().theme)).length) {
        status("要移动或缩放画面中的元素，请先点预览上方的“编辑排版”。");
      }
      return;
    }
    const transform = currentTransform();
    state.videoDrag = {
      id: event.pointerId, startX: point.x, startY: point.y,
      originX: transform.x, originY: transform.y, scale: transform.scale, frameSize: activeFrame().size,
      // On a spinning record, drag in the label's rotated coordinates.
      angle: isRecord() ? vinylTheme.rotationAngle(state.currentTime, project().vinylSecondsPerTurn) : 0
    };
    canvas.setPointerCapture(event.pointerId);
    canvas.classList.add("is-panning");
    event.preventDefault();
  });
  canvas.addEventListener("pointermove", event => {
    const drag = state.videoDrag;
    if (state.exportState) {
      state.videoDrag = null;
      canvas.classList.remove("is-panning");
      return;
    }
    if (!drag || drag.id !== event.pointerId) return;
    const point = canvasPoint(event);
    const screenX = (point.x - drag.startX) / drag.frameSize;
    const screenY = (point.y - drag.startY) / drag.frameSize;
    const localX = screenX * Math.cos(drag.angle) + screenY * Math.sin(drag.angle);
    const localY = -screenX * Math.sin(drag.angle) + screenY * Math.cos(drag.angle);
    applyVisualTransform({ x: drag.originX + localX, y: drag.originY + localY, scale: drag.scale });
  });
  const finishDrag = event => {
    if (!state.videoDrag || state.videoDrag.id !== event.pointerId) return;
    state.videoDrag = null;
    canvas.classList.remove("is-panning");
    saveDraft();
  };
  canvas.addEventListener("pointerup", finishDrag);
  canvas.addEventListener("pointercancel", finishDrag);
  canvas.addEventListener("wheel", event => {
    if (state.exportState || state.coverMode || !canAdjustPicture() || !insideCover(canvasPoint(event))) return;
    event.preventDefault();
    const transform = currentTransform();
    applyVisualTransform({ ...transform, scale: transform.scale * Math.exp(-event.deltaY * 0.001) });
    saveDraft();
  }, { passive: false });
}

function bindVinylSettings() {
  const project = () => state.project;
  const useStillBackground = mode => {
    vinylBackground.clear();
    project().vinylMotionName = "";
    vinylBackground.status();
    project().vinylBackgroundMode = mode;
    updateVinylBackgroundControls();
    edited();
  };
  // 沉浸歌词: flowing background, 10-bit export.
  el["immersive-flow"].addEventListener("change", () => {
    project().immersiveFlow = el["immersive-flow"].checked; drawPreview(); saveDraft();
  });
  el["immersive-10bit"].addEventListener("change", () => { project().immersive10bit = el["immersive-10bit"].checked; saveDraft(); });
  el["immersive-video-backdrop"].addEventListener("change", () => {
    project().immersiveVideoBackdrop = el["immersive-video-backdrop"].checked; drawPreview(); saveDraft();
  });
  el["immersive-backdrop-blur"].addEventListener("input", () => {
    project().immersiveBackdropBlur = window.SongcutPortrait.backdropBlur({ immersiveBackdropBlur: el["immersive-backdrop-blur"].value });
    el["immersive-backdrop-blur-value"].textContent = String(project().immersiveBackdropBlur);
    drawPreview();
  });
  el["immersive-backdrop-blur"].addEventListener("change", saveDraft);
  for (const prefix of ["vinyl", "center-record"]) {
    const id = prefix + "-speed";
    el[id].addEventListener("input", () => {
      project().vinylSecondsPerTurn = vinylTheme.normalizeSecondsPerTurn(el[id].value);
      updateRecordSpeed(prefix);
      drawPreview();
    });
    el[id].addEventListener("change", saveDraft);
    // 不旋转: 0 s/turn; unticking goes back to the slider's speed.
    el[prefix + "-still"].addEventListener("change", () => {
      project().vinylSecondsPerTurn = el[prefix + "-still"].checked ? 0 : vinylTheme.normalizeSecondsPerTurn(el[id].value);
      updateRecordSpeed(prefix);
      drawPreview();
      saveDraft();
    });
  }
  el["vinyl-bg-video"].addEventListener("click", () => useStillBackground("video-color"));
  el["vinyl-bg-image"].addEventListener("click", () => useStillBackground("custom-image"));
  el["vinyl-bg-input"].addEventListener("change", async () => {
    const file = el["vinyl-bg-input"].files?.[0];
    if (!file) return;
    if (!/^image\/(png|jpeg|webp)$/.test(file.type) || file.size > 20_000_000) {
      el["vinyl-bg-input"].value = "";
      return status("请导入 20 MB 以内的 PNG、JPG 或 WebP 背景图片。", true);
    }
    let bitmap = null;
    try {
      // Store a 1920x1080 JPEG crop so the project JSON stays reasonably small.
      bitmap = await createImageBitmap(file);
      const prepared = document.createElement("canvas");
      prepared.width = 1920; prepared.height = 1080;
      const target = prepared.getContext("2d", { alpha: false });
      const scale = Math.max(1920 / bitmap.width, 1080 / bitmap.height);
      const cropW = 1920 / scale, cropH = 1080 / scale;
      target.drawImage(bitmap, (bitmap.width - cropW) / 2, (bitmap.height - cropH) / 2, cropW, cropH, 0, 0, 1920, 1080);
      vinylBackground.clear(); project().vinylMotionName = ""; vinylBackground.status();
      project().vinylBackgroundData = prepared.toDataURL("image/jpeg", .86);
      project().vinylBackgroundMode = "custom-image";
      loadVinylBackgroundData(project().vinylBackgroundData);
      updateVinylBackgroundControls();
      saveDraft();
      status("已导入黑胶主题背景图片。");
    } catch (_) {
      status("背景图片读取失败，已保留原来的背景。", true);
    } finally {
      if (bitmap) bitmap.close();
      el["vinyl-bg-input"].value = "";
    }
  });
  el["vinyl-bg-remove"].addEventListener("click", () => {
    project().vinylBackgroundData = "";
    project().vinylBackgroundMode = "video-color";
    loadVinylBackgroundData("");
    updateVinylBackgroundControls();
    saveDraft();
  });
}

function bindThemeAndPlayback() {
  const project = () => state.project;
  el["theme-select"].addEventListener("change", () => {
    const next = el["theme-select"].value;
    // The hydrogen sweep is designed around the scrolling display.
    if (next === "hydrogen-player" && project().theme !== next) project().lyricDisplay = "scroll";
    project().theme = next;
    updateThemeControls();
    updateLyricDisplayButtons();
    edited();
  });
  el["hydrogen-appearance"].addEventListener("change", () => {
    project().hydrogenAppearance = el["hydrogen-appearance"].value;
    edited();
  });
  for (const [id, key] of [["hydrogen-brightness", "hydrogenBrightness"], ["hydrogen-gradient-strength", "hydrogenGradientStrength"]]) {
    el[id].addEventListener("input", () => {
      project()[key] = Number(el[id].value);
      updateHydrogenControls();
      edited();
    });
  }
  for (const [id, mode] of [["lyric-style-timeline", "timeline"], ["lyric-style-scroll", "scroll"]]) {
    el[id].addEventListener("click", () => {
      project().lyricDisplay = mode;
      updateLyricDisplayButtons();
      edited();
    });
  }
  el["play-toggle"].addEventListener("click", async () => {
    const media = state.mediaEl;
    if (!media) return status("先导入一段音频或视频，才能播放。", true);
    if (!media.paused) media.pause();
    else {
      try { await media.play(); }
      catch (error) { status("无法播放素材：" + (error?.message || String(error)), true); }
    }
    updateTransport();
  });
  el.seek.addEventListener("input", () => setCurrentTime(Number(el.seek.value)));
  el["prev-line"].addEventListener("click", () => {
    const earlier = sortedLyrics(project()).map(line => parseTime(line.time)).filter(time => time < state.currentTime - .5);
    setCurrentTime(earlier.length ? earlier[earlier.length - 1] : 0);
  });
  el["next-line"].addEventListener("click", () => {
    const next = sortedLyrics(project()).find(line => parseTime(line.time) > state.currentTime + .1);
    setCurrentTime(next ? parseTime(next.time) : project().duration);
  });
}

export function bindPanels() {
  bindMetadata();
  bindMedia();
  bindPictureFraming();
  bindVinylSettings();
  bindThemeAndPlayback();
}
