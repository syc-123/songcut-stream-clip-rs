"""Compare songcut-render's image operations with Pillow / the Python studio (存档1).

Usage: SONGCUT_PY=/path/to/python-repo python3 tests/parity/image_probe.py [count]
Random RGBA pictures (PNG, so decoding is lossless) go through resize, ImageOps.fit, crop,
alpha_composite and cover_image in both; the RGBA bytes must be identical.
JPEGs (baseline / progressive, 4:4:4 / 4:2:2 / 4:2:0, grey) must decode identically too: the
Rust side uses libjpeg-turbo's decoder like Pillow.
"""
import base64, hashlib, io, json, os, random, subprocess, sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, os.environ.get("SONGCUT_PY", str(ROOT.parent / "songcut")))
from PIL import Image, ImageOps  # noqa: E402
from studio import common  # noqa: E402

rng = random.Random(int(os.environ.get("SEED", "3")))
FILTERS = {"box": Image.Resampling.BOX, "bilinear": Image.Resampling.BILINEAR, "hamming": Image.Resampling.HAMMING,
           "bicubic": Image.Resampling.BICUBIC, "lanczos": Image.Resampling.LANCZOS}


def picture(width, height, mode="RGBA"):
    image = Image.new("RGBA", (width, height))
    pixels = image.load()
    style = rng.random()
    for y in range(height):
        for x in range(width):
            if style < .4:
                pixels[x, y] = tuple(rng.randrange(256) for _ in range(4))
            else:
                alpha = 255 if style < .7 else (x * 7 + y * 3) % 256
                pixels[x, y] = ((x * 255) // max(1, width - 1), (y * 255) // max(1, height - 1), (x ^ y) & 255, alpha)
    return image.convert(mode) if mode != "RGBA" else image


def uri(image, fmt="PNG", **options):
    buffer = io.BytesIO()
    image.save(buffer, fmt, **options)
    return f"data:image/{fmt.lower()};base64," + base64.b64encode(buffer.getvalue()).decode()


def digest(image):
    return None if image is None else [image.width, image.height, hashlib.sha256(image.tobytes()).hexdigest()]


def main():
    count = int(sys.argv[1]) if len(sys.argv) > 1 else 40
    cases = []
    for _ in range(count):
        width, height = rng.randint(1, 90), rng.randint(1, 90)
        image = picture(width, height, rng.choice(["RGBA", "RGBA", "RGB", "L", "LA", "P"]))
        data = uri(image)
        rgba = image.convert("RGBA")
        cases.append(("decode_image", {"uri": data}, digest(common.decode_image(data))))
        name = rng.choice(list(FILTERS))
        size = (rng.randint(1, 120), rng.randint(1, 120))
        box = None
        if rng.random() < .5:
            left, top = rng.uniform(0, width * .6), rng.uniform(0, height * .6)
            box = [left, top, rng.uniform(left + .5, width), rng.uniform(top + .5, height)]
        cases.append(("resize", {"uri": data, "width": size[0], "height": size[1], "filter": name, "box": box},
                      digest(rgba.resize(size, FILTERS[name], box=box))))
        cases.append(("fit", {"uri": data, "width": size[0], "height": size[1]},
                      digest(ImageOps.fit(rgba, size, Image.Resampling.LANCZOS))))
        top = picture(rng.randint(1, 40), rng.randint(1, 40))
        crop = [rng.uniform(-20, width), rng.uniform(-20, height)]
        crop += [crop[0] + rng.uniform(0, 80), crop[1] + rng.uniform(0, 80)]
        x, y = rng.randint(-30, 60), rng.randint(-30, 60)
        expected = rgba.crop(crop)
        expected.alpha_composite(top, (x, y)) if x >= 0 and y >= 0 else None
        if x >= 0 and y >= 0:
            cases.append(("crop_composite", {"uri": data, "top": uri(top), "box": crop, "x": x, "y": y}, digest(expected)))
        transform = rng.choice([None, {}, {"x": rng.uniform(-1, 1), "y": rng.uniform(-1, 1), "scale": rng.uniform(.5, 4)},
                                {"scale": "2"}, {"x": "nan", "scale": None}])
        cases.append(("cover_image", {"uri": data, "transform": transform}, digest(common.cover_image(data, transform))))
        big = picture(rng.randint(8, 200), rng.randint(8, 200), rng.choice(["RGB", "RGB", "L"]))
        jpeg = uri(big, "JPEG", quality=rng.choice([60, 80, 95]), subsampling=rng.choice([0, 1, 2]),
                   progressive=rng.random() < .3)
        cases.append(("decode_image", {"uri": jpeg}, digest(common.decode_image(jpeg))))
        cases.append(("cover_image", {"uri": jpeg, "transform": transform}, digest(common.cover_image(jpeg, transform))))
    for bad in ["", "data:image/png;base64", "data:image/png;base64,@@@", "data:,aGVsbG8=", "data:image/png;base64,aGVsbG8"]:
        cases.append(("decode_image", {"uri": bad}, digest(common.decode_image(bad))))

    exe = ["cargo", "run", "-q", "--release", "-p", "songcut-render", "--example", "probe"]
    text = "\n".join(json.dumps({"fn": name, "arg": arg}) for name, arg, _ in cases)
    output = subprocess.run(exe, input=text, capture_output=True, text=True, cwd=ROOT, check=True).stdout.splitlines()
    failures = [(name, arg, want, json.loads(got)) for (name, arg, want), got in zip(cases, output) if json.loads(got) != want]
    for name, arg, want, got in failures[:10]:
        arg = {key: (value[:40] if isinstance(value, str) else value) for key, value in arg.items()}
        print("MISMATCH", name, json.dumps(arg)[:300], want, got)
    print(f"{len(cases) - len(failures)}/{len(cases)} match")
    sys.exit(1 if failures or len(output) != len(cases) else 0)


if __name__ == "__main__":
    main()
