// Saving and exporting: project JSON, PNG of the current frame, and the MP4 export
// (sent to the local service, see studio/server.py).

import { el, canvas, video, coverFrame } from "./dom.js";
import { state, videoIsSelected } from "./state.js";
import { normalizeProject, formatTime, fileStem } from "./project.js";
import { saveDraft, persistDraft } from "./draft.js";
import { drawPreview } from "./render.js";
import { status, refreshAll } from "./ui.js";
import { updateTransport } from "./transport.js";
import { renderLyricEditor } from "./lyrics-editor.js";
import { flowBackground, vinylBackground, backgroundFor } from "./backgrounds.js";
import { coverJpegDataUrl } from "./cover.js";

const { getVideoPlacement } = window.SongcutVideoFrame;

function downloadBlob(blob, filename) {
  const url = URL.createObjectURL(blob);
  const link = document.createElement("a");
  link.href = url;
  link.download = filename;
  document.body.appendChild(link);
  link.click();
  link.remove();
  setTimeout(() => URL.revokeObjectURL(url), 30000);
}

function saveJson() {
  const json = JSON.stringify(state.project, null, 2);
  downloadBlob(new Blob([json], { type: "application/json" }), fileStem(state.project) + "-项目.json");
  status("项目 JSON 已保存。歌曲文件需要下次重新导入。");
}

function importProject() {
  const file = el["project-import"].files?.[0];
  if (!file) return;
  const reader = new FileReader();
  reader.onload = () => {
    try {
      const imported = normalizeProject(JSON.parse(String(reader.result)));
      flowBackground.clear();
      vinylBackground.clear();
      state.project = imported;
      refreshAll();
      renderLyricEditor();
      drawPreview();
      saveDraft();
      status("项目已导入。请重新选择歌曲文件。");
    } catch (_) {
      status("JSON 文件格式不正确。", true);
    }
  };
  reader.readAsText(file);
  el["project-import"].value = "";
}

function exportPng() {
  drawPreview();
  canvas.toBlob(blob => {
    if (!blob) return status("当前画面导出失败。", true);
    downloadBlob(blob, fileStem(state.project) + "-" + formatTime(state.currentTime).replace(/:/g, "-") + ".png");
    status("已导出当前画面 PNG。");
  }, "image/png");
}

async function api(path, options = {}) {
  const response = await fetch(path, { cache: "no-store", ...options });
  const value = await response.json().catch(() => ({}));
  if (!response.ok) throw new Error(value.error || "本机合成服务没有响应");
  return value;
}

/** Disable every control except cancel / shutdown; returns a function that restores them. */
function lockControls() {
  if (state.videoDrag) {
    state.videoDrag = null;
    canvas.classList.remove("is-panning");
  }
  const keep = new Set([el["cancel-export"], el["shutdown-studio"]]);
  const previous = [...document.querySelectorAll("input,textarea,select,button")]
    .filter(control => !keep.has(control))
    .map(control => [control, control.disabled]);
  previous.forEach(([control]) => { control.disabled = true; });
  return () => previous.forEach(([control, disabled]) => { control.disabled = disabled; });
}

/** Why the export cannot start right now, or "" when it can. */
function exportBlocker() {
  const project = state.project;
  const bg = backgroundFor(project.theme);
  if (bg?.loading) return "背景素材正在载入，请稍后再导出。";
  if (bg && project[bg.nameKey] && !bg.file) return "请先重新导入动态背景，或移除动态背景。";
  if (!state.mediaEl || !state.mediaFile) return "请先导入音频或视频素材，再导出歌词视频。";
  const duration = state.mediaEl.duration;
  if (!Number.isFinite(duration) || duration <= 0) return "素材时长还未读取完成，请稍后再试。";
  if (duration > 3600) return "单次导出目前支持最长 60 分钟的素材。";
  if (videoIsSelected() && (!video.videoWidth || !video.videoHeight)) return "视频画面尚未读取完成，请稍后再试。";
  if (project.visualSource === "cover" && project.coverData && !state.coverImage) return "封面还在载入，请稍后再试。";
  return "";
}

