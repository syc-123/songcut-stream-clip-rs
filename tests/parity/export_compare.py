"""Golden export comparison: the same projects exported by the Python studio (存档1) and by
songcut (Rust) through the HTTP API, compared frame by frame.

Both services run the same FFmpeg, so identical overlay PNGs / ASS files / commands give
identical frames. songcut runs its phase 1 filter graph here (SONGCUT_RENDERER=ffmpeg) exactly as 存档1 wrote it
(SONGCUT_LEGACY=1: no YCbCr matrix fix, no rotate angle fix);
phase2_compare.py compares the frames songcut draws itself with that graph. The check decodes both MP4s at a few moments and reports the largest
per-channel difference.

Run:  SONGCUT_PY=/path/to/python-studio python tests/parity/export_compare.py [--keep DIR]
Needs FFmpeg with libass, a release build (cargo build --release -p songcut-studio) and the
Python studio's requirements (Pillow 12.3.0).
"""
from __future__ import annotations

import argparse
import base64
import io
import json
import os
import shutil
import socket
import subprocess
import sys
import tempfile
import time
import urllib.error
import urllib.request
from pathlib import Path

from PIL import Image, ImageChops, ImageDraw

RUST_ROOT = Path(__file__).resolve().parents[2]
PY_ROOT = Path(os.environ.get("SONGCUT_PY", RUST_ROOT.parent / "songcut")).resolve()
FFMPEG = os.environ.get("SONGCUT_FFMPEG") or shutil.which("ffmpeg")
EXE = RUST_ROOT / "target" / "release" / ("songcut.exe" if os.name == "nt" else "songcut")

LYRICS = [
    {"time": "00:00.00", "text": "第一句歌词 Export", "translation": "first line"},
    {"time": "00:00.60", "text": "第二句歌词，比较长的一句用来换行看看效果", "translation": "second line"},
    {"time": "00:01.40", "text": "第三句歌词", "translation": ""},
]


def free_port() -> int:
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        return sock.getsockname()[1]


