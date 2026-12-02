// The 歌词时间线 panel: per-line editing, file / paste import, translations, offset.

import { el } from "./dom.js";
import { state } from "./state.js";
import { sortedLyrics, parseTime, formatTime } from "./project.js";
import { saveDraft } from "./draft.js";
import { drawPreview } from "./render.js";
import { status } from "./ui.js";
import { updateTransport, setCurrentTime } from "./transport.js";

const { parseLyricText, decodeLyricBytes, matchTranslations } = window.SongcutLyrics;

function changed() {
  saveDraft();
  renderLyricEditor();
  drawPreview();
}

function makeButton(text, title, handler) {
  const button = document.createElement("button");
  button.type = "button";
  button.textContent = text;
  button.title = title;
  button.setAttribute("aria-label", title);
  button.addEventListener("click", handler);
  return button;
}

function makeInput(className, value, placeholder, onChange, eventName = "input") {
  const input = document.createElement("input");
  input.className = className;
  input.value = value;
  input.placeholder = placeholder;
  input.addEventListener(eventName, () => onChange(input.value));
  return input;
}

export function renderLyricEditor() {
  const list = el["lyric-list"];
  list.replaceChildren();
  const lines = sortedLyrics(state.project);
  el["line-count"].textContent = lines.length + " 行";
  el["clear-lyrics"].disabled = lines.length === 0;
  el["apply-lyric-offset"].disabled = lines.length === 0;
  if (!lines.length) {
    const empty = document.createElement("div");
    empty.className = "lyric-empty";
    empty.textContent = "还没有歌词。添加第一句，或批量导入 LRC。";
    list.appendChild(empty);
    return;
  }
  lines.forEach((line, index) => {
    const row = document.createElement("article");
    row.className = "lyric-row";
    row.dataset.id = String(line.id);
    const top = document.createElement("div");
    top.className = "lyric-row-top";
    const number = document.createElement("span");
    number.className = "lyric-index";
    number.textContent = "第 " + String(index + 1).padStart(2, "0") + " 句";
    top.appendChild(number);
    top.appendChild(makeButton("取当前时间", "把当前播放时间填给这句", () => {
      line.time = formatTime(state.currentTime, true);
      changed();
    }));
    top.appendChild(makeButton("▶", "跳到这句", () => setCurrentTime(parseTime(line.time))));
    top.appendChild(makeButton("×", "删除这句", () => {
      state.project.lyrics = state.project.lyrics.filter(item => item.id !== line.id);
      changed();
    }));
    const fields = document.createElement("div");
    fields.className = "lyric-row-fields";
    const time = makeInput("time-input", line.time, "00:00", value => { line.time = value; changed(); }, "change");
    time.setAttribute("aria-label", "第 " + (index + 1) + " 句时间");
    const text = makeInput("", line.text, "歌词文字", value => { line.text = value; saveDraft(); drawPreview(); });
    text.setAttribute("aria-label", "第 " + (index + 1) + " 句歌词");
    const translation = makeInput("translation", line.translation, "翻译 / 副歌词（可选）", value => {
      line.translation = value; saveDraft(); drawPreview();
    });
    translation.setAttribute("aria-label", "第 " + (index + 1) + " 句翻译");
    fields.append(time, text, translation);
    row.append(top, fields);
    list.appendChild(row);
  });
  state.lastActiveId = null;
  updateTransport();
}

function addLine() {
  state.project.lyrics.push({
    id: Date.now() + Math.floor(Math.random() * 100000),
    time: formatTime(state.currentTime, true),
    text: "",
    translation: ""
  });
  changed();
  const inputs = [...el["lyric-list"].querySelectorAll(".lyric-row input")];
  const textInput = inputs[inputs.length - 2];
  if (textInput) textInput.focus();
}

function clearLyrics() {
  const count = state.project.lyrics.length;
  if (!count) return;
  state.project.lyrics = [];
  el["lyrics-file-name"].textContent = "支持 [00:12.50]（歌词）和普通 LRC；导入时追加到现有歌词。";
  changed();
  status(`已清空 ${count} 句歌词。`);
}

