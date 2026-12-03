// Drive the WebAssembly preview from Node (no browser): build a preview for a project, load the
// fonts it asks for from disk, render a few moments and write them as raw RGBA files
// (<prefix>-<seconds>.rgba, plus <prefix>.json with the size and timings).
//
// Usage: node tests/wasm/preview_node.mjs <songcut_wasm.wasm> <registry.json> <project.json> <options.json> <out-prefix> <seconds...>
import fs from "node:fs";

const [wasmPath, registryPath, projectPath, optionsPath, prefix, ...moments] = process.argv.slice(2);
const { instance } = await WebAssembly.instantiate(fs.readFileSync(wasmPath), {});
const api = instance.exports;
const encoder = new TextEncoder();

function put(bytes) {
  const ptr = api.alloc(bytes.length);
  new Uint8Array(api.memory.buffer, ptr, bytes.length).set(bytes);
  return [ptr, bytes.length];
}
const out = len => new TextDecoder().decode(new Uint8Array(api.memory.buffer, api.out_ptr(), len).slice());

api.fonts_init(...put(encoder.encode(fs.readFileSync(registryPath, "utf8"))));
const project = encoder.encode(fs.readFileSync(projectPath, "utf8"));
const options = encoder.encode(fs.readFileSync(optionsPath, "utf8"));

const report = { builds: [], renders: [] };
let info;
for (let round = 0; round < 8; round++) {
  let started = performance.now();
  info = JSON.parse(out(api.preview_build(...put(project), ...put(options))));
  report.builds.push(performance.now() - started);
  api.preview_render(0);
  const missing = JSON.parse(out(api.fonts_missing()));
  if (!missing.length) break;
  for (const path of missing) {
    const data = fs.readFileSync(path);
    const [dataPtr, dataLen] = put(data);
    api.fonts_provide(...put(encoder.encode(path)), dataPtr, dataLen);
  }
}
report.width = info.width;
report.height = info.height;
report.needs = info.needs;
for (const moment of moments) {
  const started = performance.now();
  const ptr = api.preview_render(Number(moment));
  report.renders.push(performance.now() - started);
  fs.writeFileSync(`${prefix}-${moment}.rgba`, new Uint8Array(api.memory.buffer, ptr, info.width * info.height * 4));
}
fs.writeFileSync(`${prefix}.json`, JSON.stringify(report));
console.log(JSON.stringify(report));