def cover_uri(size: int = 300) -> str:
    image = Image.new("RGB", (size, size), "#d02c20")
    ImageDraw.Draw(image).rectangle((0, 0, size // 2 - 10, size // 2 - 10), fill="#233d91")
    stream = io.BytesIO()
    image.save(stream, "PNG")
    return "data:image/png;base64," + base64.b64encode(stream.getvalue()).decode()


def jpeg_uri() -> str:
    stream = io.BytesIO()
    Image.new("RGB", (64, 36), "#406080").save(stream, "JPEG")
    return "data:image/jpeg;base64," + base64.b64encode(stream.getvalue()).decode()


def make_media(folder: Path, name: str, *, video: bool, duration: float, size: str = "320x180") -> Path:
    target = folder / name
    inputs = ["-f", "lavfi", "-i", f"testsrc2=size={size}:rate=30:duration={duration}"] if video else []
    inputs += ["-f", "lavfi", "-i", f"sine=frequency=440:duration={duration}"]
    codecs = (["-c:v", "libx264", "-pix_fmt", "yuv420p"] if video else []) + ["-c:a", "aac"]
    subprocess.run([FFMPEG, "-v", "error", "-y", *inputs, *codecs, str(target)], check=True)
    return target


def make_background(folder: Path, duration: float) -> Path:
    target = folder / "background.mp4"
    subprocess.run([FFMPEG, "-v", "error", "-y", "-f", "lavfi", "-i",
                    f"testsrc=size=640x360:rate=25:duration={duration}", "-c:v", "libx264", "-pix_fmt", "yuv420p",
                    str(target)], check=True)
    return target


def request(base: str, method: str, path: str, body: bytes | None = None, json_body=None, timeout=600):
    headers = {}
    if json_body is not None:
        body = json.dumps(json_body, ensure_ascii=False).encode()
        headers["Content-Type"] = "application/json"
    req = urllib.request.Request(base + path, data=body, method=method, headers=headers)
    try:
        with urllib.request.urlopen(req, timeout=timeout) as response:
            return response.status, response.read(), response.headers
    except urllib.error.HTTPError as exc:
        return exc.code, exc.read(), exc.headers


def wait_up(base: str, process: subprocess.Popen) -> None:
    for _ in range(300):
        if process.poll() is not None:
            raise RuntimeError(f"server exited with {process.returncode}")
        try:
            if request(base, "GET", "/api/status", timeout=2)[0] == 200:
                return
        except OSError:
            pass
        time.sleep(0.1)
    raise RuntimeError("server did not start")


def export(base: str, case: dict, media: Path, background: Path | None) -> tuple[bytes, dict]:
    status, body, _ = request(base, "POST", "/api/exports", json_body=case["request"])
    assert status == 200, body.decode()
    job = json.loads(body)["id"]
    if background:
        status, body, _ = request(base, "POST", f"/api/exports/{job}/background", body=background.read_bytes())
        assert status == 200, body.decode()
    status, body, _ = request(base, "POST", f"/api/exports/{job}/media", body=media.read_bytes())
    assert status == 200, body.decode()
    status, body, _ = request(base, "POST", f"/api/exports/{job}/finish", body=b"")
    assert status == 200, body.decode()
    states = []
    while True:
        status, body, _ = request(base, "GET", f"/api/exports/{job}/status")
        info = json.loads(body)
        states.append(info["state"])
        if info["state"] in ("done", "error", "cancelled"):
            break
        time.sleep(0.2)
    if info["state"] != "done":
        raise RuntimeError(f"export failed: {info}")
    status, data, headers = request(base, "GET", f"/api/exports/{job}/download")
    assert status == 200
    # The job disappears once delivered (Python removes it just after the last byte went out).
    for _ in range(50):
        gone = request(base, "GET", f"/api/exports/{job}/status")[0]
        if gone == 404:
            break
        time.sleep(0.05)
    return data, {"progress": info["progress"], "disposition": headers.get("Content-Disposition"), "after": gone}


def api_checks(base: str, media: Path) -> list:
    """Error paths and the cancel flow: status codes and messages must match."""
    results = []
    project = {"theme": "flow-player", "lyrics": LYRICS}
    bodies = [
        {"duration": 0, "project": project}, {"duration": "x", "project": project}, {"duration": 5},
        {"duration": 5, "project": []}, {"duration": 5, "project": {"theme": "paper"}},
        {"duration": 5, "project": {"theme": "flow-player", "lyrics": "x"}},
        {"duration": 5, "project": {"theme": "flow-player", "lyrics": [{"time": "1:2:3:4"}]}},
        {"duration": 5, "project": project, "useVideo": True},
        {"duration": 5, "project": project, "useVideo": True, "placement": {"dx": 0, "dy": 0, "dw": 10, "dh": 700}},
        {"duration": 5, "project": project, "embedCover": "data:image/png;base64,AAAA"},
        {"duration": 5, "project": project, "embedCover": "data:image/jpeg;base64,@@@"},
        {"duration": 5, "project": project, "embedCover": "data:image/jpeg;base64,AAAA"},
        [1, 2],
    ]
    for body in bodies:
        status, data, _ = request(base, "POST", "/api/exports", json_body=body)
        results.append((status, json.loads(data).get("error")))
    results.append(request(base, "GET", "/api/exports/nope/status")[:2])
    results.append(request(base, "POST", "/api/exports/nope/cancel", body=b"")[:2])
    status, data, _ = request(base, "POST", "/api/exports", json_body={"duration": 1, "project": {"theme": "hydrogen-player"}})
    job = json.loads(data)["id"]
    results.append(request(base, "POST", f"/api/exports/{job}/background", body=b"x")[:2])
    results.append(request(base, "POST", f"/api/exports/{job}/finish", body=b"")[:2])
    results.append(request(base, "GET", f"/api/exports/{job}/download")[:2])
    results.append(request(base, "GET", f"/api/exports/{job}/what")[:2])
    results.append(request(base, "POST", f"/api/exports/{job}/what", body=b"")[:2])
    results.append(request(base, "POST", f"/api/exports/{job}/media", body=media.read_bytes())[:2])
    results.append(request(base, "POST", f"/api/exports/{job}/cancel", body=b"")[:2])
    results.append(request(base, "GET", f"/api/exports/{job}/status")[:2])
    results.append(request(base, "POST", f"/api/exports/{job}/finish", body=b"")[:2])
    status, data, _ = request(base, "POST", "/api/exports", json_body={"duration": 1, "useVideo": True,
        "placement": {"dx": 0, "dy": 0, "dw": 643, "dh": 643}, "project": {"theme": "flow-player"}})
    job = json.loads(data)["id"]
    results.append(request(base, "POST", f"/api/exports/{job}/media", body=media.read_bytes())[:2])
    results.append(request(base, "POST", f"/api/exports/{job}/finish", body=b"")[:2])
    results.append(request(base, "GET", f"/api/exports/{job}/status")[:2])
    return [(status, json.loads(data) if isinstance(data, bytes) and data[:1] == b"{" else data)
            if not isinstance(data, (str, type(None))) else (status, data) for status, data in results]


def frames(video: Path, moments: list[float]) -> list[Image.Image]:
    found = []
    for seconds in moments:
        result = subprocess.run([FFMPEG, "-v", "error", "-ss", f"{seconds:.3f}", "-i", str(video), "-frames:v", "1",
                                 "-f", "image2pipe", "-vcodec", "png", "pipe:1"], capture_output=True, check=True)
        found.append(Image.open(io.BytesIO(result.stdout)).convert("RGB"))
    return found


def cases(duration: float) -> list[dict]:
    themes = ["flow-player", "vinyl-player", "hydrogen-player", "center-record", "immersive-lyrics", "turntable-player"]
    found = []
    for theme in themes:
        project = {"theme": theme, "title": "导出对比", "artist": "歌手 Artist", "album": "专辑",
                   "lyrics": LYRICS, "cover": cover_uri(), "lyricStyle": "scroll"}
        found.append({"name": theme, "media": "audio", "request": {
            "duration": duration, "filename": f"对比-{theme}", "useVideo": False, "project": project}})
    # Video source (the cover follows the video) and a dynamic background with adaptive colours.
    project = {"theme": "flow-player", "title": "视频素材", "artist": "Artist", "lyrics": LYRICS}
    found.append({"name": "flow-video", "media": "video", "request": {
        "duration": duration, "filename": "视频", "useVideo": True, "embedCover": jpeg_uri(),
        "placement": {"dx": -100, "dy": 0, "dw": 1143, "dh": 643}, "project": project}})
    project = {"theme": "vinyl-player", "title": "动态背景", "lyrics": LYRICS, "cover": cover_uri(),
               "flowBackgroundBlur": 8}
    found.append({"name": "vinyl-background", "media": "audio", "background": True, "request": {
        "duration": duration, "filename": "背景", "useVideo": False, "project": project}})
    project = {"theme": "immersive-lyrics", "title": "沉浸视频", "lyrics": LYRICS}
    found.append({"name": "immersive-video", "media": "video", "request": {
        "duration": duration, "filename": "沉浸", "useVideo": True,
        "placement": {"dx": 0, "dy": -50, "dw": 1143, "dh": 643}, "project": project}})
    project = {"theme": "immersive-lyrics", "title": "十位色深", "lyrics": LYRICS, "cover": cover_uri(),
               "immersive10bit": True}
    found.append({"name": "immersive-10bit", "media": "audio", "request": {
        "duration": duration, "filename": "十位", "useVideo": False, "project": project}})
    return found


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--keep", type=Path, help="write the MP4s and differing frames here")
    parser.add_argument("--only", help="comma-separated case names")
    parser.add_argument("--duration", type=float, default=2.0)
    args = parser.parse_args()
    if not FFMPEG:
        print("FFmpeg not found")
        return 2
    if not EXE.is_file():
        print(f"build first: cargo build --release -p songcut-studio ({EXE})")
        return 2
    py_port, rs_port = free_port(), free_port()
    # The phase 1 filter graph (byte-identical to 存档1); phase2_compare.py checks songcut's own
    # frames against it.
    env = {**os.environ, "SONGCUT_WEB": str(RUST_ROOT / "web"), "SONGCUT_RENDERER": "ffmpeg",
           "SONGCUT_LEGACY": "1"}
    servers = [
        subprocess.Popen([sys.executable, "-c", "import sys; from studio.server import main; main(sys.argv[1:])", "--port", str(py_port)], cwd=PY_ROOT,
                         stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL),
        subprocess.Popen([str(EXE), "--port", str(rs_port), "--no-browser"], env=env,
                         stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL),
    ]
    failures = 0
    try:
        bases = {"python": f"http://127.0.0.1:{py_port}", "rust": f"http://127.0.0.1:{rs_port}"}
        for name, process in zip(bases, servers):
            wait_up(bases[name], process)
        with tempfile.TemporaryDirectory() as temp:
            temp = Path(temp)
            media = {"audio": make_media(temp, "song.m4a", video=False, duration=args.duration),
                     "video": make_media(temp, "song.mp4", video=True, duration=args.duration)}
            background = make_background(temp, args.duration)
            checks = {name: api_checks(base, media["audio"]) for name, base in bases.items()}
            for index, (a, b) in enumerate(zip(checks["python"], checks["rust"])):
                if a != b:
                    failures += 1
                    print(f"BAD api check {index}: python {a} rust {b}")
            print(f"api checks: {len(checks['rust'])} compared")
            moments = [0.1, 0.72, args.duration - 0.3]
            selected = cases(args.duration)
            if args.only:
                selected = [case for case in selected if case["name"] in args.only.split(",")]
            for case in selected:
                outputs, infos = {}, {}
                for name, base in bases.items():
                    started = time.monotonic()
                    data, info = export(base, case, media[case["media"]], background if case.get("background") else None)
                    info["seconds"] = round(time.monotonic() - started, 2)
                    outputs[name] = temp / f"{case['name']}-{name}.mp4"
                    outputs[name].write_bytes(data)
                    infos[name] = info
                same_meta = all(infos["python"][key] == infos["rust"][key] for key in ("progress", "disposition", "after"))
                worst = 0
                for index, (a, b) in enumerate(zip(frames(outputs["python"], moments), frames(outputs["rust"], moments))):
                    if a.size != b.size:
                        worst = 255
                        continue
                    extrema = ImageChops.difference(a, b).getextrema()
                    diff = max(high for _, high in extrema)
                    worst = max(worst, diff)
                    if diff:
                        changed = ImageChops.difference(a, b).convert("L").point(lambda v: 255 if v > 8 else 0)
                        print(f"    frame {index} at {moments[index]}s: differs in {changed.getbbox()}")
                    if diff and args.keep:
                        args.keep.mkdir(parents=True, exist_ok=True)
                        a.save(args.keep / f"{case['name']}-{index}-python.png")
                        b.save(args.keep / f"{case['name']}-{index}-rust.png")
                identical = outputs["python"].read_bytes() == outputs["rust"].read_bytes()
                ok = worst == 0 and same_meta
                failures += not ok
                print(f"{'OK ' if ok else 'BAD'} {case['name']:18} max diff {worst:3}  mp4 identical {identical}  "
                      f"python {infos['python']['seconds']}s rust {infos['rust']['seconds']}s"
                      + ("" if same_meta else f"  meta {infos}"))
                if args.keep:
                    args.keep.mkdir(parents=True, exist_ok=True)
                    for path in outputs.values():
                        shutil.copy(path, args.keep / path.name)
    finally:
        for process in servers:
            process.terminate()
            process.wait(timeout=10)
    print("all exports match" if not failures else f"{failures} case(s) differ")
    return 1 if failures else 0


if __name__ == "__main__":
    sys.exit(main())
