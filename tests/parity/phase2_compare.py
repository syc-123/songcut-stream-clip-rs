"""Phase 2 vs phase 1: the same projects exported by songcut drawing the frames itself and by
songcut's phase 1 FFmpeg filter graph (SONGCUT_RENDERER=ffmpeg), compared frame by frame.

Frames are compared like the preview/export parity test (mean colour difference of each
120x68 tile at 480x270) and must stay under --tolerance (default 6; the preview/export parity test allows 10).

Run:  python tests/parity/phase2_compare.py [--duration 2] [--only names] [--keep DIR]
"""
from __future__ import annotations

import argparse
import os
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path

from PIL import Image, ImageChops, ImageStat

sys.path.insert(0, str(Path(__file__).resolve().parent))
from export_compare import EXE, RUST_ROOT, cases, export, frames, free_port, make_background, make_media, wait_up  # noqa: E402


def tile_score(a: Image.Image, b: Image.Image) -> tuple[float, tuple[int, int, int, int]]:
    small = (a.width // 4, a.height // 4)
    diff = ImageChops.difference(a.resize(small, Image.BOX), b.resize(small, Image.BOX))
    worst, where = 0.0, (0, 0, 480, 272)
    for top in range(0, small[1], 68):
        for left in range(0, small[0], 120):
            tile = diff.crop((left, top, min(left + 120, small[0]), min(top + 68, small[1])))
            value = sum(ImageStat.Stat(tile).mean) / 3
            if value > worst:
                worst, where = value, (left * 4, top * 4, left * 4 + 480, top * 4 + 272)
    return worst, where


def frame_by_index(video: Path, n: int) -> Image.Image:
    import io
    out = subprocess.run(["ffmpeg", "-v", "error", "-i", str(video), "-vf", f"select=eq(n\\,{n})", "-frames:v", "1",
                          "-f", "image2pipe", "-vcodec", "png", "pipe:1"], capture_output=True, check=True).stdout
    return Image.open(io.BytesIO(out)).convert("RGB")


def dump(tag: str, a: Image.Image, b: Image.Image, where) -> None:
    """The worst tile, phase 1 | phase 2, as base64 PNG in the log (CI artifacts may be out of reach)."""
    import base64
    import io
    pair = Image.new("RGB", (960, 272))
    pair.paste(a.crop(where), (0, 0))
    pair.paste(b.crop(where), (480, 0))
    stream = io.BytesIO()
    pair.save(stream, "PNG", optimize=True)
    print(f"DUMP {tag} {where} {base64.b64encode(stream.getvalue()).decode()}")


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--duration", type=float, default=2.0)
    parser.add_argument("--only")
    parser.add_argument("--keep", type=Path)
    parser.add_argument("--tolerance", type=float, default=6.0)
    parser.add_argument("--dump", type=float, help="print tiles worse than this as base64 PNG")
    args = parser.parse_args()
    ports = {"phase1": free_port(), "phase2": free_port()}
    servers = {}
    for name, port in ports.items():
        env = {**os.environ, "SONGCUT_WEB": str(RUST_ROOT / "web")}
        if name == "phase1":
            env["SONGCUT_RENDERER"] = "ffmpeg"
            # Newer FFmpeg draws ASS colours in TV range (white = 235) unless told otherwise;
            # songcut's own renderer draws full range like the preview.
            env["SONGCUT_ASS_YCBCR_NONE"] = "1"
        servers[name] = subprocess.Popen([str(EXE), "--port", str(port), "--no-browser"], env=env,
                                         stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    bases = {name: f"http://127.0.0.1:{port}" for name, port in ports.items()}
    failures = 0
    try:
        for name, process in servers.items():
            wait_up(bases[name], process)
        with tempfile.TemporaryDirectory() as temp:
            temp = Path(temp)
            media = {"audio": make_media(temp, "song.m4a", video=False, duration=args.duration),
                     "video": make_media(temp, "song.mp4", video=True, duration=args.duration)}
            background = make_background(temp, args.duration)
            moments = [0.1, 0.72, 1.23, args.duration - 0.3]
            selected = cases(args.duration)
            if args.only:
                selected = [case for case in selected if case["name"] in args.only.split(",")]
            for case in selected:
                outputs, seconds = {}, {}
                for name, base in bases.items():
                    started = time.monotonic()
                    data, _ = export(base, case, media[case["media"]], background if case.get("background") else None)
                    seconds[name] = time.monotonic() - started
                    outputs[name] = temp / f"{case['name']}-{name}.mp4"
                    outputs[name].write_bytes(data)
                worst, peak = 0.0, 0
                for index, (a, b) in enumerate(zip(frames(outputs["phase1"], moments), frames(outputs["phase2"], moments))):
                    score, where = tile_score(a, b)
                    if args.dump is not None and score > args.dump:
                        dump(f"{case['name']}-{index}", a, b, where)
                    worst = max(worst, score)
                    peak = max(peak, max(high for _, high in ImageChops.difference(a, b).getextrema()))
                    if args.keep and score > 0:
                        args.keep.mkdir(parents=True, exist_ok=True)
                        a.save(args.keep / f"{case['name']}-{index}-phase1.png")
                        b.save(args.keep / f"{case['name']}-{index}-phase2.png")
                if worst > args.tolerance / 2:
                    # Diagnose a time offset: phase 2's frame n against phase 1's frames n-2..n+2.
                    n = 3
                    ours = frame_by_index(outputs["phase2"], n)
                    offsets = []
                    for shift in range(-2, 3):
                        offsets.append(f"{shift:+d}:{tile_score(frame_by_index(outputs['phase1'], n + shift), ours)[0]:.2f}")
                    print(f"    frame {n} of phase 2 vs phase 1 frames n-2..n+2: {' '.join(offsets)}", flush=True)
                identical = outputs["phase1"].read_bytes() == outputs["phase2"].read_bytes()
                ok = worst <= args.tolerance
                failures += not ok
                print(f"{'OK ' if ok else 'BAD'} {case['name']:18} worst tile {worst:5.2f}  max pixel diff {peak:3}  "
                      f"identical {identical}  phase1 {seconds['phase1']:.2f}s phase2 {seconds['phase2']:.2f}s", flush=True)
                if args.keep:
                    for path in outputs.values():
                        shutil.copy(path, args.keep / path.name)
    finally:
        for process in servers.values():
            process.terminate()
            process.wait(timeout=10)
    print("phase 2 within tolerance" if not failures else f"{failures} case(s) over the tolerance")
    return 1 if failures else 0


if __name__ == "__main__":
    sys.exit(main())
