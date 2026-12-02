"""Compare songcut-core with the Python studio (存档1) on random project data.

Usage: SONGCUT_PY=/path/to/songcut-stream-clip(存档1) python3 tests/parity/core_probe.py [count]
"""
import json, math, os, random, subprocess, sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, os.environ.get("SONGCUT_PY", str(ROOT.parent / "songcut")))
from studio.common import parse_time, scroll_center_index, theme_of, vinyl_seconds_per_turn  # noqa: E402
from studio.layers import SCHEMA, group_box, group_font, normalize_layout  # noqa: E402

rng = random.Random(int(os.environ.get("SEED", "7")))
THEMES = list(SCHEMA) + ["paper", None, 3]
ODD = [None, True, False, 0, -0.0, 0.0, 1, -5, 2.5, 1e12, -1e12, "12", " 7 ", "abc", "", "1_0", "inf", "-inf", "nan",
       "0", "0.0", [], {}, [1], "1e3", ".5", "1.", "--1", "Infinity"]


def number():
    pick = rng.random()
    if pick < .3:
        return rng.choice(ODD)
    if pick < .6:
        return rng.randint(-4000, 4000)
    return round(rng.uniform(-50, 4000), rng.randint(0, 4))


def element(spec):
    value = {}
    for key in ("x", "y", "scale", "width", "height"):
        if rng.random() < .6:
            value[key] = number()
    if rng.random() < .3:
        value["visible"] = rng.choice([False, True, 0, None, "false"])
    if rng.random() < .4:
        value["font"] = rng.choice(["SimHei", "", None, 3, "字" * 120])
    if rng.random() < .5:
        value["sizes"] = {key: number() for key in list(spec.get("texts", {})) + ["bogus"] if rng.random() < .7}
    if rng.random() < .5:
        value["options"] = rng.choice([None, {}, {key: number() for key in spec.get("options", {})}])
    return value if rng.random() < .95 else rng.choice([None, 5, "x", []])


def project():
    theme = rng.choice(THEMES)
    real = theme if theme in SCHEMA else "flow-player"
    layouts = {real: {key: element(spec) for key, spec in SCHEMA[real].items() if rng.random() < .8}}
    if rng.random() < .1:
        layouts = rng.choice([None, [], {real: 5}])
    return {"theme": theme, "layouts": layouts}


def lyrics():
    return [{"time": rng.choice([number(), f"{rng.randint(0, 3)}:{rng.uniform(0, 59):.2f}", "1:02:03"])}
            for _ in range(rng.randint(0, 6))]


def same_types(a, b):
    """Like same(), but ints and floats must match too (they print differently)."""
    if isinstance(a, dict) and isinstance(b, dict):
        return a.keys() == b.keys() and all(same_types(a[k], b[k]) for k in a)
    if isinstance(a, list) and isinstance(b, list):
        return len(a) == len(b) and all(same_types(x, y) for x, y in zip(a, b))
    if isinstance(a, bool) or isinstance(b, bool):
        return a is b
    if isinstance(a, (int, float)) and isinstance(b, (int, float)) and type(a) is not type(b):
        return False
    return same(a, b)


def same(a, b):
    if isinstance(a, dict) and isinstance(b, dict):
        return a.keys() == b.keys() and all(same(a[k], b[k]) for k in a)
    if isinstance(a, list) and isinstance(b, list):
        return len(a) == len(b) and all(same(x, y) for x, y in zip(a, b))
    if isinstance(a, bool) or isinstance(b, bool):
        return a is b
    if isinstance(a, float) and isinstance(b, str) and not math.isfinite(a):
        b = float(b)
    if isinstance(a, (int, float)) and isinstance(b, (int, float)):
        return a == b or (math.isnan(a) and math.isnan(b)) or abs(a - b) < 1e-9 * max(1, abs(a))
    return a == b


def main():
    count = int(sys.argv[1]) if len(sys.argv) > 1 else 3000
    cases = []
    for _ in range(count):
        p = project()
        real = theme_of(p)
        key = rng.choice(list(SCHEMA[real]))
        cases += [("normalize_layout", p, normalize_layout(p)), ("theme_of", p, theme_of(p)),
                  ("group_info", {"project": p, "key": key},
                   {"box": list(group_box(p, key)), "font": group_font(p, key)})]
        value = number()
        cases.append(("vinyl_seconds_per_turn", value, vinyl_seconds_per_turn(value)))
        cases.append(("parse_time", value, parse_time(value)))
        lines, seconds = lyrics(), rng.uniform(-1, 200)
        cases.append(("scroll_center_index", {"lyrics": lines, "seconds": seconds}, scroll_center_index(lines, seconds)))
    exe = ["cargo", "run", "-q", "--release", "-p", "songcut-core", "--example", "probe"]
    text = "\n".join(json.dumps({"fn": name, "arg": arg}, allow_nan=True) for name, arg, _ in cases)
    output = subprocess.run(exe, input=text, capture_output=True, text=True, cwd=ROOT, check=True).stdout.splitlines()
    failures = [(name, arg, expected, json.loads(got)) for (name, arg, expected), got in zip(cases, output)
                if not (same_types if name == "normalize_layout" else same)(expected, json.loads(got))]
    for failure in failures[:10]:
        print("MISMATCH", json.dumps(failure, ensure_ascii=False, default=str)[:600])
    print(f"{len(cases) - len(failures)}/{len(cases)} match")
    sys.exit(1 if failures or len(output) != len(cases) else 0)


if __name__ == "__main__":
    main()
