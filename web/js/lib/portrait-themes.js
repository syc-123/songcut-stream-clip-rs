// Geometry and lyric motion of the portrait (1080x1920) themes 沉浸歌词 and 唱机.
// Pure functions shared by the preview; studio/portrait.py mirrors them for export.
//
// Every element lives in a free-layout area (web/layout-schema.json). The functions
// below turn an area {x, y, width, height} plus its text sizes / options into the
// positions the drawing code uses. With the default areas they give the original
// fixed layout.
(function (root) {
  "use strict";
  const SIZE = Object.freeze({ width: 1080, height: 1920 });
  const PORTRAIT_THEMES = ["immersive-lyrics", "turntable-player"];

  // Fixed artwork of 唱机 (the deck, record and arm move / scale as whole elements).
  const TURNTABLE = Object.freeze({
    deck: { x: 83, y: 130, width: 914, height: 880, radius: 46 },
    platter: { cx: 540, cy: 567, ring: 384, vinyl: 356, rim: 212 },
    label: { cx: 540, cy: 567, radius: 200, x: 340, y: 367, size: 400 },
    arm: { pivotX: 884, pivotY: 282, elbowY: 770, headX: 800, headY: 900 }
  });
  const COVER_RADIUS = 14;   // 沉浸歌词 cover corners
  const MAX_ROWS = 3;        // 沉浸歌词: a long line wraps into at most 3 rows

  const ease = value => 1 - Math.pow(1 - Math.max(0, Math.min(1, value)), 3);

  function isPortrait(theme) { return PORTRAIT_THEMES.includes(theme); }
  function canvasSize(theme) { return isPortrait(theme) ? SIZE : { width: 1920, height: 1080 }; }

  /** 歌曲信息: title and artist baselines. */
  function infoLayout(theme, box, sizes) {
    const gap = theme === "turntable-player" ? 41 : 20;
    const titleBaseline = box.y + 10 + sizes.title;
    return { x: box.x, width: box.width, titleBaseline, artistBaseline: titleBaseline + gap + sizes.artist,
      titleSize: sizes.title, artistSize: sizes.artist };
  }

  /** 歌词与翻译. 沉浸歌词: scrolling blocks; 唱机: one line and its translation. */
  function lyricFrame(theme, box, sizes, options = {}) {
    const main = sizes.main, translation = sizes.translation;
    if (theme === "turntable-player") {
      const baseline = box.y + 19 + main;
      return { x: box.x, width: box.width, baseline, size: main,
        translationBaseline: baseline + main * 29 / 46 + translation, translationSize: translation };
    }
    // The current line is enlarged by activeScale; every block keeps the enlarged row
    // pitch so the list does not jump when the current line changes.
    const zoom = (options.activeScale ?? 100) / 100, spacing = (options.lineSpacing ?? 100) / 100;
    const active = main * zoom;
    return { x: box.x + 20, width: Math.max(0, box.width - 40), clipTop: box.y, clipBottom: box.y + box.height,
      focus: box.y + box.height * 200 / 1080, size: main, activeSize: active,
      row: active * 96 / 76, ascent: active * 80 / 76, maxRows: MAX_ROWS,
      translationSize: translation, translationRow: translation * 54 / 38, translationOffset: translation * 44 / 38,
      gap: main * 64 / 76 * spacing, fade: Math.min(160, box.height / 4) };
  }

  /** 进度与时间: bar and time baselines. */
  function progressLayout(theme, box, sizes) {
    if (theme === "turntable-player") {
      const y = box.y + 30;
      return { x: box.x + 12, width: Math.max(0, box.width - 24), y, height: 4, knob: 12,
        timeBaseline: y + 4 + 32 + Math.max(sizes.current, sizes.total), currentSize: sizes.current, endSize: sizes.total };
    }
    const y = box.y + 40;
    return { x: box.x, width: box.width, y, height: 10, knob: 0,
      timeBaseline: y + 10 + 22 + Math.max(sizes.current, sizes.remaining), currentSize: sizes.current,
      endSize: sizes.remaining };
  }

  /** 播放按钮: spacing follows the width, icon size fits the area. */
  function controlsLayout(theme, box) {
    const turntable = theme === "turntable-player";
    const scale = Math.min(box.width / 640, box.height / (turntable ? 184 : 130));
    const play = box.x + box.width / 2, spread = (turntable ? 222 : 250) * box.width / 640;
    return { y: box.y + box.height / 2, prev: play - spread, play, next: play + spread, scale,
      playRadius: 92 * scale };
  }

  /** 页脚文字: right-aligned in its area. */
  function footerLayout(box, size) {
    return { right: box.x + box.width, baseline: box.y + 10 + size, size, width: box.width };
  }

  /** Fraction of a line already sung: linear from its start to the next line (or the song end). */
  function lineFill(times, index, seconds, duration) {
    if (index < 0 || index >= times.length) return 0;
    const start = times[index];
    const end = index + 1 < times.length ? times[index + 1] : duration;
    if (!(end > start)) return seconds >= start ? 1 : 0;
    return Math.max(0, Math.min(1, (seconds - start) / (end - start)));
  }

  /** Index of the line being sung (-1 before the first). */
  function activeLine(times, seconds) {
    let index = -1;
    for (let i = 0; i < times.length; i++) { if (times[i] <= seconds + 0.02) index = i; else break; }
    return index;
  }

  /** 沉浸歌词: wrap every line into rows (measured at the current-line size) and stack the blocks.
   *  measureMain / measureTranslation return text widths in px. */
  function immersiveBlocks(lines, parseTime, measureMain, measureTranslation, wrapText, frame) {
    let offset = 0;
    return lines.map((line, index) => {
      const rows = wrapText(line.text || "（空白歌词）", measureMain, frame.width, frame.maxRows);
      const translation = line.translation ? wrapText(line.translation, measureTranslation, frame.width, 1)[0] : "";
      const height = rows.length * frame.row + (translation ? frame.translationRow : 0);
      const block = { index, time: parseTime(line.time), rows, translation, height, offset };
      offset += height + frame.gap;
      return block;
    });
  }

  // How a line looks in the dim (non-current) layer, by its distance to the current line.
  const dimAlpha = distance => distance < 0 ? 0.3 : Math.max(0.28, 0.5 - 0.06 * (distance - 1));
  const dimBlur = distance => distance < 0 ? 5 : Math.min(10, 2 + 2.5 * (distance - 1));
  /** Seconds the brightness / blur of lines take to change after a new line starts. */
  const CROSSFADE = 0.3;

  /** One block's look for a given current line: active = 1 for the current line. */
  function lineState(index, selected) {
    if (index === selected) return { active: 1, alpha: dimAlpha(1), blur: 0 };
    const distance = selected < 0 ? index + 1 : index - selected;
    return { active: 0, alpha: dimAlpha(distance), blur: dimBlur(distance) };
  }

  /**
   * Where each block is at `seconds` and how it looks.
   * The list scrolls with a 0.3 s ease; at the same time each line cross-fades from its
   * previous look to its new one (active: 0..1 share drawn as the current line, the rest
   * goes to the dim layer with dimAlpha / blur). edge fades the current line near the
   * area's top / bottom; the dim layer is feathered per pixel by lyricsMask instead.
   */
  function immersiveLayout(blocks, seconds, duration, frame) {
    let selected = -1, previous = -1, start = 0, origin = 0, target = 0;
    for (const block of blocks) {
      if (block.time > seconds + 0.02) break;
      origin += (target - origin) * ease((block.time - start) / 0.3);
      target = block.offset; start = block.time; previous = selected; selected = block.index;
    }
    const anchor = origin + (target - origin) * ease((seconds - start) / 0.3);
    const mixing = selected < 0 ? 1 : ease((seconds - start) / CROSSFADE);
    const times = blocks.map(block => block.time);
    const visible = [];
    for (const block of blocks) {
      const top = frame.focus + block.offset - anchor;
      if (top + block.height <= frame.clipTop || top >= frame.clipBottom) continue;
      const center = top + block.height / 2;
      const edge = Math.max(0, Math.min(1, (center - frame.clipTop) / frame.fade, (frame.clipBottom - center) / frame.fade));
      const from = lineState(block.index, previous), to = lineState(block.index, selected);
      const lerp = key => from[key] + (to[key] - from[key]) * mixing;
      const active = lerp("active");
      visible.push({ ...block, top, edge, active, dimAlpha: lerp("alpha"), blur: lerp("blur"),
        current: block.index === selected,
        fill: block.index <= selected ? (block.index === selected ? lineFill(times, block.index, seconds, duration) : 1) : 0 });
    }
    return { selected, anchor, blocks: visible };
  }

  /** Opacity (0..1) of the dim layer at canvas row y: feathered at the lyric area's edges. */
  function lyricsMask(frame, y) {
    if (y < frame.clipTop || y >= frame.clipBottom) return 0;
    return Math.max(0, Math.min(1, (y - frame.clipTop) / frame.fade, (frame.clipBottom - y) / frame.fade));
  }

  // ---- 沉浸歌词 background: slowly flowing colour field from the cover / video colours ----
  // x(t) = cx + ax·sin(fx·t + px), y(t) = cy + ay·cos(fy·t + py) in canvas width / height
  // units; weight = k·exp(-d²/r²) with d measured in canvas heights.
  const FLUID_BLOBS = [
    { color: 0, cx: 0.2, ax: 0.18, fx: 0.21, px: 0, cy: 0.15, ay: 0.1, fy: 0.17, py: 0, r: 0.38, k: 2.2 },
    { color: 1, cx: 0.8, ax: 0.16, fx: 0.13, px: 1, cy: 0.5, ay: 0.14, fy: 0.11, py: 0.5, r: 0.42, k: 2 },
    { color: 2, cx: 0.3, ax: 0.2, fx: 0.09, px: 2, cy: 0.88, ay: 0.08, fy: 0.19, py: 1, r: 0.4, k: 2.2 },
    { color: 1, cx: 0.25, ax: 0.12, fx: 0.16, px: 3, cy: 0.55, ay: 0.16, fy: 0.07, py: 2, r: 0.3, k: 1.2 }
  ];
  /** The whole background is darkened like the old 18 % black veil. */
  const FLUID_SHADE = 0.82;
  /** The field is computed at 1/24 size and scaled up (it has no fine detail). */
  const FLUID_SIZE = Object.freeze({ width: 45, height: 80 });

  /** Background colour (0-255 floats) at u, v (0..1 across the canvas) and time t (s). */
  function fluidColor(colors, u, v, t) {
    const base = colors[0].map((value, i) => (value + colors[2][i]) / 2 * 0.7);
    const sum = [...base];
    let weights = 1;
    for (const blob of FLUID_BLOBS) {
      const x = blob.cx + blob.ax * Math.sin(blob.fx * t + blob.px), y = blob.cy + blob.ay * Math.cos(blob.fy * t + blob.py);
      const dx = (u - x) * SIZE.width / SIZE.height, dy = v - y;
      const weight = blob.k * Math.exp(-(dx * dx + dy * dy) / (blob.r * blob.r));
      weights += weight;
      for (let i = 0; i < 3; i++) sum[i] += weight * colors[blob.color][i];
    }
    return sum.map(value => value / weights * FLUID_SHADE);
  }

  /** 沉浸歌词 background blur in px at full size (0-200, default 80). */
  function backdropBlur(project) {
    const value = Number(project?.immersiveBackdropBlur);
    return Number.isFinite(value) ? Math.max(0, Math.min(200, Math.round(value))) : 80;
  }

  /** Colour of non-current lyrics: the background's middle colour, lifted towards white. */
  function dimTint(colors) { return colors[1].map(value => Math.round(value + (255 - value) * 0.62)); }

  /** Split a fill fraction over wrapped rows: px filled in each row. */
  function rowFills(widths, fill) {
    const total = widths.reduce((sum, width) => sum + width, 0);
    let remaining = total * fill;
    return widths.map(width => { const filled = Math.max(0, Math.min(width, remaining)); remaining -= width; return filled; });
  }

  const api = { SIZE, PORTRAIT_THEMES, TURNTABLE, COVER_RADIUS, isPortrait, canvasSize, infoLayout, lyricFrame,
    progressLayout, controlsLayout, footerLayout, lineFill, activeLine, immersiveBlocks, immersiveLayout, rowFills, ease,
    CROSSFADE, lyricsMask, FLUID_BLOBS, FLUID_SHADE, FLUID_SIZE, fluidColor, dimTint, backdropBlur };
  root.SongcutPortrait = api;
  if (typeof module !== "undefined" && module.exports) module.exports = api;
})(typeof window !== "undefined" ? window : globalThis);
