(function (root) {
  'use strict';
  function createFlowTextCache(createCanvas, limit = 64) {
    const entries = new Map();
    return {
      draw(ctx, text, x, y, blur) {
        const roundedBlur = Math.round(Math.max(0, Math.min(5, blur)) * 2) / 2;
        const key = JSON.stringify([text, ctx.font, ctx.fillStyle, ctx.textBaseline || 'alphabetic', roundedBlur]);
        let layer = entries.get(key);
        if (layer) {
          entries.delete(key);
          entries.set(key, layer);
        } else {
          // Size the layer from the font so large text sizes are not cut off.
          const px = Number((/([\d.]+)px/.exec(ctx.font) || [])[1]) || 40;
          const pad = 24;
          const measured = typeof ctx.measureText === 'function' ? ctx.measureText(text).width : text.length * px;
          layer = createCanvas();
          layer.width = Math.ceil(Math.max(1300, measured + pad * 2));
          layer.height = Math.ceil(Math.max(110, px * 1.8 + pad));
          layer.baseline = Math.ceil(Math.max(68, px * 1.3 + pad / 2));
          const target = layer.getContext('2d');
          target.font = ctx.font;
          target.fillStyle = ctx.fillStyle;
          target.textBaseline = ctx.textBaseline || 'alphabetic';
          target.filter = roundedBlur ? `blur(${roundedBlur}px)` : 'none';
          target.fillText(text, pad, layer.baseline);
          entries.set(key, layer);
          while (entries.size > limit) entries.delete(entries.keys().next().value);
        }
        ctx.drawImage(layer, x - 24, y - layer.baseline);
      },
      size() { return entries.size; }
    };
  }
  const api = { createFlowTextCache };
  if (typeof module !== 'undefined' && module.exports) module.exports = api;
  if (root) root.SongcutFlowTextCache = api;
})(typeof window !== 'undefined' ? window : null);
