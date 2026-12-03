// 氢 (hydrogen) theme settings for the editor: normalising them and sampling the background
// gradient from the cover / video. The picture itself is drawn by the renderer (crates/render).
(function (root) {
  "use strict";
  const DEFAULT_GRADIENT = Object.freeze(["#14283b", "#293d4c", "#594636"]);
  const clamp = (value, low, high, fallback) => {
    const number = Number(value);
    return Number.isFinite(number) ? Math.min(high, Math.max(low, number)) : fallback;
  };
  const hex = values => "#" + values.map(v => Math.max(0, Math.min(255, Math.round(v))).toString(16).padStart(2, "0")).join("");
  const mix = (left, right, fraction) => left.map((v, i) => v + (right[i] - v) * fraction);

  function normalizeSettings(project = {}) {
    const colors = project.hydrogenBackgroundColors;
    return {
      hydrogenAppearance: project.hydrogenAppearance === "light" ? "light" : "dark",
      hydrogenBackgroundColors: Array.isArray(colors) && colors.length === 3 && colors.every(c => /^#[0-9a-f]{6}$/i.test(c))
        ? colors.map(c => c.toLowerCase()) : [...DEFAULT_GRADIENT],
      hydrogenBrightness: clamp(project.hydrogenBrightness, .6, 1.4, 1),
      hydrogenGradientStrength: clamp(project.hydrogenGradientStrength, 0, 1, 1)
    };
  }

  function gradientColorsFromPixels(pixels) {
    const all = [], cool = [], warm = [];
    for (let i = 0; i + 3 < pixels.length; i += 4) {
      const color = Array.from(pixels.slice(i, i + 3));
      const light = color.reduce((a, b) => a + b, 0) / 3;
      if (pixels[i + 3] < 180 || light < 12 || light > 244) continue;
      all.push(color);
      if (color[2] > color[0] * 1.1 || color[1] > color[0] * 1.1) cool.push(color);
      if (color[0] > color[2] * 1.1 && color[0] > color[1] * .9) warm.push(color);
    }
    if (!all.length) return [...DEFAULT_GRADIENT];
    const average = list => [0, 1, 2].map(i => list.reduce((sum, c) => sum + c[i], 0) / list.length);
    const groups = [cool.length ? cool : all, all, warm.length ? warm : all];
    const bases = [[8, 20, 35], [31, 43, 53], [45, 35, 29]];
    return groups.map((group, i) => hex(mix(bases[i], average(group), [.40, .30, .40][i])));
  }

  function sampleSource(source) {
    const sample = document.createElement("canvas");
    sample.width = sample.height = 32;
    const context = sample.getContext("2d", { willReadFrequently: true });
    context.drawImage(source, 0, 0, 32, 32);
    return gradientColorsFromPixels(context.getImageData(0, 0, 32, 32).data);
  }

  const api = { DEFAULT_GRADIENT, normalizeSettings, gradientColorsFromPixels, sampleSource };
  root.SongcutHydrogenTheme = api;
  if (typeof module !== "undefined" && module.exports) module.exports = api;
})(typeof window !== "undefined" ? window : globalThis);
