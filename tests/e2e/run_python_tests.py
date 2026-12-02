"""Run the Python studio's end-to-end tests (存档1) against songcut (Rust).

The UI smoke test (tests/ui) drives the real page in headless Chrome and exports MP4s; the
preview/export parity test (tests/parity) compares the page's canvas with exported frames.
Both start `studio.server.SingleInstanceServer` and call `studio.export.render_job`; this
runner swaps those two for the Rust service before the tests are imported, so every request
and every exported frame comes from songcut. The tests themselves are used unchanged.

Run:  SONGCUT_PY=/path/to/python-studio python tests/e2e/run_python_tests.py [--baseline] [ui|parity ...]
      --baseline runs the same tests against the Python studio itself (to tell a songcut
      difference from one of the machine, e.g. Chrome's fonts in the preview).
Needs FFmpeg with libass, Playwright + Chrome/Chromium, Pillow 12.3.0 and a release build
(cargo build --release -p songcut-studio).
"""
from __future__ import annotations

import json
import os
import shutil
import socket
import subprocess
import sys
import time
import unittest
import urllib.error
import urllib.request
from pathlib import Path

RUST_ROOT = Path(__file__).resolve().parents[2]
PY_ROOT = Path(os.environ.get("SONGCUT_PY", RUST_ROOT.parent / "songcut")).resolve()
EXE = RUST_ROOT / "target" / "release" / ("songcut.exe" if os.name == "nt" else "songcut")
SUITES = {"ui": PY_ROOT / "tests" / "ui", "parity": PY_ROOT / "tests" / "parity"}

sys.path[:0] = [str(PY_ROOT), str(PY_ROOT / "tests" / "py"), str(PY_ROOT / "tests" / "parity")]


def free_port() -> int:
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        return sock.getsockname()[1]


def call(base: str, method: str, path: str, *, body: bytes | None = None, json_body=None, timeout: float = 600):
    if json_body is not None:
        body = json.dumps(json_body, ensure_ascii=False).encode()
    req = urllib.request.Request(base + path, data=body, method=method)
    try:
        with urllib.request.urlopen(req, timeout=timeout) as response:
            return response.status, response.read()
    except urllib.error.HTTPError as exc:
        return exc.code, exc.read()


class RustServer:
    """Stands in for studio.server.SingleInstanceServer: the same attributes the tests use."""

    def __init__(self, address, _handler=None):
        port = address[1] or free_port()
        self.server_address = ("127.0.0.1", port)
        self.server_port = port
        self.base = f"http://127.0.0.1:{port}"
        env = {**os.environ, "SONGCUT_WEB": str(RUST_ROOT / "web")}
        self.process = subprocess.Popen([str(EXE), "--port", str(port), "--no-browser"], env=env,
                                        stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        for _ in range(300):
            if self.process.poll() is not None:
                raise RuntimeError(f"songcut exited with {self.process.returncode}")
            try:
                if call(self.base, "GET", "/api/status", timeout=2)[0] == 200:
                    return
            except OSError:
                pass
            time.sleep(0.1)
        raise RuntimeError("songcut did not start")

    def serve_forever(self, poll_interval: float = 0.5) -> None:
        self.process.wait()

    def shutdown(self) -> None:
        if self.process.poll() is None:
            try:
                call(self.base, "POST", "/api/shutdown", body=b"", timeout=5)
                self.process.wait(timeout=10)
            except (OSError, subprocess.TimeoutExpired):
                self.process.kill()

    def server_close(self) -> None:
        self.shutdown()


_EXPORTER: RustServer | None = None


def rust_render_job(job: dict, ffmpeg: str, attach_process=None, clean_job_files=None) -> None:
    """studio.export.render_job, done by songcut through its HTTP API (output.mp4 in job['path'])."""
    global _EXPORTER
    if _EXPORTER is None:
        _EXPORTER = RustServer(("127.0.0.1", 0))
    base = _EXPORTER.base
    request = {"duration": job["duration"], "project": job["project"], "useVideo": bool(job.get("use_video")),
               "filename": "e2e"}
    if job.get("placement"):
        request["placement"] = job["placement"]
    try:
        status, body = call(base, "POST", "/api/exports", json_body=request)
        if status != 200:
            raise ValueError(json.loads(body)["error"])
        job_id = json.loads(body)["id"]
        uploads = [("background", job.get("background")), ("media", job.get("source"))]
        for action, path in uploads:
            if path:
                status, body = call(base, "POST", f"/api/exports/{job_id}/{action}", body=Path(path).read_bytes())
                if status != 200:
                    raise ValueError(json.loads(body)["error"])
        status, body = call(base, "POST", f"/api/exports/{job_id}/finish", body=b"")
        if status != 200:
            raise ValueError(json.loads(body)["error"])
        while True:
            info = json.loads(call(base, "GET", f"/api/exports/{job_id}/status")[1])
            job["progress"] = info["progress"]
            if info["state"] in ("done", "error", "cancelled"):
                break
            time.sleep(0.1)
        if info["state"] != "done":
            job["state"], job["error"] = info["state"], info["error"]
            return
        status, data = call(base, "GET", f"/api/exports/{job_id}/download")
        if status != 200:
            raise ValueError(json.loads(data)["error"])
        (Path(job["path"]) / "output.mp4").write_bytes(data)
        job["state"] = "done"
    except Exception as exc:  # reported like the Python render_job does
        job["state"], job["error"] = "error", "视频合成失败：" + str(exc)[-900:]


def main(argv: list[str]) -> int:
    baseline = "--baseline" in argv
    argv = [arg for arg in argv if arg != "--baseline"]
    if not baseline:
        if not EXE.is_file():
            print(f"build first: cargo build --release -p songcut-studio ({EXE})")
            return 2
        from studio import export, server
        server.SingleInstanceServer = RustServer
        export.render_job = rust_render_job
    names = argv or list(SUITES)
    suite = unittest.TestSuite()
    loader = unittest.TestLoader()
    for name in names:
        suite.addTests(loader.discover(str(SUITES[name]), top_level_dir=str(SUITES[name])))
    result = unittest.TextTestRunner(verbosity=2).run(suite)
    if _EXPORTER:
        _EXPORTER.shutdown()
    skipped = len(result.skipped)
    if skipped and os.environ.get("SONGCUT_E2E_REQUIRED"):
        print(f"{skipped} test(s) skipped but SONGCUT_E2E_REQUIRED is set")
        return 1
    return 0 if result.wasSuccessful() else 1


if __name__ == "__main__":
    shutil.which("ffmpeg") or print("warning: FFmpeg not on PATH")
    sys.exit(main(sys.argv[1:]))
