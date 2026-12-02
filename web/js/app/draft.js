// Automatic local draft. Stored in IndexedDB (covers can be several MB, too big for
// localStorage). Earlier versions' drafts are read so nothing is lost on upgrade.

import { el } from "./dom.js";
import { state } from "./state.js";
import { blankProject, normalizeProject } from "./project.js";

const DB = "songcut-studio-drafts", STORE = "projects", KEY = "current";
const LEGACY_LOCAL_KEY = "songcut-studio-project-v1";
let readable = true;
let saveTimer = 0;
let writeQueue = Promise.resolve();

function openDb() {
  return new Promise((resolve, reject) => {
    const request = indexedDB.open(DB, 1);
    request.onupgradeneeded = () => request.result.createObjectStore(STORE);
    request.onerror = () => reject(request.error);
    request.onsuccess = () => resolve(request.result);
  });
}

async function withStore(mode, action) {
  const db = await openDb();
  try {
    return await new Promise((resolve, reject) => {
      const transaction = db.transaction(STORE, mode);
      const request = action(transaction.objectStore(STORE));
      if (mode === "readonly") {
        request.onsuccess = () => resolve(request.result ?? null);
        request.onerror = () => reject(request.error);
      } else {
        transaction.oncomplete = () => resolve(true);
        transaction.onerror = transaction.onabort = () => reject(transaction.error);
      }
    });
  } finally {
    db.close();
  }
}

/** Load the saved draft (or a blank project). Sets `readable=false` if storage fails,
 *  which pauses auto-save so a broken read can never overwrite the real draft. */
export async function loadDraft() {
  try {
    const stored = await withStore("readonly", store => store.get(KEY));
    if (stored && typeof stored === "object" && stored.project) return normalizeProject(stored.project);
    const legacy = localStorage.getItem(LEGACY_LOCAL_KEY);
    return legacy ? normalizeProject(JSON.parse(legacy)) : blankProject();
  } catch (_) {
    readable = false;
    try {
      const legacy = localStorage.getItem(LEGACY_LOCAL_KEY);
      return legacy ? normalizeProject(JSON.parse(legacy)) : blankProject();
    } catch (_) {
      return blankProject();
    }
  }
}

export function draftReadable() {
  return readable;
}

/** Debounced save; call after every edit. */
export function saveDraft() {
  el["save-state"].textContent = "保存中";
  clearTimeout(saveTimer);
  saveTimer = setTimeout(persistDraft, 250);
}

/** Save now. Resolves to false when the draft could not be written. */
export async function persistDraft() {
  clearTimeout(saveTimer);
  if (!readable) {
    el["save-state"].textContent = "草稿读取失败，请保存 JSON";
    return false;
  }
  try {
    const record = { format: "songcut-draft-v2", project: structuredClone(state.project) };
    const write = writeQueue.catch(() => {}).then(() => withStore("readwrite", store => store.put(record, KEY)));
    writeQueue = write;
    await write;
    el["save-state"].textContent = "已保存到本机";
    return true;
  } catch (_) {
    el["save-state"].textContent = "存储空间不足";
    return false;
  }
}
