"""Time whole exports through songcut's HTTP API (the phase 2 speed baseline).

Run:  python tests/bench/export_bench.py [--duration 30] [--only name,...] [--exe path]
Prints seconds per export and the speed relative to real time.
"""
from __future__ import annotations

import argparse
import os
import subprocess
import sys
import tempfile
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "parity"))
from export_compare import EXE, RUST_ROOT, cases, export, free_port, make_background, make_media, wait_up  # noqa: E402


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--duration", type=float, default=30.0)
    parser.add_argument("--only")
    parser.add_argument("--exe", type=Path, default=EXE)
    args = parser.parse_args()
    port = free_port()
    env = {**os.environ, "SONGCUT_WEB": str(RUST_ROOT / "web")}
    server = subprocess.Popen([str(args.exe), "--port", str(port), "--no-browser"], env=env,
                              stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    base = f"http://127.0.0.1:{port}"
    try:
        wait_up(base, server)
        with tempfile.TemporaryDirectory() as temp:
            temp = Path(temp)
            media = {"audio": make_media(temp, "song.m4a", video=False, duration=args.duration),
                     "video": make_media(temp, "song.mp4", video=True, duration=args.duration, size="1280x720")}
            background = make_background(temp, args.duration)
            selected = cases(args.duration)
            if args.only:
                selected = [case for case in selected if case["name"] in args.only.split(",")]
            for case in selected:
                started = time.monotonic()
                export(base, case, media[case["media"]], background if case.get("background") else None)
                seconds = time.monotonic() - started
                print(f"{case['name']:18} {seconds:7.2f}s  {args.duration / seconds:5.2f}x real time", flush=True)
    finally:
        server.terminate()
        server.wait(timeout=10)
    return 0


if __name__ == "__main__":
    sys.exit(main())
