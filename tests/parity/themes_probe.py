"""Compare songcut-core's theme rules (hydrogen, center record, portrait, contrast) with the
Python studio (存档1) on random input. Text is measured with a fake per-character width on both
sides, so only the rules are compared here (real fonts: render_probe.py).

Usage: SONGCUT_PY=/path/to/python-repo python3 tests/parity/themes_probe.py [count]
"""
import json, math, os, random, subprocess, sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, os.environ.get("SONGCUT_PY", str(ROOT.parent / "songcut")))
from studio import center_record, contrast, hydrogen, portrait  # noqa: E402
from studio.common import parse_time  # noqa: E402
from studio.layers import SCHEMA  # noqa: E402
from core_probe import number, project as random_project, same, rng  # noqa: E402


def measure(scale):
    return lambda text: sum(ord(c) % 17 + 5 for c in str(text)) * scale


class FakeFont:
    def __init__(self, size):
        self.getlength = measure(size / 20)


def color():
    return "#" + "".join(rng.choice("0123456789abcdefABCDEF") for _ in range(6))


def settings_project():
    project = {}
    if rng.random() < .7:
        project["hydrogenBackgroundColors"] = rng.choice([[color(), color(), color()], [color()], None, ["#12345g", color(), color()], "x"])
    if rng.random() < .5:
        project["hydrogenAppearance"] = rng.choice(["light", "dark", None, 3])
    for key in ("hydrogenBrightness", "hydrogenGradientStrength", "immersiveBackdropBlur"):
        if rng.random() < .6:
            project[key] = number()
    return project


WORDS = ["春风", "十里", "不如你", "Hello", "world", "（空白）", "AVATAR", "", "a\nb", "x" * 40, "很长的一句歌词" * 4]


def lines():
    result = []
    time = rng.uniform(-1, 3)
    for _ in range(rng.randint(0, 8)):
        time += rng.choice([0, rng.uniform(0, .5), rng.uniform(.5, 6)])
        line = {"time": round(time, 2) if rng.random() < .8 else f"00:{time:05.2f}"}
        if rng.random() < .9:
            line["text"] = rng.choice(WORDS) + rng.choice(WORDS)
        if rng.random() < .5:
            line["translation"] = rng.choice(WORDS + [None, 0, 5])
        result.append(line)
    return result


