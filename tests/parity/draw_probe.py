"""Compare songcut-render's ImageDraw port with Pillow, shape by shape, byte for byte.

Usage: python3 tests/parity/draw_probe.py [count]   (needs Pillow 12.3.0)
"""
import hashlib, json, os, random, subprocess, sys
from pathlib import Path

from PIL import Image, ImageDraw

ROOT = Path(__file__).resolve().parents[2]
rng = random.Random(int(os.environ.get("SEED", "9")))


def coordinate(limit):
    value = rng.uniform(-20, limit + 20)
    return round(value) if rng.random() < .5 else round(value, rng.randint(0, 3))


def box(width, height, small=False):
    x0, y0 = coordinate(width), coordinate(height)
    span = 12 if small else max(width, height)
    return [x0, y0, x0 + abs(rng.uniform(0, span)) * (1 if rng.random() < .95 else -1),
            y0 + abs(rng.uniform(0, span)) * (1 if rng.random() < .95 else -1)]


def ink(mode):
    if rng.random() < .15:
        return None
    if mode == "L":
        return rng.randrange(256)
    return [rng.randrange(256) for _ in range(3)] + [rng.choice([255, rng.randrange(256)])]


def operation(mode, width, height):
    kind = rng.choice(["rectangle", "ellipse", "rounded_rectangle", "pieslice", "arc", "polygon", "line", "point"])
    op = {"op": kind, "width": rng.choice([1, 1, 2, 3, 5, 6, 9, 16]), "fill": ink(mode)}
    if kind in ("rectangle", "ellipse", "rounded_rectangle"):
        op["xy"] = box(width, height, rng.random() < .3)
        op["outline"] = ink(mode) if rng.random() < .5 else None
        if kind == "rounded_rectangle":
            op["radius"] = rng.choice([0, 3, 5.5, 12, 46, 200, rng.uniform(0, 60)])
    elif kind in ("pieslice", "arc"):
        op["xy"] = box(width, height, rng.random() < .3)
        op["start"], op["end"] = rng.choice([(180, 270), (270, 360), (0, 90), (90, 180), (180, 360), (0, 180),
                                            (90, 270), (270, 90), (rng.uniform(-400, 400), rng.uniform(-400, 400))])
    elif kind in ("polygon", "line"):
        op["xy"] = [(coordinate(width), coordinate(height)) for _ in range(rng.randint(2, 6))]
        if kind == "line":
            op["joint"] = rng.choice([None, "curve"])
    else:
        op["xy"] = [coordinate(width), coordinate(height), 0, 0]
    return op


def apply(image, ops):
    mode = image.mode
    for op in ops:
        draw = ImageDraw.Draw(image, "RGBA" if mode == "RGBA" and rng.random() < .5 else None)
        tup = lambda value: tuple(value) if isinstance(value, list) else value
        fill, outline = tup(op.get("fill")), tup(op.get("outline"))
        try:
            if op["op"] == "rectangle":
                draw.rectangle(op["xy"], fill=fill, outline=outline, width=op["width"])
            elif op["op"] == "ellipse":
                draw.ellipse(op["xy"], fill=fill, outline=outline, width=op["width"])
            elif op["op"] == "rounded_rectangle":
                draw.rounded_rectangle(op["xy"], radius=op["radius"], fill=fill, outline=outline, width=op["width"])
            elif op["op"] == "pieslice" and fill is not None:
                draw.pieslice(op["xy"], op["start"], op["end"], fill=fill)
            elif op["op"] == "arc" and fill is not None:
                draw.arc(op["xy"], op["start"], op["end"], fill=fill, width=op["width"])
            elif op["op"] == "polygon" and fill is not None:
                draw.polygon(op["xy"], fill=fill)
            elif op["op"] == "line" and fill is not None:
                draw.line(op["xy"], fill=fill, width=op["width"], joint=op.get("joint"))
            elif op["op"] == "point" and fill is not None:
                draw.point(op["xy"][:2], fill=fill)
        except ValueError:
            pass   # Pillow refuses reversed boxes; the Rust side skips them


def main():
    count = int(sys.argv[1]) if len(sys.argv) > 1 else 300
    cases = []
    for index in range(count):
        mode = "L" if index % 4 == 3 else "RGBA"
        width, height = rng.randint(1, 120), rng.randint(1, 120)
        ops = [operation(mode, width, height) for _ in range(1 if index % 2 else rng.randint(1, 6))]
        image = Image.new(mode, (width, height))
        apply(image, ops)
        cases.append(({"mode": mode, "width": width, "height": height, "ops": ops},
                      [width, height, hashlib.sha256(image.tobytes()).hexdigest()]))
    exe = ["cargo", "run", "-q", "--release", "-p", "songcut-render", "--example", "probe"]
    text = "\n".join(json.dumps({"fn": "draw", "arg": arg}) for arg, _ in cases)
    output = subprocess.run(exe, input=text, capture_output=True, text=True, cwd=ROOT, check=True).stdout.splitlines()
    failures = [(arg, want) for (arg, want), got in zip(cases, output) if json.loads(got) != want]
    kinds = {}
    for arg, _ in failures:
        if len(arg["ops"]) == 1:
            kinds.setdefault(arg["ops"][0]["op"], []).append(arg)
    for kind, items in kinds.items():
        print(f"{kind}: {len(items)} single-op mismatches, e.g. {json.dumps(items[0])[:400]}")
    print(f"{len(cases) - len(failures)}/{len(cases)} match")
    sys.exit(1 if failures or len(output) != len(cases) else 0)


if __name__ == "__main__":
    main()
