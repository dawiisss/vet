"""X11 smoke tests: Command Palette, right-arrow completion, Quick Open, custom keybindings."""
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
out = Path(tempfile.mkdtemp(prefix="m3-palette-", dir="target")).resolve()
print(out, flush=True)
home = out / "home"
home.mkdir()
(home / "src").mkdir()
notes = home / "src/notes.rs"
notes.write_text('pub fn palette_ok() -> bool {\n    true\n}\n')
(home / "README.md").write_text("# Demo project\n")
(home / ".bashrc").write_text(
    r"""
PROMPT_COMMAND=''
PS1='\[\e[48;2;43;187;111m\e[30m\] vet \[\e[0m\] $ '
printf '\033]2;Bash\007'
echo $$ >> shells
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
cfg = home / ".config/vet/config.json5"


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


def until(check, limit=8):
    start = time.monotonic()
    while time.monotonic() - start < limit:
        val = check()
        if val:
            return val
        time.sleep(0.05)
    raise RuntimeError("timeout waiting for condition")


def term_bg_pixel():
    img = ImageGrab.grab((0, 0, 1000, 700), xdisplay=display)
    return img.getpixel((200, 300))


def frame(name):
    time.sleep(0.25)
    img = ImageGrab.grab((0, 0, 1000, 700), xdisplay=display)
    img.save(out / f"{name}.png")
    return img


with (out / "log").open("w") as log:
    proc = sp.Popen([exe], stdout=log, stderr=log, cwd=home, env=env)
try:
    until(lambda: (home / "shells").exists() or proc.poll() is not None)
    assert proc.poll() is None, (out / "log").read_text()[-800:]
    w1 = until(lambda: windows(proc.pid))[0]
    x("windowmove", w1, 0, 0)
    x("windowfocus", w1)
    time.sleep(0.35)
    until(lambda: term_bg_pixel() == (30, 30, 46))

    # 1. Command Palette (Ctrl+Shift+P), filter "Theme: GitHub L", right-arrow complete, run.
    x("key", "ctrl+shift+p")
    time.sleep(0.25)
    x("type", "--delay", "12", "--", "Theme: GitHub L")
    time.sleep(0.2)
    frame("palette-commands")
    x("key", "Right")
    time.sleep(0.15)
    x("key", "Return")
    until(lambda: term_bg_pixel() == (255, 255, 255))
    print("command palette + right-arrow completion ok", flush=True)

    # 2. Quick Open File (Ctrl+P), fuzzy find "notes", open in native editor, edit & save.
    x("key", "ctrl+p")
    time.sleep(0.35)
    x("type", "--delay", "12", "--", "notes")
    time.sleep(0.2)
    frame("palette-files")
    x("key", "Return")
    time.sleep(0.35)
    x("type", "--delay", "10", "--", "// via palette")
    x("key", "Return")
    x("key", "ctrl+s")
    until(lambda: "// via palette" in notes.read_text())
    print("fuzzy file open + editor save ok", flush=True)

    # 3. External hot reload of custom keybinding ("ctrl+shift+l": "tab:new") + Nord theme.
    cfg.parent.mkdir(parents=True, exist_ok=True)
    cfg.write_text(
        """{
  theme: 'nord',
  keybindings: {
    "ctrl+shift+l": "tab:new",
  },
}
"""
    )
    until(lambda: term_bg_pixel() == (46, 52, 64))
    x("key", "ctrl+shift+l")
    until(lambda: len((home / "shells").read_text().split()) == 2)
    pids = [int(p) for p in (home / "shells").read_text().split()]
    print("hot-reloaded custom keybinding ok, shells =", pids, flush=True)

    # 4. Clean exit and reap all shells.
    x("key", "ctrl+shift+w")
    proc.wait(timeout=5)
    for pid in pids:
        until(lambda p=pid: not psutil.pid_exists(p))
    print("cleanup ok", flush=True)
finally:
    if proc.poll() is None:
        proc.terminate()
        proc.wait(timeout=5)
