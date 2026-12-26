"""X11 smoke tests: Docker (unavailable + live containers), Listening Ports, and System Monitor panels."""
import os
from pathlib import Path
import subprocess as sp
import sys
import tempfile
import time

from PIL import ImageGrab
import psutil

display = os.environ["DISPLAY"]
assert display != os.environ.get("VET_PARENT_DISPLAY") and os.environ["XAUTHORITY"]
assert any(
    p.info["name"] == "Xvfb" and display in (p.info["cmdline"] or [])
    for p in psutil.process_iter(["name", "cmdline"])
)
backend = sys.argv[1] if len(sys.argv) > 1 else "tiny-skia"
out = Path(tempfile.mkdtemp(prefix="m7-platform-", dir="target")).resolve()
print(out, flush=True)

home = out / "home"
home.mkdir()
profile_dir = out / "profile"
profile_dir.mkdir(mode=0o700)
fake_bin = out / "bin"
fake_bin.mkdir()

# Provide a deterministic fake `docker` CLI on PATH for live container/image/logs verification.
fake_docker = fake_bin / "docker"
fake_docker.write_text(
    """#!/bin/sh
case "$1" in
  ps)
    printf 'a1b2c3d4e5f6\\tvet-api\\tnginx:1.27\\trunning\\tUp 3 hours\\t0.0.0.0:8080->80/tcp, [::]:8080->80/tcp\\t2026-12-18\\n'
    printf 'f6e5d4c3b2a1\\tvet-worker\\talpine:3.21\\texited\\tExited (0) 5m ago\\t\\t2026-12-17\\n'
    ;;
  images)
    printf 'img001\\tnginx\\t1.27\\t188MB\\t2 weeks ago\\n'
    printf 'img002\\talpine\\t3.21\\t7.8MB\\t1 month ago\\n'
    ;;
  logs)
    printf '[info] nginx listening on :80\\n[info] GET /health 200 OK\\n'
    ;;
  start|stop|restart|rm)
    exit 0
    ;;
  exec)
    exec /bin/bash
    ;;
  *)
    exit 0
    ;;
esac
"""
)
fake_docker.chmod(0o755)

(home / ".bashrc").write_text(
    r"""
PROMPT_COMMAND=''
PS1='\[\e[48;2;43;187;111m\e[30m\] vet \[\e[0m\] $ '
printf '\033]2;Bash\007'
echo $$ >> "$HOME/shells"
"""
)

env = dict(
    HOME=str(home),
    DISPLAY=display,
    XAUTHORITY=os.environ["XAUTHORITY"],
    PATH=f"{fake_bin}:{os.environ['PATH']}",
    LANG="C.UTF-8",
    SHELL="/bin/bash",
    XDG_RUNTIME_DIR=str(out),
    ICED_BACKEND=backend,
    VET_RENDERER_INFO="1",
)
exe = Path("target/release/vet").resolve()


def x(*args):
    return sp.check_output(["xdotool", *map(str, args)], text=True).strip()


def windows(pid):
    res = sp.run(
        ["xdotool", "search", "--onlyvisible", "--pid", str(pid)],
        text=True,
        capture_output=True,
    )
    if res.returncode != 0:
        return []
    return [line.strip() for line in res.stdout.splitlines() if line.strip()]


def until(check, limit=10):
    start = time.monotonic()
    while time.monotonic() - start < limit:
        val = check()
        if val:
            return val
        time.sleep(0.05)
    raise RuntimeError("timeout waiting for condition")


def frame(name):
    time.sleep(0.45)
    img = ImageGrab.grab((0, 0, 1000, 700), xdisplay=display)
    img.save(out / f"{name}.png")
    return img


def run_palette(query):
    x("key", "ctrl+shift+p")
    time.sleep(0.2)
    x("type", "--delay", "8", "--", query)
    time.sleep(0.15)
    x("key", "Return")
    time.sleep(0.35)


# Spawn a real disposable TCP listener so the Ports panel has a live process to show.
listener = sp.Popen(
    [
        "python3",
        "-c",
        "import socket, time; s=socket.socket(); s.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1); s.bind(('127.0.0.1', 0)); s.listen(1); print(s.getsockname()[1], flush=True); time.sleep(60)",
    ],
    stdin=sp.DEVNULL,
    stdout=sp.PIPE,
    stderr=sp.DEVNULL,
    text=True,
)
listen_port = int(listener.stdout.readline().strip())
print(f"disposable listener pid={listener.pid} port={listen_port}", flush=True)

proc = None
try:
    with (out / "log").open("w") as log:
        proc = sp.Popen(
            [exe, "--profile", str(profile_dir), "--cwd", str(home)],
            stdout=log,
            stderr=log,
            cwd=home,
            env=env,
        )
    until(lambda: (home / "shells").exists() or proc.poll() is not None)
    assert proc.poll() is None, (out / "log").read_text()[-800:]
    w1 = until(lambda: windows(proc.pid))[0]
    x("windowmove", w1, 0, 0)
    x("windowfocus", w1)
    time.sleep(0.35)

    # 1. Open Docker panel -> shows running vet-api (:8080, Exec/Logs/Restart/Stop) & exited vet-worker (Start/Logs/Rm).
    run_palette("Show Docker Panel")
    time.sleep(0.4)
    frame("docker-panel")
    print("docker panel captured", flush=True)

    # 2. Open Listening Ports panel -> shows disposable TCP listener with port, PID, Open & Stop.
    run_palette("Show Listening Ports Panel")
    time.sleep(0.4)
    frame("ports-panel")
    print("ports panel captured", flush=True)

    # 3. Open System Monitor panel -> waits >1s for live 1s polling tick -> captures CPU/Memory/I/O/Sensors/Disks.
    run_palette("Show System Monitor Panel")
    time.sleep(1.25)
    frame("system-panel")
    print("system panel captured", flush=True)

    # 4. Clean exit and reap shells.
    pids = [int(p) for p in (home / "shells").read_text().split()]
    x("key", "ctrl+shift+w")
    proc.wait(timeout=6)
    for pid in pids:
        until(lambda p=pid: not psutil.pid_exists(p))
    print("cleanup ok", flush=True)
finally:
    if proc is not None and proc.poll() is None:
        proc.terminate()
        proc.wait(timeout=5)
    if listener.poll() is None:
        listener.terminate()
        listener.wait(timeout=3)
