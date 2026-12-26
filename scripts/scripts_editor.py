"""X11 smoke tests: Scripts discovery, Tab completion, and native `e` / OSC 999."""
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
out = Path(tempfile.mkdtemp(prefix="m5-scripts-", dir="target")).resolve()
print(out, flush=True)
home = out / "home"
home.mkdir()
demo = home / "demo.rs"
demo.write_text("let configuration_val = 1;\nlet next = conf\n")
(home / "package.json").write_text(
    '{\n  "name": "demo",\n  "scripts": {\n    "dev": "vite",\n    "test:unit": "vitest run"\n  }\n}\n'
)
(home / "Makefile").write_text("build:\n\t@echo building\nclean:\n\t@echo clean\n")
(home / "compose.yml").write_text("services:\n  api:\n    image: alpine\n")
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
    time.sleep(0.35)
    img = ImageGrab.grab((0, 0, 1000, 700), xdisplay=display)
    img.save(out / f"{name}.png")
    return img


def run_palette(query):
    x("key", "ctrl+shift+p")
    time.sleep(0.2)
    x("type", "--delay", "10", "--", query)
    time.sleep(0.15)
    x("key", "Return")
    time.sleep(0.35)


with (out / "log").open("w") as log:
    proc = sp.Popen([exe], stdout=log, stderr=log, cwd=home, env=env)
try:
    until(lambda: (home / "shells").exists() or proc.poll() is not None)
    assert proc.poll() is None, (out / "log").read_text()[-800:]
    w1 = until(lambda: windows(proc.pid))[0]
    x("windowmove", w1, 0, 0)
    x("windowfocus", w1)
    time.sleep(0.35)

    # 1. Invoke native `e demo.rs:2:16` in terminal -> OSC 999 opens demo.rs at line 2 col 16!
    x("type", "--delay", "10", "--", "e demo.rs:2:16")
    x("key", "Return")
    time.sleep(0.45)

    # 2. Press Tab in focused editor -> accepts `iguration_val` completion before indent -> Ctrl+S!
    x("key", "Tab")
    time.sleep(0.2)
    x("key", "ctrl+s")
    until(lambda: "let next = configuration_val" in demo.read_text())
    print("e helper osc999 + tab completion + save ok", flush=True)

    # 3. Switch focus back to terminal and run `e .bashrc` -> must show confirmation banner, NOT auto-open!
    x("key", "alt+Right")
    time.sleep(0.2)
    x("type", "--delay", "10", "--", "e .bashrc")
    x("key", "Return")
    time.sleep(0.4)

    # 4. Open Project Scripts sidebar panel and capture both the confirmation banner and Scripts panel!
    run_palette("Show Project Scripts Panel")
    frame("scripts-and-osc-guard")
    print("scripts panel + sensitive osc999 guard captured", flush=True)

    # 5. Clean exit and reap shell.
    pids = [int(p) for p in (home / "shells").read_text().split()]
    x("key", "ctrl+shift+w")
    proc.wait(timeout=6)
    for pid in pids:
        until(lambda p=pid: not psutil.pid_exists(p))
    print("cleanup ok", flush=True)
finally:
    if proc.poll() is None:
        proc.terminate()
        proc.wait(timeout=5)
