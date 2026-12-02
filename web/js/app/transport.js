// Playback: the transport bar under the preview and the redraw loop while playing.

import { el, video } from "./dom.js";
import { state, mediaDuration, isPlaying } from "./state.js";
import { sortedLyrics, activeIndex, formatTime } from "./project.js";
import { drawPreview } from "./render.js";
import { flowBackground, vinylBackground } from "./backgrounds.js";

const PLAY_ICON = '<svg class="transport-icon" viewBox="0 0 24 24" aria-hidden="true"><path d="M8 6.8c0-1.1 1.2-1.7 2.2-1.1l8.1 5.1a1.4 1.4 0 0 1 0 2.4l-8.1 5.1A1.4 1.4 0 0 1 8 17.2z"/></svg>';
const PAUSE_ICON = '<svg class="transport-icon pause-icon" viewBox="0 0 24 24" aria-hidden="true"><rect x="6.7" y="5.8" width="4.2" height="12.4" rx="2.1"/><rect x="13.1" y="5.8" width="4.2" height="12.4" rx="2.1"/></svg>';

export function updateTransport() {
  const duration = mediaDuration();
  el["time-readout"].textContent = formatTime(state.currentTime) + " / " + formatTime(duration);
  el.seek.max = String(Math.max(1, duration));
  el.seek.value = String(Math.min(state.currentTime, duration));
  const playLabel = isPlaying() ? "暂停" : "播放";
  if (el["play-toggle"].getAttribute("aria-label") !== playLabel) {
    el["play-toggle"].innerHTML = isPlaying() ? PAUSE_ICON : PLAY_ICON;
    el["play-toggle"].setAttribute("aria-label", playLabel);
  }
  // Highlight the line being sung in the lyric editor.
  const lines = sortedLyrics(state.project);
  const active = lines[activeIndex(lines, state.currentTime)]?.id ?? null;
  if (active !== state.lastActiveId) {
    state.lastActiveId = active;
    document.querySelectorAll(".lyric-row").forEach(row => {
      row.classList.toggle("is-active", Number(row.dataset.id) === active);
    });
  }
}

export function onTimeChange() {
  state.currentTime = state.mediaEl ? state.mediaEl.currentTime : state.currentTime;
  updateTransport();
  if (!isPlaying()) drawPreview();
}

export function cancelVideoFrameDraw() {
  if (state.videoFrameRequest && typeof video.cancelVideoFrameCallback === "function") {
    video.cancelVideoFrameCallback(state.videoFrameRequest);
  }
  state.videoFrameRequest = 0;
}

/** While a video plays, redraw once per decoded video frame (smoother than rAF). */
export function scheduleVideoFrameDraw() {
  if (state.mediaEl !== video || video.paused || state.videoFrameRequest || typeof video.requestVideoFrameCallback !== "function") return;
  state.videoFrameRequest = video.requestVideoFrameCallback(() => {
    state.videoFrameRequest = 0;
    if (state.mediaEl !== video || video.paused) return;
    state.currentTime = video.currentTime;
    updateTransport();
    drawPreview();
    scheduleVideoFrameDraw();
  });
}

export function onMediaPlay(element) {
  updateTransport();
  if (element === video) scheduleVideoFrameDraw();
}

export function onMediaPause(element) {
  if (element === video) cancelVideoFrameDraw();
  updateTransport();
}

export function setCurrentTime(seconds) {
  const target = Math.max(0, Math.min(seconds, mediaDuration() || 0));
  state.currentTime = target;
  if (state.mediaEl && state.mediaEl.readyState >= 1) state.mediaEl.currentTime = target;
  updateTransport();
  drawPreview();
}

export function animationLoop() {
  flowBackground.sync();
  vinylBackground.sync();
  if (state.mediaEl === video && !video.paused && typeof video.requestVideoFrameCallback === "function") {
    scheduleVideoFrameDraw();
  } else if (state.mediaEl && !state.mediaEl.paused) {
    state.currentTime = state.mediaEl.currentTime;
    updateTransport();
    drawPreview();
  }
  requestAnimationFrame(animationLoop);
}
