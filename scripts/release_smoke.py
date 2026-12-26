"""X11 smoke tests: About & Preview Updates overlay, update check, and clean shutdown."""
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
out = Path(tempfile.mkdtemp(prefix="m8-release-", dir="target")).resolve()
print(out, flush=True)

home = out / "home"
home.mkdir()
profile_dir = out / "profile"
profile_dir.mkdir(mode=0o700)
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
    PATH=os.environ["PATH"],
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
    time.sleep(0.4)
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

    # 1. Trigger Check for Preview Updates via Command Palette -> opens About & Updates overlay!
    run_palette("Check for Preview Updates")
    frame("about-updates")
    print("about & updates overlay captured", flush=True)

    # 2. Escape closes overlay cleanly.
    x("key", "Escape")
    time.sleep(0.25)

    # 3. Clean exit and reap shell.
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
