// The editor's mutable state, shared by all modules. Modules read and write
// `state.xxx` directly; the project itself is `state.project` (saved as JSON).

export const state = {
  /** The project being edited (see project.js). Replaced on JSON import. */
  project: null,
  /** Song media: the <audio> or <video> element in use, its kind, File and object URL. */
  mediaEl: null,
  mediaKind: "",
  mediaFile: null,
  mediaURL: "",
  /** Decoded images for the custom cover and the vinyl background picture. */
  coverImage: null,
  vinylBackgroundImage: null,
  vinylPaletteStatus: "未导入视频时使用内置深蓝渐变。",
  vinylSampleToken: 0,
  /** Playback position shown in the preview (seconds). */
  currentTime: 0,
  /** Non-null while an export is running: {cancelled, jobId, controller, unlockControls}. */
  exportState: null,
  lastActiveId: null,
  videoDrag: null,
  videoFrameRequest: 0,
  /** True while the 视频封面 editor is shown instead of the lyric video. */
  coverMode: false,
  /** Free-layout editor handle (layout-editor.js). */
  layoutUi: null,
  /** Draw controls in their "playing" state without media (used by tests/parity). */
  forcePlaying: false
};

/** Duration of the loaded media, or the project's typed duration before media is loaded. */
export function mediaDuration() {
  const media = state.mediaEl;
  return media && Number.isFinite(media.duration) ? media.duration : state.project.duration;
}

export function isPlaying() {
  return state.forcePlaying || (!!state.mediaEl && !state.mediaEl.paused);
}

/** True when the cover area shows the imported video (not the custom cover image). */
export function videoIsSelected() {
  return state.mediaKind === "video" && state.project.visualSource === "video";
}
