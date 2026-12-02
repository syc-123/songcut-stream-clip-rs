"""Compare songcut-render's ASS overlays with the Python studio's write_ass / write_alpha_ass
(存档1): the files must be byte-identical for random projects of every theme.

Usage: SONGCUT_PY=/path/to/python-repo python3 tests/parity/ass_probe.py [count]
"""
import difflib, json, os, random, subprocess, sys, tempfile
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import pillow_layout  # noqa: E402,F401  (same text layout engine on both sides)
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, os.environ.get("SONGCUT_PY", str(ROOT.parent / "songcut")))
sys.path.insert(0, str(Path(__file__).parent))
from studio.ass import write_alpha_ass, write_ass  # noqa: E402
from studio.common import THEMES  # noqa: E402
from layers_probe import project as random_project, rng  # noqa: E402

WORDS = ["春风十里", "不如你", "Hello world", "{\\b1}注入", "a\\b", "很长很长很长的一句歌词" * 3, "", "line\nbreak", "😀"]


def lyrics():
    result, time = [], rng.uniform(0, 2)
    for _ in range(rng.randint(0, 9)):
        time += rng.choice([0, .01, rng.uniform(.1, .5), rng.uniform(.5, 4)])
        line = {"time": rng.choice([round(time, 3), f"{int(time // 60):02d}:{time % 60:05.2f}", time])}
        if rng.random() < .95:
            line["text"] = rng.choice(WORDS) + rng.choice(WORDS)
        if rng.random() < .5:
            line["translation"] = rng.choice(WORDS + [None, 0, 5])
        result.append(line)
    rng.shuffle(result) if rng.random() < .2 else None
    return result


def main():
    count = int(sys.argv[1]) if len(sys.argv) > 1 else 60
    cases = []
    folder = Path(tempfile.mkdtemp())
    for index in range(count):
        theme = THEMES[index % len(THEMES)]
        p = random_project(theme)
        p.pop("coverData", None) if rng.random() < .5 else None
        p["lyrics"] = lyrics()
        if rng.random() < .5:
            p["lyricDisplay"] = "scroll"
        duration = rng.choice([rng.uniform(.5, 20), round(rng.uniform(1, 30)), 3.0])
        only = rng.choice([None, "lyrics", "progress"] + (["lyrics-dim"] if theme == "immersive-lyrics" else []))
        contrast = [rng.random() for _ in range(rng.randint(1, 60))] if rng.random() < .3 else None
        source = write_ass(p, duration, folder / "a.ass", only=only, contrast=contrast)
        alpha = write_alpha_ass(source, folder / "b.ass")
        cases.append(({"project": p, "duration": duration, "only": only, "contrast": contrast},
                      {"text": source.read_text(encoding="utf-8"), "alpha": alpha.read_text(encoding="utf-8")}))
    exe = ["cargo", "run", "-q", "--release", "-p", "songcut-render", "--example", "probe"]
    text = "\n".join(json.dumps({"fn": "ass", "arg": arg}) for arg, _ in cases)
    output = subprocess.run(exe, input=text, capture_output=True, text=True, cwd=ROOT, check=True).stdout.splitlines()
    failures = 0
    for (arg, want), got in zip(cases, output):
        got = json.loads(got)
        if got != want:
            failures += 1
            if failures <= 3:
                print("MISMATCH", arg["project"]["theme"], arg["only"], "duration", arg["duration"])
                diff = list(difflib.unified_diff(want["text"].splitlines(), got["text"].splitlines(), "python", "rust", n=0, lineterm=""))
                print("\n".join(line[:400] for line in diff[:12]))
    print(f"{len(cases) - failures}/{len(cases)} match")
    sys.exit(1 if failures or len(output) != len(cases) else 0)


if __name__ == "__main__":
    main()
