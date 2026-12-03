"""Compare songcut's subtitle renderer with libass (FFmpeg's ass filter, as phase 1 used it).

For every ASS file of the given export folders (made by `export_command`), both renderers
draw the overlay at a few moments; the libass layer is rebuilt the phase 1 way (colours on
black + all-white copy as alpha). Both are composited over a mid-grey background and
compared like the preview/export parity test: mean colour difference per 4x4-downscaled
region, plus the full-resolution mean.

Usage: python tests/parity/subtitles_compare.py <job-folder>... [--times 0,700,1500] [--keep DIR]
"""
from __future__ import annotations

import argparse
import io
import subprocess
import sys
import tempfile
from pathlib import Path

import numpy as np
from PIL import Image, ImageChops, ImageStat

ROOT = Path(__file__).resolve().parents[2]
EXE = ROOT / "target" / "release" / "examples" / "subtitles"


def libass_layer(ass: Path, alpha_ass: Path, size, ms: int) -> Image.Image:
    width, height = size
    frames = []
    fontsdir = ":fontsdir=fonts" if (ass.parent / "fonts").is_dir() else ""
    for name in (ass.name, alpha_ass.name):
        # Same graph as the export: a black canvas at 1000 fps so frame n is at n ms.
        graph = (f"color=c=black:s={width}x{height}:r=1000:d={ms / 1000 + 0.002:.3f},format=rgb24,"
                 f"ass={name}{fontsdir},trim=start_frame={ms}:end_frame={ms + 1}")
        out = subprocess.run(["ffmpeg", "-v", "error", "-filter_complex", graph, "-frames:v", "1",
                              "-f", "image2pipe", "-vcodec", "png", "pipe:1"],
                             cwd=ass.parent, capture_output=True, check=True).stdout
        frames.append(Image.open(io.BytesIO(out)).convert("RGB"))
    color, white = frames
    c = np.asarray(color, dtype=np.uint32)
    a = np.asarray(white.convert("L"), dtype=np.uint32)
    safe = np.maximum(a, 1)[..., None]
    rgb = np.minimum(255, (c * 255 + safe // 2) // safe)
    rgb[a == 0] = 0
    return Image.fromarray(np.dstack([rgb, a]).astype(np.uint8), "RGBA")


def over_grey(layer: Image.Image) -> Image.Image:
    base = Image.new("RGBA", layer.size, (96, 96, 96, 255))
    return Image.alpha_composite(base, layer).convert("RGB")


def score(a: Image.Image, b: Image.Image) -> tuple[float, float, tuple[int, int, int, int]]:
    full = sum(ImageStat.Stat(ImageChops.difference(a, b)).mean) / 3
    small = (a.width // 4, a.height // 4)
    diff = ImageChops.difference(a.resize(small, Image.BOX), b.resize(small, Image.BOX))
    # worst 120x68 (canvas 480x270) tile, like a layout region
    worst, where = 0.0, (0, 0, 480, 272)
    for top in range(0, small[1], 68):
        for left in range(0, small[0], 120):
            tile = diff.crop((left, top, min(left + 120, small[0]), min(top + 68, small[1])))
            value = sum(ImageStat.Stat(tile).mean) / 3
            if value > worst:
                worst, where = value, (left * 4, top * 4, left * 4 + 480, top * 4 + 272)
    return full, worst, where


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("folders", nargs="+", type=Path)
    parser.add_argument("--times", default="0,700,1500")
    parser.add_argument("--keep", type=Path)
    parser.add_argument("--max", type=float, help="fail when a region differs more than this")
    parser.add_argument("--dump", type=float, help="print the worst tile (libass | ours) as base64 PNG above this score")
    args = parser.parse_args()
    times = [int(t) for t in args.times.split(",")]
    worst_all = 0.0
    for folder in args.folders:
        for ass in sorted(folder.glob("layout-*.ass")):
            if ass.stem.endswith("-alpha"):
                continue
            alpha_ass = ass.with_name(ass.stem + "-alpha.ass")
            header = ass.read_text(encoding="utf-8")
            width = int(header.split("PlayResX:")[1].split()[0])
            height = int(header.split("PlayResY:")[1].split()[0])
            with tempfile.TemporaryDirectory() as temp:
                prefix = Path(temp) / "rust"
                subprocess.run([str(EXE), str(ass), str(prefix), *map(str, times)], check=True,
                               stderr=subprocess.DEVNULL)
                for ms in times:
                    ours = Image.open(f"{prefix}-{ms}.png").convert("RGBA")
                    theirs = libass_layer(ass, alpha_ass, (width, height), ms)
                    a, b = over_grey(theirs), over_grey(ours)
                    full, worst, where = score(a, b)
                    # Where the ink is: centroid shift and ink ratio (ours / libass).
                    ta = np.asarray(theirs, dtype=np.float64)[..., 3]
                    oa = np.asarray(ours, dtype=np.float64)[..., 3]
                    ys, xs = np.mgrid[0:height, 0:width]
                    shift = ""
                    if ta.sum() > 0 and oa.sum() > 0:
                        cx = (xs * oa).sum() / oa.sum() - (xs * ta).sum() / ta.sum()
                        cy = (ys * oa).sum() / oa.sum() - (ys * ta).sum() / ta.sum()
                        shift = f"  ink shift ({cx:+.2f}, {cy:+.2f}) px  ink ratio {oa.sum() / ta.sum():.3f}"
                    worst_all = max(worst_all, worst)
                    print(f"{folder.name:24} {ass.stem:22} {ms:6} ms  mean {full:5.2f}  worst region {worst:5.2f}{shift}")
                    if args.dump is not None and worst > args.dump:
                        pair = Image.new("RGB", (960, 272))
                        pair.paste(a.crop(where), (0, 0))
                        pair.paste(b.crop(where), (480, 0))
                        stream = io.BytesIO()
                        pair.save(stream, "PNG", optimize=True)
                        import base64
                        print(f"DUMP {folder.name}-{ass.stem}-{ms} {where} {base64.b64encode(stream.getvalue()).decode()}")
                    if args.keep:
                        args.keep.mkdir(parents=True, exist_ok=True)
                        tag = f"{folder.name}-{ass.stem}-{ms}"
                        a.save(args.keep / f"{tag}-libass.png")
                        b.save(args.keep / f"{tag}-rust.png")
    print(f"worst region overall: {worst_all:.2f}")
    return 1 if args.max is not None and worst_all > args.max else 0


if __name__ == "__main__":
    sys.exit(main())
