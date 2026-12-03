// Entry point: load the draft, wire every panel, draw, and start the playback loop.

import { canvas, el } from "./dom.js";
import { state } from "./state.js";
import { loadDraft, draftReadable, saveDraft } from "./draft.js";
import { drawPreview } from "./render.js";
import { loadRenderer, fontsSettled } from "./wasm-preview.js";
import { status, refreshAll } from "./ui.js";
import { normalizeProject } from "./project.js";
import { animationLoop } from "./transport.js";
import { renderLyricEditor, bindLyricsEditor } from "./lyrics-editor.js";
import { bindExport } from "./export.js";
import { bindPanels } from "./bindings.js";
import { flowBackground, vinylBackground } from "./backgrounds.js";
import { bindCover, coverView, setInstalledFonts } from "./cover.js";
import { updateThemeControls } from "./ui.js";

const layout = window.SongcutLayout;
layout.setSchema(await (await fetch("layout-schema.json", { cache: "no-cache" })).json());

state.project = await loadDraft();
// The preview renderer (WebAssembly); fonts arrive on demand and trigger a redraw.
await loadRenderer(() => drawPreview());
state.layoutUi = layout.attach({
  canvas,
  getProject: () => state.coverMode ? coverView() : state.project,
  onChange: () => { drawPreview(); saveDraft(); },
  isLocked: () => !!state.exportState
});

// Installed fonts for the 字体 option (scanned by the local service; may take a moment).
fetch("/api/fonts", { cache: "no-store" }).then(response => response.json())
  .then(value => setInstalledFonts(value.fonts)).catch(() => {});

flowBackground.bind();
vinylBackground.bind();
bindPanels();
bindLyricsEditor();
bindExport();
bindCover({ drawPreview, restoreTheme: updateThemeControls });

refreshAll();
renderLyricEditor();
drawPreview();
if (!draftReadable()) {
  el["save-state"].textContent = "草稿读取失败，请保存 JSON";
  status("本机草稿读取失败，已暂停自动保存以保护原有数据。请保存当前 JSON，并检查浏览器存储权限后重新打开。", true);
}
requestAnimationFrame(animationLoop);

// Small automation hook used by tests/parity: render a project at a given time and
// return the canvas as a PNG data URL once its images have loaded.
window.SongcutStudio = {
  async render(project, seconds, playing = true) {
    state.project = normalizeProject(project);
    state.currentTime = seconds;
    state.forcePlaying = playing;
    state.coverImage = null;
    state.vinylBackgroundImage = null;
    refreshAll();
    renderLyricEditor();
    const loaded = () => (!state.project.coverData || state.coverImage) &&
      (!state.project.vinylBackgroundData || state.vinylBackgroundImage);
    for (let tries = 0; !loaded() && tries < 100; tries++) await new Promise(resolve => setTimeout(resolve, 20));
    await new Promise(resolve => setTimeout(resolve, 50));  // let cover colour sampling finish
    drawPreview();
    await fontsSettled();   // the fonts the renderer asked for are in and redrawn
    drawPreview();
    return canvas.toDataURL("image/png");
  },
  project: () => structuredClone(state.project)
};