def main():
    count = int(sys.argv[1]) if len(sys.argv) > 1 else 500
    cases = []
    for _ in range(count):
        project = settings_project()
        cases.append(("hydrogen.normalize_settings", project, hydrogen.normalize_settings(project)))
        cases.append(("hydrogen.display_colors", project, [list(c) for c in hydrogen.display_colors(project)]))
        cases.append(("hydrogen.theme_ink", project, list(hydrogen.theme_ink(project).values())))
        cases.append(("center_record.accent", project, list(center_record.accent(project))))
        pixels = [rng.randrange(256) for _ in range(4 * rng.randint(0, 64))]
        if rng.random() < .5:
            pixels = [v if i % 4 == 3 else rng.randrange(256) for i, v in enumerate([255] * len(pixels))]
        cases.append(("hydrogen.gradient_colors_from_pixels", pixels, hydrogen.gradient_colors_from_pixels(pixels)))

        lyric_lines, seconds = lines(), rng.uniform(-1, 40)
        prepared = hydrogen.prepare_lyrics(lyric_lines, parse_time, lambda name, size: FakeFont(size))
        cases.append(("hydrogen.layout", {"lines": lyric_lines, "seconds": seconds, "scrolling": rng.random() < .8},
                      None))
        name, arg, _ = cases[-1]
        cases[-1] = (name, arg, {"prepared": prepared, "layout": hydrogen.lyric_layout(prepared, seconds, arg["scrolling"])})
        motion = center_record.lyric_motion(lyric_lines, seconds, parse_time)
        cases.append(("center_record.lyric_motion", {"lines": lyric_lines, "seconds": seconds},
                      [{"index": next(i for i, l in enumerate(lyric_lines) if l is row["line"]), "alpha": row["alpha"],
                        "offset": row["offset"]} for row in motion]))

        theme = rng.choice(portrait.THEMES)
        box = [rng.uniform(-100, 1100), rng.uniform(-100, 1900), rng.uniform(20, 1200), rng.uniform(20, 2000)]
        sizes = {key: rng.uniform(6, 120) for key in ("title", "artist", "main", "translation", "current", "total", "remaining")}
        options = rng.choice([{}, {"activeScale": rng.uniform(100, 250), "lineSpacing": rng.uniform(50, 300)}])
        footer = rng.uniform(6, 60)
        cases.append(("portrait.geometry", {"theme": theme, "box": box, "sizes": sizes, "options": options, "footer": footer},
                      {"info": portrait.info_layout(theme, box, sizes),
                       "frame": portrait.lyric_frame(theme, box, sizes, options),
                       "progress": portrait.progress_layout(theme, box, sizes),
                       "controls": portrait.controls_layout(theme, box),
                       "footer": portrait.footer_layout(box, footer)}))
        frame = portrait.lyric_frame("immersive-lyrics", box, sizes, options)
        blocks = portrait.immersive_blocks(lyric_lines, parse_time, measure(1), measure(.5), frame)
        duration = rng.uniform(0, 60)
        mask = list(portrait.lyrics_mask(frame).getchannel(0).crop((0, 0, 1, 1920)).tobytes())
        cases.append(("portrait.immersive", {"lines": lyric_lines, "box": box, "sizes": sizes, "options": options,
                                             "seconds": seconds, "duration": duration},
                      {"blocks": blocks, "layout": portrait.immersive_layout(blocks, seconds, duration, frame), "mask": mask,
                       "active": portrait.active_line([b["time"] for b in blocks], seconds)}))
        u, v, t = rng.random(), rng.random(), rng.uniform(0, 300)
        colors = portrait.immersive_colors(project)
        cases.append(("portrait.colors", dict(project, u=u, v=v, t=t),
                      {"geq": portrait.fluid_geq(colors, True), "still": portrait.fluid_geq(colors, False),
                       "fluid": portrait.fluid_color(colors, u, v, t), "tint": list(portrait.dim_tint(colors)),
                       "blur": portrait.backdrop_blur(project), "light": [list(c) for c in hydrogen.display_colors(project)]}))
        widths = [rng.uniform(0, 300) for _ in range(rng.randint(0, 4))]
        fill = rng.uniform(-.2, 1.2)
        cases.append(("portrait.row_fills", {"widths": widths, "fill": fill}, portrait.row_fills(widths, fill)))

        layout_project = random_project()
        layout_project["theme"] = rng.choice(["vinyl-player", "flow-player", "hydrogen-player"])
        for key in ("vinylBackgroundBlur", "flowBackgroundBlur"):
            if rng.random() < .6:
                layout_project[key] = number()
        real = "vinyl-player" if layout_project["theme"] == "vinyl-player" else "flow-player"
        groups = rng.sample(list(SCHEMA[real]), rng.randint(1, 3))
        samples = [rng.randrange(256) for _ in range(rng.randint(0, 30))]
        captured = []

        class Result:
            returncode = 0
            stdout = bytes(12)

        real_run = subprocess.run
        contrast.subprocess.run = lambda args, **kw: captured.append(args) or Result()
        contrast.sample_background("ffmpeg", "in.mp4", 3.0, layout_project, groups[0])
        contrast.sample_background_groups("ffmpeg", "in.mp4", 3.0, layout_project, groups if len(groups) > 1 else groups * 2)
        contrast.subprocess.run = real_run
        multi_groups = groups if len(groups) > 1 else groups * 2
        cases.append(("contrast", {"project": layout_project, "groups": multi_groups, "samples": samples},
                      {"blur": contrast.background_blur(layout_project), "timeline": contrast.timeline(samples),
                       "rects": [list(contrast.sample_rectangle(layout_project, g)) for g in multi_groups],
                       "single": captured[0][captured[0].index("-vf") + 1],
                       "multi": captured[1][captured[1].index("-filter_complex") + 1]}))

    exe = ["cargo", "run", "-q", "--release", "-p", "songcut-core", "--example", "probe"]
    text = "\n".join(json.dumps({"fn": name, "arg": arg}, allow_nan=True) for name, arg, _ in cases)
    output = subprocess.run(exe, input=text, capture_output=True, text=True, cwd=ROOT, check=True).stdout.splitlines()
    failures = {}
    for (name, arg, want), got in zip(cases, output):
        got = json.loads(got)
        want = json.loads(json.dumps(want, allow_nan=True))
        if not same(want, got):
            failures.setdefault(name, []).append((arg, want, got))
    for name, items in failures.items():
        print(f"{name}: {len(items)} mismatches")
        for arg, want, got in items[:3]:
            print("   arg:", json.dumps(arg, ensure_ascii=False)[:300])
            print("   python:", json.dumps(want, ensure_ascii=False)[:600])
            print("   rust:  ", json.dumps(got, ensure_ascii=False)[:600])
    total = len(cases) - sum(map(len, failures.values()))
    print(f"{total}/{len(cases)} match")
    sys.exit(1 if failures or len(output) != len(cases) else 0)


if __name__ == "__main__":
    main()
