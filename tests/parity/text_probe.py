"""Compare songcut-render's text drawing (FreeType glyphs, anchors, mask blending) with
Pillow's ImageDraw.text, byte for byte, on every font installed here.

Usage: python3 tests/parity/text_probe.py [count]   (needs Pillow 12.3.0 with Raqm)
"""
import glob, hashlib, json, os, random, subprocess, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import pillow_layout  # noqa: E402,F401  (same text layout engine on both sides)
from pathlib import Path

from PIL import Image, ImageDraw, ImageFont

ROOT = Path(__file__).resolve().parents[2]
rng = random.Random(int(os.environ.get("SEED", "4")))
FONTS = sorted(glob.glob(str(ROOT / "web/fonts/*.ttf")) + glob.glob("/usr/share/fonts/**/*.tt[fc]", recursive=True)
               + glob.glob("/usr/share/fonts/**/*.otf", recursive=True))
# Variable fonts are left out: their contextual alternates (calt) render differently from Pillow's
# in a few cases (known difference; the studio itself skips variable fonts it ships).
FONTS = [path for path in FONTS if "-VF" not in path and "Emoji" not in path and "[" not in path
         and "Variable" not in path]
TEXTS = ["未命名歌曲", "covered by 某某", "00:12", "The quick brown fox, AVATAR Ty.", "（空白歌词）…", "WAVE/To. fi",
         "春风十里不如你 Spring", "歌回切片", "Hello\n世界", "a\nbb\nccc", "", "   "]


def main():
    count = int(sys.argv[1]) if len(sys.argv) > 1 else 300
    cases = []
    for index in range(count):
        mode = "L" if index % 5 == 4 else "RGBA"
        width, height = rng.randint(20, 260), rng.randint(20, 140)
        image = Image.new(mode, (width, height))
        draw = ImageDraw.Draw(image)
        ops = []
        if rng.random() < .5:
            fill = rng.randrange(256) if mode == "L" else [rng.randrange(256) for _ in range(3)] + [rng.choice([0, 90, 255])]
            box = [rng.randint(0, width), rng.randint(0, height)]
            box += [box[0] + rng.randint(0, width), box[1] + rng.randint(0, height)]
            draw.rectangle(box, fill=tuple(fill) if isinstance(fill, list) else fill)
            ops.append({"op": "fill_rect", "xy": box, "fill": fill})
        for _ in range(rng.randint(1, 3)):
            path = rng.choice(FONTS)
            size = rng.choice([8, 12, 14, 16, 18, 21, 25, 33, 48, 64])
            try:
                font = ImageFont.truetype(path, size)
            except OSError:
                continue
            text = rng.choice(TEXTS)
            anchor = rng.choice(["la", "lt", "ls", "rs", "ms", "mt", "lm", "rb", "ld", "ra", "mm"])
            xy = [rng.uniform(-30, width + 30), rng.uniform(-10, height + 30)]
            if rng.random() < .4:
                xy = [round(v) for v in xy]
            fill = rng.randrange(256) if mode == "L" else [rng.randrange(256) for _ in range(3)] + [rng.choice([255, 209, 140])]
            try:
                draw.text(xy, text, font=font, fill=tuple(fill) if isinstance(fill, list) else fill, anchor=anchor)
            except ValueError:
                pass
            ops.append({"op": "text", "xy": xy + [0, 0], "fill": fill, "anchor": anchor, "text": text,
                        "font": {"path": path, "index": 0, "size": size}})
        cases.append(({"mode": mode, "width": width, "height": height, "ops": ops},
                      [width, height, hashlib.sha256(image.tobytes()).hexdigest()]))
    exe = ["cargo", "run", "-q", "--release", "-p", "songcut-render", "--example", "probe"]
    text = "\n".join(json.dumps({"fn": "draw", "arg": arg}) for arg, _ in cases)
    output = subprocess.run(exe, input=text, capture_output=True, text=True, cwd=ROOT, check=True).stdout.splitlines()
    failures = [arg for (arg, want), got in zip(cases, output) if json.loads(got) != want]
    for arg in failures[:8]:
        print("MISMATCH", json.dumps(arg, ensure_ascii=False)[:500])
    if failures and os.environ.get("FAILURES"):
        Path(os.environ["FAILURES"]).write_text(json.dumps(failures, ensure_ascii=False))
    print(f"{len(cases) - len(failures)}/{len(cases)} match")
    sys.exit(1 if failures or len(output) != len(cases) else 0)


if __name__ == "__main__":
    main()
