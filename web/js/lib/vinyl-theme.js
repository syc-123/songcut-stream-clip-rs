// 黑胶 (vinyl) theme settings for the editor: turn speed, the record's angle (for dragging
// the picture on the turning label) and the background gradient sampled from the video.
// The picture itself is drawn by the renderer (crates/render).
(function (root) {
  "use strict";

  const DEFAULT_GRADIENT = ["#102553", "#183d79", "#5b71bd"];

  /** Seconds per turn, 5-80; 0 means the record does not turn (不旋转). */
  function normalizeSecondsPerTurn(value) {
    if (value === 0 || value === "0") return 0;
    const seconds = Number(value);
    return Number.isFinite(seconds) && seconds > 0 ? Math.min(80, Math.max(5, seconds)) : 40;
  }

  function rotationAngle(seconds, secondsPerTurn) {
    const period = normalizeSecondsPerTurn(secondsPerTurn);
    if (!period) return 0;
    return ((Math.max(0, Number(seconds) || 0) % period) / period) * Math.PI * 2;
  }

  function rgbHex(channels) {
    return "#" + channels.map(value => Math.max(0, Math.min(255, Math.round(value))).toString(16).padStart(2, "0")).join("");
  }

  function normalizeGradientColors(value) {
    return Array.isArray(value) && value.length === 3 && value.every(color => /^#[0-9a-f]{6}$/i.test(color))
      ? value.map(color => color.toLowerCase())
      : [...DEFAULT_GRADIENT];
  }

  function gradientColorsFromPixels(pixels) {
    const sum = [0, 0, 0];
    let count = 0;
    for (let index = 0; index + 3 < pixels.length; index += 4) {
      const red = pixels[index], green = pixels[index + 1], blue = pixels[index + 2];
      const light = (red + green + blue) / 3;
      if (pixels[index + 3] < 180 || light < 12 || light > 244) continue;
      sum[0] += red; sum[1] += green; sum[2] += blue;
      count++;
    }
    if (!count) return [...DEFAULT_GRADIENT];
    const average = sum.map(value => value / count);
    const mix = (base, amount) => rgbHex(average.map((value, index) =>
      Math.min(175, value * (1 - amount) + base[index] * amount)));
    return [mix([6, 13, 32], .72), mix([15, 32, 66], .42), mix([47, 66, 111], .22)];
  }

  function waitFor(element, eventName, timeout = 10000) {
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => { cleanup(); reject(new Error("视频取色超时")); }, timeout);
      const success = () => { cleanup(); resolve(); };
      const failure = () => { cleanup(); reject(new Error("视频画面无法读取")); };
      const cleanup = () => {
        clearTimeout(timer);
        element.removeEventListener(eventName, success);
        element.removeEventListener("error", failure);
      };
      element.addEventListener(eventName, success, { once: true });
      element.addEventListener("error", failure, { once: true });
    });
  }

  async function sampleGradientFromVideo(sourceURL) {
    const probe = document.createElement("video");
    probe.muted = true;
    probe.preload = "auto";
    probe.playsInline = true;
    try {
      const metadata = waitFor(probe, "loadedmetadata");
      probe.src = sourceURL;
      await metadata;
      const duration = probe.duration;
      const target = Number.isFinite(duration) && duration > .2 ? Math.min(duration - .05, duration * .5) : 0;
      if (target > 0) {
        const seeked = waitFor(probe, "seeked");
        probe.currentTime = target;
        await seeked;
      } else if (probe.readyState < 2) {
        await waitFor(probe, "loadeddata");
      }
      const sample = document.createElement("canvas");
      sample.width = 32;
      sample.height = 18;
      const sampleContext = sample.getContext("2d", { willReadFrequently: true });
      sampleContext.drawImage(probe, 0, 0, 32, 18);
      return gradientColorsFromPixels(sampleContext.getImageData(0, 0, 32, 18).data);
    } finally {
      probe.removeAttribute("src");
      probe.load();
    }
  }

  const api = { DEFAULT_GRADIENT, normalizeGradientColors, gradientColorsFromPixels,
    normalizeSecondsPerTurn, rotationAngle, sampleGradientFromVideo };
  root.SongcutVinylTheme = api;
  if (typeof module !== "undefined" && module.exports) module.exports = api;
})(typeof window !== "undefined" ? window : globalThis);
