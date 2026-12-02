"""Compare songcut-render's image filters with Pillow byte for byte: GaussianBlur, rotate
(BICUBIC, expand), ImageEnhance.Color, convert("L"), ImageChops.add, paste with a mask.

Usage: python3 tests/parity/filter_probe.py [count]   (needs Pillow 12.3.0)
"""
import base64, hashlib, io, json, os, random, subprocess, sys
from pathlib import Path

from PIL import Image, ImageChops, ImageEnhance, ImageFilter

ROOT = Path(__file__).resolve().parents[2]
rng = random.Random(int(os.environ.get("SEED", "6")))


def picture(width, height):
    image = Image.new("RGBA", (width, height))
    pixels = image.load()
    style = rng.random()
    for y in range(height):
        for x in range(width):
            if style < .3:
                pixels[x, y] = tuple(rng.randrange(256) for _ in range(4))
            else:
                alpha = 255 if style < .6 else (x * 9 + y * 5) % 256
                pixels[x, y] = ((x * 255) // max(1, width - 1), (y * 255) // max(1, height - 1), (x * y) & 255, alpha)
    return image


def uri(image):
    buffer = io.BytesIO()
    image.save(buffer, "PNG")
    return "data:image/png;base64," + base64.b64encode(buffer.getvalue()).decode()


def digest(image):
    return [image.width, image.height, hashlib.sha256(image.tobytes()).hexdigest()]


def main():
    count = int(sys.argv[1]) if len(sys.argv) > 1 else 200
    cases = []
    for _ in range(count):
        image = picture(rng.randint(1, 70), rng.randint(1, 70))
        op = rng.choice(["blur", "blur_gray", "color", "rotate", "gray", "add", "paste"])
        arg = {"op": op, "uri": uri(image)}
        if op == "blur":
            arg["value"] = rng.choice([0, .5, 1, 2.5, 5, 12, 20, 40, 100])
            want = image.filter(ImageFilter.GaussianBlur(arg["value"]))
        elif op == "blur_gray":
            arg["value"] = rng.choice([1, 3, 12.5, 30])
            want = image.getchannel(0).filter(ImageFilter.GaussianBlur(arg["value"]))
        elif op == "color":
            arg["value"] = rng.choice([0, .3, .75, 1, 1.4])
            want = ImageEnhance.Color(image).enhance(arg["value"])
        elif op == "rotate":
            arg["value"] = rng.choice([0, 90, 180, 270, -360 * rng.random(), 32.4, 45, 10.5])
            arg["expand"] = rng.random() < .5
            want = image.rotate(arg["value"], resample=Image.Resampling.BICUBIC, expand=arg["expand"])
        elif op == "gray":
            want = image.convert("L")
        elif op == "add":
            want = ImageChops.add(image.getchannel(0), image.getchannel(1), 1, -128)
        else:
            other = picture(rng.randint(1, 50), rng.randint(1, 50))
            arg.update(other=uri(other), x=rng.randint(-30, 60), y=rng.randint(-30, 60))
            want = image.copy()
            want.paste(other, (arg["x"], arg["y"]), other.getchannel("A"))
        cases.append((arg, digest(want)))
    exe = ["cargo", "run", "-q", "--release", "-p", "songcut-render", "--example", "probe"]
    text = "\n".join(json.dumps({"fn": "filter", "arg": arg}) for arg, _ in cases)
    output = subprocess.run(exe, input=text, capture_output=True, text=True, cwd=ROOT, check=True).stdout.splitlines()
    failures = {}
    for (arg, want), got in zip(cases, output):
        if json.loads(got) != want:
            failures.setdefault(arg["op"], []).append({k: v for k, v in arg.items() if k not in ("uri", "other")})
    for op, items in failures.items():
        print(f"{op}: {len(items)} mismatches, e.g. {items[:3]}")
    print(f"{len(cases) - sum(map(len, failures.values()))}/{len(cases)} match")
    sys.exit(1 if failures or len(output) != len(cases) else 0)


if __name__ == "__main__":
    main()
