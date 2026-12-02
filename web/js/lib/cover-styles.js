// 视频封面: sizes, settings, text styles / presets and the drawing of styled text.
// The preview and the exported PNG / JPG are drawn by the same functions, so the
// export is exactly what the editor shows.
(function (root) {
  "use strict";

  const ASPECTS = Object.freeze({
    "16x9": { width: 1920, height: 1080, label: "16:9 横屏" },
    "4x3": { width: 1440, height: 1080, label: "4:3 横屏" },
    "3x4": { width: 1080, height: 1440, label: "3:4 竖屏" },
    "9x16": { width: 1080, height: 1920, label: "9:16 竖屏" }
  });
  const TEXT_IDS = ["title", "artist", "extra"];
  const TEXT_LABELS = { title: "歌名", artist: "歌手（covered by）", extra: "附加文字" };
  /** Layout pseudo-theme of a cover size (web/layout-schema.json). */
  const layoutTheme = aspect => "cover-" + (ASPECTS[aspect] ? aspect : "16x9");

  const clamp = (value, min, max, fallback) => {
    const number = Number(value);
    return Number.isFinite(number) ? Math.min(max, Math.max(min, number)) : fallback;
  };
  const color = (value, fallback) => typeof value === "string" && /^#[0-9a-f]{6}$/i.test(value) ? value.toLowerCase() : fallback;
  const pick = (value, options, fallback) => options.includes(value) ? value : fallback;

  // ---------------------------------------------------------------- styles ----
  // Every adjustable text-style parameter; the panel is generated from this list.
  const STYLE_FIELDS = [
    { key: "weight", label: "粗细", type: "select", options: [[100, "极细"], [300, "细"], [400, "常规"], [500, "中等"], [700, "粗"], [900, "特粗"]], default: 700 },
    { key: "align", label: "对齐", type: "select", options: [["left", "左对齐"], ["center", "居中"], ["right", "右对齐"]], default: "center" },
    { key: "fill", label: "文字颜色", type: "color", default: "#ffffff", group: "填充" },
    { key: "gradient", label: "渐变", type: "select", options: [["none", "无"], ["vertical", "上下渐变"], ["horizontal", "左右渐变"]], default: "none", group: "填充" },
    { key: "fill2", label: "渐变第二色", type: "color", default: "#ffb3d1", group: "填充" },
    { key: "fillOpacity", label: "填充不透明度", type: "range", min: 0, max: 100, step: 1, unit: "%", default: 100, group: "填充", hint: "调到 0 就是空心字" },
    { key: "strokeWidth", label: "描边粗细", type: "range", min: 0, max: 40, step: 1, unit: "px", default: 0, group: "描边" },
    { key: "strokeColor", label: "描边颜色", type: "color", default: "#1f1d24", group: "描边" },
    { key: "outerWidth", label: "外描边粗细", type: "range", min: 0, max: 40, step: 1, unit: "px", default: 0, group: "描边" },
    { key: "outerColor", label: "外描边颜色", type: "color", default: "#ffffff", group: "描边" },
    { key: "glowSize", label: "发光范围", type: "range", min: 0, max: 80, step: 1, unit: "px", default: 0, group: "发光" },
    { key: "glowColor", label: "发光颜色", type: "color", default: "#ff4f8b", group: "发光" },
    { key: "glowStrength", label: "发光强度", type: "range", min: 1, max: 5, step: 1, unit: "", default: 1, group: "发光" },
    { key: "shadowOpacity", label: "投影浓度", type: "range", min: 0, max: 100, step: 1, unit: "%", default: 0, group: "投影" },
    { key: "shadowColor", label: "投影颜色", type: "color", default: "#000000", group: "投影" },
    { key: "shadowX", label: "投影横向", type: "range", min: -60, max: 60, step: 1, unit: "px", default: 0, group: "投影" },
    { key: "shadowY", label: "投影纵向", type: "range", min: -60, max: 60, step: 1, unit: "px", default: 8, group: "投影" },
    { key: "shadowBlur", label: "投影模糊", type: "range", min: 0, max: 80, step: 1, unit: "px", default: 16, group: "投影" },
    { key: "longShadow", label: "长投影长度", type: "range", min: 0, max: 80, step: 1, unit: "px", default: 0, group: "长投影" },
    { key: "longShadowColor", label: "长投影颜色", type: "color", default: "#c2410c", group: "长投影" },
    { key: "letterSpacing", label: "字距", type: "range", min: -10, max: 100, step: 1, unit: "%", default: 0, group: "排列" },
    { key: "lineHeight", label: "行距", type: "range", min: 60, max: 250, step: 5, unit: "%", default: 110, group: "排列" },
    { key: "rotate", label: "倾斜角度", type: "range", min: -45, max: 45, step: 1, unit: "°", default: 0, group: "排列" },
    { key: "opacity", label: "整体不透明度", type: "range", min: 0, max: 100, step: 1, unit: "%", default: 100, group: "排列" }
  ];
  const FIELD = Object.fromEntries(STYLE_FIELDS.map(field => [field.key, field]));

  function defaultStyle() { return Object.fromEntries(STYLE_FIELDS.map(field => [field.key, field.default])); }

  function normalizeStyle(value) {
    const input = value && typeof value === "object" ? value : {};
    const style = defaultStyle();
    for (const field of STYLE_FIELDS) {
      const raw = input[field.key];
      if (raw == null) continue;
      if (field.type === "color") style[field.key] = color(raw, field.default);
      else if (field.type === "range") style[field.key] = clamp(raw, field.min, field.max, field.default);
      else {
        const values = field.options.map(option => option[0]);
        const match = values.find(option => String(option) === String(raw));
        if (match !== undefined) style[field.key] = match;
      }
    }
    return style;
  }

  const FRAME_FIELDS = [
    { key: "kind", label: "样式", type: "select", options: [["rect", "整框"], ["corners", "四角"], ["double", "双线框"]], default: "rect" },
    { key: "color", label: "颜色", type: "color", default: "#ffffff" },
    { key: "width", label: "线宽", type: "range", min: 1, max: 30, step: 1, unit: "px", default: 4 },
    { key: "radius", label: "圆角", type: "range", min: 0, max: 120, step: 1, unit: "px", default: 0 },
    { key: "opacity", label: "不透明度", type: "range", min: 0, max: 100, step: 1, unit: "%", default: 85 }
  ];
  function normalizeFrame(value) {
    const input = value && typeof value === "object" ? value : {};
    const frame = Object.fromEntries(FRAME_FIELDS.map(field => [field.key, field.default]));
    for (const field of FRAME_FIELDS) {
      const raw = input[field.key];
      if (raw == null) continue;
      if (field.type === "color") frame[field.key] = color(raw, field.default);
      else if (field.type === "range") frame[field.key] = clamp(raw, field.min, field.max, field.default);
      else frame[field.key] = pick(raw, field.options.map(option => option[0]), field.default);
    }
    return frame;
  }

  // --------------------------------------------------------------- presets ----
  // One-click looks (all adjustable afterwards). Fonts are chosen by the script of the
  // text: Japanese kana → ja, Chinese characters → zh, otherwise latin.
  const PRESETS = {
    neon: { label: "霓虹线条", hint: "空心细线字 + 彩色光晕",
      title: { fonts: { latin: "Poiret One", ja: "Noto Sans SC", zh: "Noto Sans SC" },
        style: { weight: 100, fillOpacity: 0, strokeWidth: 3, strokeColor: "#fff4f8", glowSize: 26, glowColor: "#ff3d7f", glowStrength: 3, letterSpacing: 12, lineHeight: 105 } },
      artist: { fonts: { latin: "Great Vibes", ja: "Noto Sans SC", zh: "Noto Sans SC" },
        style: { weight: 400, fill: "#ffe6ef", glowSize: 12, glowColor: "#ff3d7f", glowStrength: 2 } } },
    sticker: { label: "粗描边贴纸", hint: "粗白字 + 深色粗描边 + 投影",
      title: { fonts: { latin: "Mochiy Pop One", ja: "Mochiy Pop One", zh: "ZCOOL KuaiLe" },
        style: { weight: 900, fill: "#ffffff", strokeWidth: 12, strokeColor: "#26232e", shadowOpacity: 55, shadowY: 10, shadowBlur: 18 } },
      artist: { fonts: { latin: "Mochiy Pop One", ja: "Mochiy Pop One", zh: "ZCOOL KuaiLe" },
        style: { weight: 700, fill: "#ffffff", strokeWidth: 6, strokeColor: "#26232e" } } },
    softglow: { label: "柔光发光", hint: "细字白字 + 柔和外发光",
      title: { fonts: { latin: "Noto Sans SC", ja: "Noto Sans SC", zh: "Noto Sans SC" },
        style: { weight: 300, fill: "#ffffff", glowSize: 30, glowColor: "#8cc8ff", glowStrength: 2, letterSpacing: 2 } },
      artist: { fonts: { latin: "Noto Sans SC", ja: "Noto Sans SC", zh: "Noto Sans SC" },
        style: { weight: 300, fill: "#eef6ff", glowSize: 10, glowColor: "#8cc8ff" } } },
    bigtype: { label: "大字铺排", hint: "超大白字 + 淡描边，适合分放人物两侧",
      title: { fonts: { latin: "Noto Sans SC", ja: "Noto Sans SC", zh: "Noto Sans SC" },
        style: { weight: 900, fill: "#ffffff", fillOpacity: 92, strokeWidth: 5, strokeColor: "#b9b3c4", shadowOpacity: 25, shadowY: 6, shadowBlur: 24, lineHeight: 100 } },
      artist: { fonts: { latin: "Noto Sans SC", ja: "Noto Sans SC", zh: "Noto Sans SC" },
        style: { weight: 700, fill: "#ffffff", shadowOpacity: 55, shadowY: 2, shadowBlur: 8 } } },
    brush: { label: "手写倾斜", hint: "毛笔 / 手写字 + 白色外描边，整体倾斜",
      title: { fonts: { latin: "Pacifico", ja: "Yuji Syuku", zh: "Zhi Mang Xing" },
        style: { weight: 400, fill: "#1c1b22", strokeWidth: 12, strokeColor: "#ffffff", shadowOpacity: 35, shadowY: 4, shadowBlur: 10, rotate: -6 } },
      artist: { fonts: { latin: "Dancing Script", ja: "Hachi Maru Pop", zh: "Zhi Mang Xing" },
        style: { weight: 700, fill: "#1c1b22", strokeWidth: 6, strokeColor: "#ffffff", rotate: -6 } } },
    gradient: { label: "渐变填充", hint: "上下双色渐变 + 细描边",
      title: { fonts: { latin: "Righteous", ja: "Dela Gothic One", zh: "ZCOOL QingKe HuangYou" },
        style: { weight: 400, fill: "#ffffff", gradient: "vertical", fill2: "#ffa8cf", strokeWidth: 4, strokeColor: "#5b2448", shadowOpacity: 40, shadowY: 6, shadowBlur: 12 } },
      artist: { fonts: { latin: "Righteous", ja: "Zen Maru Gothic", zh: "ZCOOL XiaoWei" },
        style: { weight: 400, fill: "#ffe3f0", strokeWidth: 3, strokeColor: "#5b2448" } } },
    retro: { label: "复古长投影", hint: "实心斜向长投影，海报感",
      title: { fonts: { latin: "Bebas Neue", ja: "Dela Gothic One", zh: "ZCOOL QingKe HuangYou" },
        style: { weight: 400, fill: "#fff4dc", longShadow: 18, longShadowColor: "#d9480f", letterSpacing: 4 } },
      artist: { fonts: { latin: "Bebas Neue", ja: "Dela Gothic One", zh: "ZCOOL QingKe HuangYou" },
        style: { weight: 400, fill: "#fff4dc", longShadow: 5, longShadowColor: "#d9480f", letterSpacing: 8 } } },
    tube: { label: "霓虹灯管", hint: "多线条霓虹字 + 暖色光",
      title: { fonts: { latin: "Monoton", ja: "Rampart One", zh: "ZCOOL KuaiLe" },
        style: { weight: 400, fill: "#ffeeb0", glowSize: 22, glowColor: "#ff9f1c", glowStrength: 2, letterSpacing: 6 } },
      artist: { fonts: { latin: "Tilt Neon", ja: "Zen Maru Gothic", zh: "ZCOOL KuaiLe" },
        style: { weight: 400, fill: "#fff3cf", glowSize: 10, glowColor: "#ff9f1c" } } },
    elegant: { label: "典雅衬线", hint: "宋体 / 明朝 + 柔和阴影 + 宽字距",
      title: { fonts: { latin: "Noto Serif SC", ja: "Kaisei Decol", zh: "Noto Serif SC" },
        style: { weight: 700, fill: "#fdf8f0", shadowOpacity: 45, shadowY: 4, shadowBlur: 14, letterSpacing: 8 } },
      artist: { fonts: { latin: "Great Vibes", ja: "Kaisei Decol", zh: "Noto Serif SC" },
        style: { weight: 400, fill: "#f6eee2", shadowOpacity: 40, shadowY: 2, shadowBlur: 8 } } },
    cute: { label: "可爱双描边", hint: "圆润手写 + 粉色描边 + 白色外描边",
      title: { fonts: { latin: "Pacifico", ja: "Hachi Maru Pop", zh: "ZCOOL KuaiLe" },
        style: { weight: 400, fill: "#ffffff", strokeWidth: 9, strokeColor: "#ff6fae", outerWidth: 7, outerColor: "#ffffff", shadowOpacity: 30, shadowY: 6, shadowBlur: 10 } },
      artist: { fonts: { latin: "Pacifico", ja: "Hachi Maru Pop", zh: "ZCOOL KuaiLe" },
        style: { weight: 400, fill: "#ffffff", strokeWidth: 5, strokeColor: "#ff6fae" } } }
  };

  /** "ja" for text with kana, "zh" for other CJK, "latin" otherwise. */
  function scriptOf(text) {
    const value = String(text || "");
    if (/[぀-ヿ]/.test(value)) return "ja";
    if (/[㐀-鿿豈-﫿]/.test(value)) return "zh";
    return "latin";
  }

  /** {style, font} a preset gives an element ("extra" looks like the artist line). */
  function presetFor(presetId, id, text) {
    const preset = PRESETS[presetId];
    if (!preset) return null;
    const part = preset[id === "title" ? "title" : "artist"];
    return { style: normalizeStyle({ ...part.style }), font: part.fonts[scriptOf(text)] };
  }

  // ---------------------------------------------------------------- cover ----
  function normalizeCover(value) {
    const input = value && typeof value === "object" ? value : {};
    const styles = {};
    for (const id of TEXT_IDS) {
      styles[id] = input.styles?.[id] ? normalizeStyle(input.styles[id])
        : id === "title" ? normalizeStyle(PRESETS.sticker.title.style) : normalizeStyle(PRESETS.sticker.artist.style);
    }
    const image = value => typeof value === "string" && /^data:image\/(?:png|jpeg|webp);base64,/.test(value) ? value : "";
    return {
      aspect: ASPECTS[input.aspect] ? input.aspect : "16x9",
      source: input.source === "video" ? "video" : "image",
      imageData: image(input.imageData),
      frameData: image(input.frameData),
      frameTime: clamp(input.frameTime, 0, 360000, 0),
      background: {
        x: clamp(input.background?.x, -1, 1, 0),
        y: clamp(input.background?.y, -1, 1, 0),
        zoom: clamp(input.background?.zoom, 1, 4, 1)
      },
      dim: clamp(input.dim, 0, 90, 0),
      shade: clamp(input.shade, 0, 100, 0),
      title: typeof input.title === "string" ? input.title.slice(0, 200) : "",
      showArtist: input.showArtist !== false,
      artistPrefix: typeof input.artistPrefix === "string" ? input.artistPrefix.slice(0, 40) : "covered by",
      artist: typeof input.artist === "string" ? input.artist.slice(0, 100) : "",
      extra: typeof input.extra === "string" ? input.extra.slice(0, 200) : "",
      frame: input.frame === true,
      frameStyle: normalizeFrame(input.frameStyle),
      styles,
      preset: PRESETS[input.preset] ? input.preset : "sticker",
      format: input.format === "jpeg" ? "jpeg" : "png",
      embed: input.embed === true
    };
  }

  /** The text each element shows (empty = not drawn). */
  function coverTexts(cover, project) {
    const name = cover.artist.trim() || String(project.artist || "").trim();
    return {
      title: cover.title.trim() ? cover.title : String(project.title || "").trim() || "歌曲名",
      artist: cover.showArtist && name ? (cover.artistPrefix.trim() ? cover.artistPrefix.trim() + " " : "") + name : "",
      extra: cover.extra
    };
  }

  /** Background picture filling the canvas: cover-fit, zoomed, panned (offsets clamped so no edge shows). */
  function backgroundPlacement(imageWidth, imageHeight, width, height, background) {
    const scale = Math.max(width / imageWidth, height / imageHeight) * background.zoom;
    const w = imageWidth * scale, h = imageHeight * scale;
    const maxX = (w - width) / 2, maxY = (h - height) / 2;
    const dx = Math.max(-maxX, Math.min(maxX, background.x * width));
    const dy = Math.max(-maxY, Math.min(maxY, background.y * height));
    return { x: (width - w) / 2 + dx, y: (height - h) / 2 + dy, width: w, height: h };
  }

  // -------------------------------------------------------------- drawing ----
  const rgba = (hex, alpha) => {
    const n = parseInt(hex.slice(1), 16);
    return `rgba(${n >> 16},${(n >> 8) & 255},${n & 255},${alpha})`;
  };

  /** Where each element's text block sits in its area: the title grows upward from the
   *  bottom (extra lines never run into "covered by" below it), the others hang from the top. */
  const ANCHORS = { title: "bottom", artist: "top", extra: "top" };

  /** First baseline of a block of `count` lines in `box` (anchor: "top" | "middle" | "bottom"). */
  function firstBaseline(box, count, size, lineHeight, anchor) {
    const blockHeight = (count - 1) * size * lineHeight / 100 + size;
    const top = anchor === "top" ? box.y : anchor === "bottom" ? box.y + box.height - blockHeight
      : box.y + (box.height - blockHeight) / 2;
    return top + size * 0.86;
  }

  /**
   * Draw multi-line styled text in `box`.
   * font = CSS font string (family + weight + px); size = px of the text.
   */
  function drawStyledText(ctx, text, box, style, font, size, anchor = "middle") {
    const lines = String(text || "").split("\n");
    if (!lines.some(line => line.trim())) return;
    ctx.save();
    ctx.font = font;
    ctx.letterSpacing = `${(style.letterSpacing / 100) * size}px`;
    ctx.textBaseline = "alphabetic";
    ctx.textAlign = style.align;
    ctx.lineJoin = "round";
    ctx.miterLimit = 2;
    const gap = size * style.lineHeight / 100;
    const blockHeight = (lines.length - 1) * gap + size;
    const cx = box.x + box.width / 2, cy = box.y + box.height / 2;
    const x = style.align === "left" ? box.x : style.align === "right" ? box.x + box.width : cx;
    const first = firstBaseline(box, lines.length, size, style.lineHeight, anchor);
    const baselines = lines.map((_, index) => first + index * gap);
    ctx.translate(cx, cy);
    ctx.rotate(style.rotate * Math.PI / 180);
    ctx.translate(-cx, -cy);
    ctx.globalAlpha = style.opacity / 100;

    const hollow = style.fillOpacity <= 0;
    const inner = style.strokeWidth, outer = style.outerWidth;
    // The whole letter shape in one colour (for long shadow, drop shadow and glow).
    const silhouette = (paint, dx = 0, dy = 0) => {
      ctx.strokeStyle = paint; ctx.fillStyle = paint;
      lines.forEach((line, index) => {
        const y = baselines[index] + dy;
        if (outer || inner) {
          ctx.lineWidth = outer ? 2 * (inner + outer) : hollow ? inner : 2 * inner;
          ctx.strokeText(line, x + dx, y);
        }
        if (!hollow) ctx.fillText(line, x + dx, y);
      });
    };
    const resetShadow = () => { ctx.shadowColor = "transparent"; ctx.shadowBlur = 0; ctx.shadowOffsetX = 0; ctx.shadowOffsetY = 0; };

    for (let step = Math.round(style.longShadow); step >= 1; step--) silhouette(style.longShadowColor, step, step);
    if (style.shadowOpacity > 0) {
      ctx.shadowColor = rgba(style.shadowColor, style.shadowOpacity / 100);
      ctx.shadowBlur = style.shadowBlur; ctx.shadowOffsetX = style.shadowX; ctx.shadowOffsetY = style.shadowY;
      silhouette(outer ? style.outerColor : inner ? style.strokeColor : style.fill);
      resetShadow();
    }
    if (style.glowSize > 0) {
      ctx.shadowColor = style.glowColor; ctx.shadowBlur = style.glowSize;
      for (let pass = 0; pass < style.glowStrength; pass++) silhouette(style.glowColor);
      resetShadow();
    }
    lines.forEach((line, index) => {
      if (outer) {
        ctx.strokeStyle = style.outerColor; ctx.lineWidth = 2 * (inner + outer);
        ctx.strokeText(line, x, baselines[index]);
      }
      if (inner) {
        ctx.strokeStyle = style.strokeColor; ctx.lineWidth = hollow ? inner : 2 * inner;
        ctx.strokeText(line, x, baselines[index]);
      }
    });
    if (!hollow) {
      let paint = style.fill;
      if (style.gradient !== "none") {
        const widest = Math.max(...lines.map(line => ctx.measureText(line).width));
        const left = style.align === "left" ? x : style.align === "right" ? x - widest : x - widest / 2;
        const top = baselines[0] - size * 0.86;
        paint = style.gradient === "vertical"
          ? ctx.createLinearGradient(0, top, 0, top + blockHeight)
          : ctx.createLinearGradient(left, 0, left + widest, 0);
        paint.addColorStop(0, style.fill);
        paint.addColorStop(1, style.fill2);
      }
      ctx.fillStyle = paint;
      ctx.globalAlpha = (style.opacity / 100) * (style.fillOpacity / 100);
      lines.forEach((line, index) => ctx.fillText(line, x, baselines[index]));
    }
    ctx.restore();
  }

  /** Decorative frame in `box`. */
  function drawFrame(ctx, box, frame) {
    ctx.save();
    ctx.globalAlpha = frame.opacity / 100;
    ctx.strokeStyle = frame.color;
    ctx.lineWidth = frame.width;
    ctx.lineCap = "round";
    const inset = frame.width / 2;
    const x = box.x + inset, y = box.y + inset, w = Math.max(0, box.width - frame.width), h = Math.max(0, box.height - frame.width);
    const radius = Math.min(frame.radius, w / 2, h / 2);
    if (frame.kind === "corners") {
      const arm = Math.min(w, h) * 0.14;
      ctx.beginPath();
      for (const [px, py, sx, sy] of [[x, y, 1, 1], [x + w, y, -1, 1], [x, y + h, 1, -1], [x + w, y + h, -1, -1]]) {
        ctx.moveTo(px + sx * arm, py); ctx.lineTo(px, py); ctx.lineTo(px, py + sy * arm);
      }
      ctx.stroke();
    } else {
      ctx.beginPath(); ctx.roundRect(x, y, w, h, radius); ctx.stroke();
      if (frame.kind === "double") {
        const step = frame.width * 3;
        ctx.beginPath(); ctx.roundRect(x + step, y + step, Math.max(0, w - 2 * step), Math.max(0, h - 2 * step), Math.max(0, radius - step)); ctx.stroke();
      }
    }
    ctx.restore();
  }

  const api = { ANCHORS, firstBaseline, ASPECTS, TEXT_IDS, TEXT_LABELS, STYLE_FIELDS, FIELD, FRAME_FIELDS, PRESETS, layoutTheme, defaultStyle,
    normalizeStyle, normalizeFrame, normalizeCover, scriptOf, presetFor, coverTexts, backgroundPlacement,
    drawStyledText, drawFrame };
  root.SongcutCover = api;
  if (typeof module !== "undefined" && module.exports) module.exports = api;
})(typeof window !== "undefined" ? window : globalThis);
