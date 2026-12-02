"""Compare songcut-render's still layers with the Python studio's LayoutRenderer (存档1):
background, every painted element, the static progress layer, and the layer after the free
layout moved / scaled / clipped it — byte for byte, for random projects of every theme.

Usage: SONGCUT_PY=/path/to/python-repo python3 tests/parity/layers_probe.py [count]
"""
import base64, hashlib, io, json, os, random, subprocess, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import pillow_layout  # noqa: E402,F401  (same text layout engine on both sides)
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, os.environ.get("SONGCUT_PY", str(ROOT.parent / "songcut")))
from PIL import Image  # noqa: E402
from studio.common import THEMES  # noqa: E402
from studio.layers import SCHEMA, LayoutRenderer, clip_to_box, group_box, normalize_layout, transform_layer  # noqa: E402

rng = random.Random(int(os.environ.get("SEED", "8")))
TEXTS = ["", "春风十里", "很长很长的歌名" * 6, "Hello World", "covered by 某某", "A / B", "  spaced  out  ", 0, 5, None]


def picture(width, height, fmt):
    image = Image.new("RGB" if fmt == "JPEG" else "RGBA", (width, height))
    pixels = image.load()
    for y in range(height):
        for x in range(width):
            color = ((x * 255) // max(1, width - 1), (y * 255) // max(1, height - 1), (x * y) % 256)
            pixels[x, y] = color if fmt == "JPEG" else color + (rng.choice([255, 255, 120, 0]) if x % 7 == 0 else 255,)
    buffer = io.BytesIO()
    image.save(buffer, fmt, **({"quality": 85} if fmt == "JPEG" else {}))
    return f"data:image/{fmt.lower()};base64," + base64.b64encode(buffer.getvalue()).decode()


def number(low, high):
    return rng.choice([rng.uniform(low, high), round(rng.uniform(low, high)), None, "x"])


def color():
    return "#" + "".join(rng.choice("0123456789abcdef") for _ in range(6))


def project(theme):
    p = {"theme": theme}
    for key in ("title", "artist", "album", "footer"):
        if rng.random() < .8:
            p[key] = rng.choice(TEXTS)
    if rng.random() < .7:
        p["coverData"] = picture(rng.randint(20, 90), rng.randint(20, 90), rng.choice(["PNG", "JPEG"]))
        if rng.random() < .4:
            p["coverTransform"] = {"x": rng.uniform(-1, 1), "y": rng.uniform(-1, 1), "scale": rng.uniform(1, 3)}
    if rng.random() < .6:
        p["hydrogenBackgroundColors"] = [color(), color(), color()]
    for key, low, high in (("hydrogenBrightness", .6, 1.4), ("hydrogenGradientStrength", 0, 1), ("flowAmbientBlur", 0, 100),
                           ("immersiveBackdropBlur", 0, 200), ("vinylSecondsPerTurn", 0, 80)):
        if rng.random() < .4:
            p[key] = number(low, high)
    if rng.random() < .3:
        p["hydrogenAppearance"] = "light"
    if rng.random() < .3:
        p["vinylBackgroundColors"] = [color(), color(), color()]
    if theme == "vinyl-player" and rng.random() < .2:
        p["vinylBackgroundMode"] = "custom-image"
        p["vinylBackgroundData"] = picture(40, 30, "PNG")
    layout = {}
    for key, spec in SCHEMA.get(theme, {}).items():
        if rng.random() < .5:
            value = {"x": rng.uniform(-200, 200), "y": rng.uniform(-200, 200), "scale": rng.choice([1, .5, 1.5, rng.uniform(.25, 2)])}
            if spec.get("resizable") and rng.random() < .5:
                value["width"] = spec["width"] * rng.uniform(.3, 1.5)
                value["height"] = spec["height"] * rng.uniform(.3, 1.5)
            if spec.get("texts") and rng.random() < .5:
                value["sizes"] = {text: rng.uniform(8, 80) for text in spec["texts"]}
            if rng.random() < .1:
                value["visible"] = False
            layout[key] = value
    p["layouts"] = {theme: layout}
    return p


def msvc_noise(size, sigma):
    """Image.effect_noise with the Windows C library's rand() from its default seed (the Rust
    port uses that sequence; Pillow on Linux uses glibc's rand())."""
    import math
    state = 1

    def rand():
        nonlocal state
        state = (state * 214013 + 2531011) & 0xFFFFFFFF
        return (state >> 16) & 0x7FFF
    out, pending = bytearray(), None
    for _ in range(size[0] * size[1]):
        if pending is not None:
            this, pending = pending, None
        else:
            while True:
                v1 = rand() * (2.0 / 32767) - 1.0
                v2 = rand() * (2.0 / 32767) - 1.0
                radius = v1 * v1 + v2 * v2
                if radius < 1.0:
                    break
            factor = math.sqrt(-2.0 * math.log(radius) / radius)
            this, pending = factor * v1, factor * v2
        value = 128 + sigma * this
        out.append(0 if value <= 0 else int(value) if value < 256 else 255)
    return Image.frombytes("L", size, bytes(out))


Image.effect_noise = msvc_noise


def digest(image):
    return [image.width, image.height, hashlib.sha256(image.tobytes()).hexdigest()]


def expected(p, use_video, seconds):
    renderer = LayoutRenderer(p, 3, use_video)
    layout = normalize_layout(p)
    theme = renderer.theme
    painters, moved = {}, {}
    for key, painter in renderer.painters.items():
        image = painter(seconds)
        spec = SCHEMA[theme][key]
        clipped = image if spec.get("clip") is False or not spec.get("resizable") else clip_to_box(image, group_box(p, key, layout))
        moved[key] = digest(transform_layer(clipped, spec, layout[key]))
        painters[key] = digest(image)
    return {"background": digest(renderer.background.convert("RGBA")), "painters": painters,
            "progress": digest(renderer.progress_layer()), "moved": moved}


def main():
    count = int(sys.argv[1]) if len(sys.argv) > 1 else 24
    cases = []
    for index in range(count):
        theme = THEMES[index % len(THEMES)]
        p = project(theme)
        use_video = rng.random() < .3
        seconds = rng.choice([0, 0, 3.7, 20])
        cases.append(({"project": p, "use_video": use_video, "seconds": seconds}, expected(p, use_video, seconds)))
    exe = ["cargo", "run", "-q", "--release", "-p", "songcut-render", "--example", "probe"]
    text = "\n".join(json.dumps({"fn": "layers", "arg": arg}) for arg, _ in cases)
    output = subprocess.run(exe, input=text, capture_output=True, text=True, cwd=ROOT, check=True).stdout.splitlines()
    total = failures = 0
    for (arg, want), got in zip(cases, output):
        got = json.loads(got)
        theme = arg["project"]["theme"]
        for part in ("background", "progress"):
            total += 1
            if got[part] != want[part]:
                failures += 1
                print("MISMATCH", theme, part)
        for part in ("painters", "moved"):
            for key in want[part]:
                total += 1
                if got[part].get(key) != want[part][key]:
                    failures += 1
                    print("MISMATCH", theme, part, key)
    print(f"{total - failures}/{total} match")
    sys.exit(1 if failures or len(output) != len(cases) else 0)


if __name__ == "__main__":
    main()