async function exportVideo() {
  if (state.exportState) return;
  const blocker = exportBlocker();
  if (blocker) return status(blocker, true);
  const project = state.project;
  const duration = state.mediaEl.duration;
  const job = { cancelled: false, jobId: "", controller: new AbortController() };
  state.exportState = job;
  job.unlockControls = lockControls();
  el["cancel-export"].classList.remove("hidden");
  state.mediaEl.pause();
  const prefix = "/api/exports/";
  const send = (action, body) => api(prefix + job.jobId + "/" + action, {
    method: "POST", signal: job.controller.signal,
    ...(body ? { headers: { "Content-Type": "application/octet-stream" }, body } : {})
  });
  try {
    const service = await api("/api/status", { signal: job.controller.signal });
    if (!service.available) throw new Error("本机找不到 FFmpeg，无法合成 MP4。请安装 FFmpeg 后从启动脚本打开制作台。");
    if (!service.ass) throw new Error("当前 FFmpeg 缺少 ASS 字幕（libass）功能，请换用完整版 FFmpeg。");
    const useVideo = videoIsSelected();
    // 视频封面 → MP4 thumbnail (optional, off by default).
    let embedCover = "";
    if (project.cover.embed) {
      status("正在生成要嵌入的视频封面……");
      embedCover = await coverJpegDataUrl();
    }
    const placement = useVideo ? getVideoPlacement(video.videoWidth, video.videoHeight, coverFrame.size, project.videoTransform) : null;
    const created = await api("/api/exports", {
      method: "POST", headers: { "Content-Type": "application/json" }, signal: job.controller.signal,
      body: JSON.stringify({
        duration, useVideo, placement, filename: fileStem(project), embedCover,
        // The cover editor's pictures are not needed for the video itself.
        project: { ...project, coverData: useVideo ? "" : project.coverData, cover: undefined }
      })
    });
    job.jobId = created.id;
    const bg = backgroundFor(project.theme);
    if (bg?.file) {
      status("正在送入背景素材……");
      await send("background", bg.file);
    }
    status("正在送入原始素材……");
    await send("media", state.mediaFile);
    await send("finish");
    while (!job.cancelled) {
      const result = await api(prefix + job.jobId + "/status", { signal: job.controller.signal });
      if (result.state === "done") break;
      if (result.state === "error") throw new Error(result.error || "FFmpeg 合成失败");
      if (result.state === "cancelled") throw new Error("合成已停止");
      status(result.state === "rendering"
        ? "正在合成 MP4 " + Math.round(Math.max(0, Math.min(1, result.progress || 0)) * 100) + "%……"
        : "正在准备主题画面与歌词……");
      await new Promise(resolve => setTimeout(resolve, 1000));
    }
    if (job.cancelled) throw new Error("合成已停止");
    const link = document.createElement("a");
    link.href = prefix + job.jobId + "/download";
    link.download = fileStem(project) + "-歌词视频.mp4";
    document.body.appendChild(link);
    link.click();
    link.remove();
    status("MP4 已合成，正在下载。");
  } catch (error) {
    if (job.jobId && !job.cancelled) api(prefix + job.jobId + "/cancel", { method: "POST" }).catch(() => {});
    status(job.cancelled ? "合成已停止。" : "视频合成失败：" + (error?.message || String(error)), !job.cancelled);
  } finally {
    state.exportState = null;
    job.unlockControls();
    el["cancel-export"].classList.add("hidden");
    updateTransport();
    drawPreview();
  }
}

function cancelExport() {
  const job = state.exportState;
  if (!job) return;
  job.cancelled = true;
  job.controller.abort();
  if (job.jobId) api("/api/exports/" + job.jobId + "/cancel", { method: "POST" }).catch(() => {});
  if (state.mediaEl) state.mediaEl.pause();
  status("正在停止合成……");
}

async function closeStudio() {
  if (!window.confirm("关闭制作台会停止本机服务和正在进行的合成。下次使用需要重新双击“启动制作台.bat”。确定关闭吗？")) return;
  if (!(await persistDraft()) && !window.confirm("草稿无法自动保存。建议先保存 JSON。仍要关闭制作台吗？")) {
    status("已取消关闭。请先保存 JSON。", true);
    return;
  }
  if (state.exportState) cancelExport();
  el["shutdown-studio"].disabled = true;
  status("正在关闭制作台……");
  try {
    await api("/api/shutdown", { method: "POST" });
    if (state.mediaEl) state.mediaEl.pause();
    el["shutdown-screen"].classList.remove("hidden");
  } catch (error) {
    el["shutdown-studio"].disabled = false;
    status("关闭失败：" + (error?.message || String(error)), true);
  }
}

export function bindExport() {
  el["project-save"].addEventListener("click", saveJson);
  el["project-import"].addEventListener("change", importProject);
  el["export-png"].addEventListener("click", exportPng);
  el["export-video"].addEventListener("click", exportVideo);
  el["cancel-export"].addEventListener("click", cancelExport);
  el["shutdown-studio"].addEventListener("click", closeStudio);
}