function applyLyricOffset() {
  const rawOffset = el["lyric-offset"].value.trim();
  const offset = Number(rawOffset);
  if (!rawOffset || !Number.isFinite(offset) || !el["lyric-offset"].checkValidity()) {
    return status("请输入 -3600 到 3600 秒之间的有效偏移量。", true);
  }
  if (offset === 0) return status("偏移量为 0 秒，歌词时间没有变化。", true);
  const count = state.project.lyrics.length;
  if (!count) return status("请先导入或添加歌词。", true);
  let clampedCount = 0;
  state.project.lyrics = state.project.lyrics.map(line => {
    const shiftedCentiseconds = Math.round((parseTime(line.time) + offset) * 100);
    if (shiftedCentiseconds < 0) clampedCount++;
    return { ...line, time: formatTime(Math.max(0, shiftedCentiseconds) / 100, true) };
  });
  changed();
  const action = offset > 0 ? "后移" : "前移";
  const note = clampedCount ? `，其中 ${clampedCount} 句已归到 00:00` : "";
  status(`已将 ${count} 句歌词整体${action} ${Math.abs(offset)} 秒${note}。`);
}

function appendLyrics(lines) {
  if (!lines.length) return false;
  const nextId = Math.max(Date.now(), ...state.project.lyrics.map(line => Number(line.id) || 0)) + 1;
  state.project.lyrics.push(...lines.map((line, index) => ({ ...line, id: nextId + index })));
  changed();
  return true;
}

function applyTranslations(text) {
  const resultEl = el["translation-result"];
  const lines = sortedLyrics(state.project);
  if (!lines.length) { resultEl.textContent = "请先导入或填写原文歌词。"; return; }
  if (!text.trim()) { resultEl.textContent = "请先粘贴翻译或选择翻译文件。"; return; }
  let result;
  try {
    result = matchTranslations(lines, text);
  } catch (error) {
    resultEl.textContent = "翻译导入失败，请刷新页面重试；已有歌词未修改。";
    console.error("Translation import failed:", error);
    return;
  }
  for (const update of result.updates) lines[update.index].translation = update.text;
  if (result.updates.length) changed();
  const mode = result.mode === "time" ? "按时间匹配" : "按行对应";
  resultEl.textContent = `${mode}：已填入 ${result.updates.length} 句，保留已有翻译 ${result.skipped} 句，未匹配 ${result.unmatched} 句。`;
}

async function importTranslationFile() {
  const input = el["translation-file"];
  const file = input.files?.[0];
  if (!file) return;
  try {
    if (!/\.(txt|lrc)$/i.test(file.name)) throw new Error("请选择 TXT 或 LRC 文件。");
    applyTranslations(decodeLyricBytes(await file.arrayBuffer()));
  } catch (error) {
    el["translation-result"].textContent = "翻译文件读取失败：" + (error?.message || String(error));
  } finally { input.value = ""; }
}

function importPasted() {
  const raw = el["lrc-text"].value.trim();
  if (!raw) return status("先粘贴歌词或逐行文本。", true);
  const imported = parseLyricText(raw, { startAt: state.currentTime, allowUntimed: true });
  if (!appendLyrics(imported)) return status("没有找到可导入的歌词。", true);
  el["lrc-text"].value = "";
  status("已导入 " + imported.length + " 句歌词。");
}

async function importLyricFile() {
  const input = el["lyrics-file-input"];
  const file = input.files?.[0];
  if (!file) return;
  try {
    if (!/\.(txt|lrc)$/i.test(file.name)) return status("请选择 .txt 或 .lrc 歌词文件。", true);
    const imported = parseLyricText(decodeLyricBytes(await file.arrayBuffer()), { allowUntimed: false });
    if (!appendLyrics(imported)) return status("文件中没有找到有效的 [时间]（歌词）行。", true);
    el["lyrics-file-name"].textContent = file.name + " · 已追加 " + imported.length + " 句";
    status("已从 " + file.name + " 导入 " + imported.length + " 句歌词。");
  } catch (error) {
    status("歌词文件读取失败：" + (error?.message || String(error)), true);
  } finally {
    input.value = "";
  }
}

export function bindLyricsEditor() {
  el["add-line"].addEventListener("click", addLine);
  el["clear-lyrics"].addEventListener("click", clearLyrics);
  el["apply-lyric-offset"].addEventListener("click", applyLyricOffset);
  el["lrc-import"].addEventListener("click", importPasted);
  el["lyrics-file-input"].addEventListener("change", importLyricFile);
  el["translation-import"].addEventListener("click", () => applyTranslations(el["translation-text"].value));
  el["translation-file"].addEventListener("change", importTranslationFile);
}
