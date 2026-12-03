"""Synthetic ASS cases for songcut's subtitle renderer vs this machine's libass: text in
several fonts and weights, and blurred drawings. Prints the ink ratio (ours / libass) per
case and, for the blurred rectangles, the alpha profile across the left edge.

Usage: python tests/parity/subtitle_synthetic.py <work-folder>
"""
import os
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

import numpy as np
from PIL import Image

sys.path.insert(0, str(Path(__file__).resolve().parent))
from subtitles_compare import EXE, libass_layer  # noqa: E402

ROOT = Path(__file__).resolve().parents[2]
HEAD = """[Script Info]
ScriptType: v4.00+
PlayResX: 960
PlayResY: 240
WrapStyle: 2
ScaledBorderAndShadow: yes

[V4+ Styles]
Format: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding
Style: Default,Microsoft YaHei,30,&H00FFFFFF,&H00FFFFFF,&H00000000,&H00000000,0,0,0,0,100,100,0,0,1,0,0,7,0,0,0,1

[Events]
Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text
"""
CASES = {}
for family, bold in [("Microsoft YaHei", 0), ("Microsoft YaHei", 1), ("Consolas", 1), ("Arial", 0),
                     ("Noto Sans CJK SC", 0), ("DejaVu Sans", 0), ("LXGW WenKai TC", 0), ("Bebas Neue", 0),
                     ("Pacifico", 0), ("Delagothic One", 0)]:
    key = f"text-{family.replace(' ', '')}-b{bold}"
    CASES[key] = f"{{\\an7\\pos(20,40)\\fn{family}\\fs56\\b{bold}\\c&HFFFFFF&\\alpha&H00&}}第二句歌词 Hello 0123"
for blur in [0, 2, 6, 12]:
    CASES[f"rect-blur{blur}"] = f"{{\\an7\\pos(200,80)\\c&HFFFFFF&\\alpha&H00&\\blur{blur}\\p1}}m 0 0 l 400 0 400 80 0 80{{\\p0}}"
CASES["rect-matrix-none"] = "MATRIX" + CASES["rect-blur0"]
CASES["rect-alpha"] = "{\\an7\\pos(200,80)\\c&HFFFFFF&\\alpha&H80&\\p1}m 0 0 l 400 0 400 80 0 80{\\p0}"


def main() -> int:
    work = Path(sys.argv[1]).resolve()
    work.mkdir(parents=True, exist_ok=True)
    fonts = work / "fonts"
    fonts.mkdir(exist_ok=True)
    for file in (ROOT / "web" / "fonts").glob("*.ttf"):
        shutil.copy(file, fonts / file.name)
    for key, text in CASES.items():
        ass = work / f"layout-{key}.ass"
        head = HEAD
        if text.startswith("MATRIX"):
            text = text[len("MATRIX"):]
            head = HEAD.replace("ScaledBorderAndShadow: yes\n", "ScaledBorderAndShadow: yes\nYCbCr Matrix: None\n")
        body = head + f"Dialogue: 0,0:00:00.00,0:00:05.00,Default,,0,0,0,,{text}\n"
        ass.write_text(body, encoding="utf-8")
        ass.with_name(f"layout-{key}-alpha.ass").write_text(body, encoding="utf-8")
        theirs = np.asarray(libass_layer(ass, ass.with_name(f"layout-{key}-alpha.ass"), (960, 240), 100), dtype=np.float64)
        with tempfile.TemporaryDirectory() as temp:
            subprocess.run([str(EXE), str(ass), f"{temp}/x", "100"], check=True, stderr=subprocess.DEVNULL)
            ours = np.asarray(Image.open(f"{temp}/x-100.png").convert("RGBA"), dtype=np.float64)
        ta, oa = theirs[..., 3], ours[..., 3]
        ratio = oa.sum() / max(ta.sum(), 1)
        line = f"{key:28} ink ratio {ratio:.3f}  libass ink {ta.sum() / 255:9.1f}"
        if ta.sum() and oa.sum():
            ys, xs = np.mgrid[0:240, 0:960]
            line += (f"  shift ({(xs * oa).sum() / oa.sum() - (xs * ta).sum() / ta.sum():+.2f},"
                     f" {(ys * oa).sum() / oa.sum() - (ys * ta).sum() / ta.sum():+.2f})")
        print(line)
        if key.startswith("rect-blur") or key.startswith("rect-matrix"):
            row = 120
            print("   libass ", " ".join(f"{int(v):3}" for v in ta[row, 180:221:2]))
            print("   songcut", " ".join(f"{int(v):3}" for v in oa[row, 180:221:2]))
    return 0


if __name__ == "__main__":
    sys.exit(main())
