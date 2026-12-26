"""X11 smoke tests: Settings UI, light/dark/custom themes, JSON5 hot reload."""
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
out = Path(tempfile.mkdtemp(prefix="m3-themes-", dir="target")).resolve()
print(out, flush=True)
home = out / "home"
home.mkdir()
notes = home / "notes.rs"
notes.write_text('pub fn theme_check() -> &\'static str {\n    "live"\n}\n')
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
    # Sample empty terminal area on the left pane (x=200, y=300)
    img = ImageGrab.grab((0, 0, 1000, 700), xdisplay=display)
    return img.getpixel((200, 300))


def frame(name):
    time.sleep(0.25)
    img = ImageGrab.grab((0, 0, 1000, 700), xdisplay=display)
    img.save(out / f"{name}.png")
    return img


with (out / "log").open("w") as log:
    proc = sp.Popen(
        [exe, "--edit", str(notes)],
        stdout=log,
        stderr=log,
        cwd=home,
        env=env,
    )
try:
    until(lambda: (home / "shells").exists() or proc.poll() is not None)
    assert proc.poll() is None, (out / "log").read_text()[-800:]
    w1 = until(lambda: windows(proc.pid))[0]
    x("windowmove", w1, 0, 0)
    x("windowfocus", w1)
    time.sleep(0.35)

    # Default Catppuccin Mocha background (#1e1e2e -> 30, 30, 46)
    until(lambda: term_bg_pixel() == (30, 30, 46))
    print("default dark theme ok", flush=True)

    # 1. Open Settings overlay (Ctrl+,) showing all 20 built-in palettes, then Escape back.
    x("key", "ctrl+comma")
    time.sleep(0.35)
    frame("settings-themes")
    x("key", "Escape")
    time.sleep(0.3)
    assert term_bg_pixel() == (30, 30, 46), "Escape must close Settings back to workspace"
    print("settings modal open/escape ok", flush=True)

    # 2. Hot reload to GitHub Light (#ffffff -> 255, 255, 255) via external JSON5 write.
    cfg.parent.mkdir(parents=True, exist_ok=True)
    cfg.write_text("// External JSON5 edit\n{\n  theme: 'github-light',\n  fontSize: 15,\n}\n")
    until(lambda: term_bg_pixel() == (255, 255, 255))
    frame("theme-light")
    print("hot reload light theme ok", flush=True)

    # 3. Write invalid JSON5 -> last good config (github-light) MUST stay active!
    cfg.write_text("{ theme: 'nord', broken: [1, 2, }\n")
    time.sleep(0.6)
    assert term_bg_pixel() == (255, 255, 255), f"invalid JSON5 broke active theme: {term_bg_pixel()}"
    print("invalid json5 fallback ok", flush=True)

    # 4. Atomic replacement with a custom theme (#141b1e -> 20, 27, 30).
    tmp = cfg.with_suffix(".json5.atomic")
    tmp.write_text(
        """{
  theme: 'evernight',
  customThemes: {
    evernight: {
      background: '#141b1e',
      foreground: '#dadada',
      accent: '#ff9900',
      cursor: '#ff9900',
      cursorAccent: '#141b1e',
      selection: '#2d3b41',
      black: '#232a2d',
      red: '#e57474',
      green: '#8ccf7e',
      yellow: '#e5c76b',
      blue: '#67b0e8',
      magenta: '#c47fd5',
      cyan: '#6cbfbf',
      white: '#b3b9b8',
      brightBlack: '#3d484d',
      brightRed: '#ef7e7e',
      brightGreen: '#96d988',
      brightYellow: '#f4d67a',
      brightBlue: '#71baf2',
      brightMagenta: '#ce89df',
      brightCyan: '#67cbe7',
      brightWhite: '#bdc3c2',
    },
  },
}
"""
    )
    tmp.replace(cfg)
    until(lambda: term_bg_pixel() == (20, 27, 30))
    frame("theme-custom")
    print("atomic hot reload custom theme ok", flush=True)

    # 5. Clean exit and shell reaping.
    shell_pid = int((home / "shells").read_text().split()[0])
    x("key", "ctrl+shift+w")
    proc.wait(timeout=5)
    until(lambda: not psutil.pid_exists(shell_pid))
    print("cleanup ok", flush=True)
finally:
    if proc.poll() is None:
        proc.terminate()
        proc.wait(timeout=5)
