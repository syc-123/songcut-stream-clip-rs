"""Write the export folders (overlay PNGs + ASS files) of export_compare's cases, for
subtitles_compare.py, and show which font files libass and songcut pick for them.

Usage: python tests/parity/subtitle_jobs.py <folder> [names]
Needs: cargo build --release -p songcut-studio --example export_command
       cargo build --release -p songcut-render --example subtitles
"""
import json
import os
import subprocess
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from export_compare import RUST_ROOT, cases  # noqa: E402

suffix = ".exe" if os.name == "nt" else ""
EXPORT = RUST_ROOT / "target" / "release" / "examples" / f"export_command{suffix}"
SUBTITLES = RUST_ROOT / "target" / "release" / "examples" / f"subtitles{suffix}"

root = Path(sys.argv[1]).resolve()
names = sys.argv[2].split(",") if len(sys.argv) > 2 else None
root.mkdir(parents=True, exist_ok=True)
for case in cases(2.0):
    if names and case["name"] not in names:
        continue
    folder = root / case["name"]
    request = root / f"{case['name']}.json"
    request.write_text(json.dumps(case["request"], ensure_ascii=False), encoding="utf-8")
    subprocess.run([str(EXPORT), str(request), str(folder)], check=True, stdout=subprocess.DEVNULL)
    for ass in sorted(folder.glob("layout-*.ass")):
        if ass.stem.endswith("-alpha"):
            continue
        libass = subprocess.run(["ffmpeg", "-hide_banner", "-v", "verbose", "-f", "lavfi", "-i",
                                 "color=black:s=64x64:d=0.1", "-vf", f"ass={ass.name}", "-f", "null", "-"],
                                cwd=folder, capture_output=True, text=True, encoding="utf-8", errors="replace")
        picks = sorted({line.split("fontselect:")[1].strip() for line in libass.stderr.splitlines() if "fontselect" in line})
        ours = subprocess.run([str(SUBTITLES), str(ass), str(folder / "probe"), "100"], capture_output=True, text=True,
                              encoding="utf-8", errors="replace", env={**os.environ, "SONGCUT_DEBUG_FONTS": "1"})
        mine = sorted({line.split("songcut fonts:")[1].strip() for line in ours.stderr.splitlines() if "songcut fonts" in line})
        print(f"{case['name']} {ass.name}")
        for pick in picks:
            print(f"   libass  {pick}")
        for pick in mine:
            print(f"   songcut {pick}")
