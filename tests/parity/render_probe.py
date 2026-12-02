"""Compare songcut-render's fonts and text measuring with Pillow / the Python studio (存档1).

Usage: SONGCUT_PY=/path/to/python-repo python3 tests/parity/render_probe.py [texts-per-font]
Checks every font file under /usr/share/fonts and web/fonts (and SONGCUT_FONT_DIR).
"""
import json, os, random, subprocess, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import pillow_layout  # noqa: E402,F401  (same text layout engine on both sides)
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, os.environ.get("SONGCUT_PY", str(ROOT.parent / "songcut")))
from PIL import ImageFont  # noqa: E402
from studio import common, hydrogen  # noqa: E402

rng = random.Random(int(os.environ.get("SEED", "5")))
SAMPLES = ["Hello 世界 AV", "未命名歌曲", "covered by 某某", "00:12", "The quick brown fox, AVATAR Ty.",
           "（空白歌词）…", "WAVE/To. ff fi ffl", "春风十里不如你 Spring", "ÀÉÎõü ß", "😀 emoji", "á combining"]
ALPHABET = "abcdefgAVTWYyo.,:;!? 0123456789一二三四五六七八九十风花雪月春夏秋冬我你他的了（）「」…—ABCXYZ"


def font_files():
    dirs = [Path("/usr/share/fonts"), ROOT / "web" / "fonts"]
    if os.environ.get("SONGCUT_FONT_DIR"):
        dirs.append(Path(os.environ["SONGCUT_FONT_DIR"]))
    for folder in dirs:
        for path in sorted(folder.rglob("*")):
            if path.suffix.lower() in (".ttf", ".ttc", ".otf", ".otc"):
                yield path


def main():
    per_font = int(sys.argv[1]) if len(sys.argv) > 1 else 6
    cases = []
    for path in font_files():
        for index in range(16):
            try:
                pil = ImageFont.truetype(str(path), 12, index=index)
            except (OSError, ValueError):
                break
            cases.append(("names", {"path": str(path), "index": index}, list(pil.getname())))
            for _ in range(per_font):
                size = rng.choice([8, 12, 14, 17, 18, 21, 22, 28, 31, 33, 48, 64, 100, 1000])
                text = rng.choice(SAMPLES) if rng.random() < .5 else "".join(rng.choice(ALPHABET) for _ in range(rng.randint(1, 24)))
                font = ImageFont.truetype(str(path), size, index=index)
                arg = {"path": str(path), "index": index, "size": size, "text": text}
                cases.append(("length", arg, font.getlength(text)))
                cases.append(("metrics", arg, list(font.getmetrics())))
                width = rng.uniform(0, font.getlength(text) * 1.1 + 1)
                cases.append(("fit_text", dict(arg, width=width), common.fit_text(text, font, width)))
                lines = rng.choice([1, 2, 3])
                cases.append(("wrap_text", dict(arg, width=width / 2 + 5, lines=lines),
                              hydrogen.wrap_text(text, font.getlength, width / 2 + 5, lines)))
            if path.suffix.lower() not in (".ttc", ".otc"):
                break
    for theme in ("sans", "sans_bold", "serif", "english", "time"):
        for size in (14, 20, 31, 48, 1000):
            arg = {"theme": theme, "size": size, "text": rng.choice(SAMPLES)}
            font = common.font(theme, size)
            cases.append(("length", arg, font.getlength(arg["text"])))
            cases.append(("metrics", arg, list(font.getmetrics())))
    bundled = str(ROOT / "web" / "fonts")
    common.BUNDLED_FONT_DIR = Path(bundled)
    common.FONT_SCAN_DIRS[0] = Path(bundled)
    common.bundled_fonts.cache_clear(); common.system_fonts.cache_clear()
    expected = {"families": [[name, e["label"], list(e["regular"]) if e["regular"] else None,
                              list(e["bold"]) if e["bold"] else None, bool(e.get("bundled"))]
                             for name, e in common.system_fonts().items()]}
    sys.path.insert(0, str(Path(common.__file__).parent.parent))
    from studio import server
    server.bundled_fonts = common.bundled_fonts
    expected["list"] = [item["family"] for item in server.font_list()]
    cases.append(("system_fonts", {"bundled": bundled}, expected))

    exe = ["cargo", "run", "-q", "--release", "-p", "songcut-render", "--example", "probe"]
    text = "\n".join(json.dumps({"fn": name, "arg": arg}) for name, arg, _ in cases)
    output = subprocess.run(exe, input=text, capture_output=True, text=True, cwd=ROOT, check=True).stdout.splitlines()
    failures = {}
    for (name, arg, want), got in zip(cases, output):
        got = json.loads(got)
        if got != want:
            failures.setdefault(name, []).append((arg, want, got))
    for name, items in failures.items():
        print(f"{name}: {len(items)} mismatches")
        for arg, want, got in items[:int(os.environ.get("SHOW","6"))]:
            print("   ", json.dumps(arg, ensure_ascii=False)[:160], "| python:", json.dumps(want, ensure_ascii=False)[:300],
                  "| rust:", json.dumps(got, ensure_ascii=False)[:300])
    print(f"{len(cases) - sum(map(len, failures.values()))}/{len(cases)} match")
    sys.exit(1 if failures or len(output) != len(cases) else 0)


if __name__ == "__main__":
    main()
