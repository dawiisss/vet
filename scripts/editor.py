"""X11 multi-window editor and transfer smoke tests on a disposable display."""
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
out = Path(tempfile.mkdtemp(prefix="m2-", dir="target")).resolve()
print(out, flush=True)
home = out / "home"
home.mkdir()
notes = home / "notes.rs"
notes.write_text(
    'pub fn greet(name: &str) -> String {\n    format!("hello, {name}")\n}\n'
)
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
        time.sleep(0.03)
    raise RuntimeError("timeout waiting for condition")


def frame(win, name):
    time.sleep(0.35)
    x("windowmove", win, 0, 0)
    time.sleep(0.15)
    image = ImageGrab.grab((0, 0, 1000, 700), xdisplay=display)
    image.save(out / f"{name}.png")
    return image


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
    time.sleep(0.4)
    initial_shells = (home / "shells").read_text().split()
    assert len(initial_shells) == 1, f"expected 1 shell, got {initial_shells}"
    shell_pid = initial_shells[0]
    frame(w1, "split")

    # 1. Edit, undo, redo in the native editor beside the live terminal.
    x("type", "--delay", "12", "--", "// Pending edit")
    x("key", "Return")
    time.sleep(0.2)
    x("key", "ctrl+z")
    time.sleep(0.15)
    x("key", "ctrl+z")
    time.sleep(0.15)
    x("key", "ctrl+y")
    time.sleep(0.15)
    x("key", "ctrl+y")
    time.sleep(0.2)
    frame(w1, "dirty")
    assert "Pending edit" not in notes.read_text(), "file must stay untouched before save"

    # 2. Staged transfer -> cancel safely -> verify source window & live shell intact.
    x("key", "ctrl+alt+d")
    w_staged = until(lambda: [w for w in windows(proc.pid) if w != w1])[0]
    x("windowmove", w_staged, 40, 40)
    x("windowfocus", w_staged)
    time.sleep(0.35)
    ImageGrab.grab((40, 40, 1040, 740), xdisplay=display).save(out / "staged.png")
    x("key", "Escape")
    until(lambda: windows(proc.pid) == [w1])
    x("windowfocus", w1)
    time.sleep(0.2)
    assert len((home / "shells").read_text().split()) == 1, "cancelled transfer spawned a new shell"
    assert "Pending edit" not in notes.read_text(), "cancelled transfer wrote disk"
    print("cancelled transfer ok", flush=True)

    # 3. Live detach of BOTH unsaved document and live shell into a new window.
    x("key", "ctrl+shift+m")
    w2 = until(lambda: [w for w in windows(proc.pid) if w != w1] or None)[0]
    until(lambda: windows(proc.pid) == [w2])
    x("windowmove", w2, 0, 0)
    x("windowfocus", w2)
    time.sleep(0.4)
    frame(w2, "detached")
    assert "Pending edit" not in notes.read_text(), "detach must not auto-save"

    # 4. Save in destination window and verify content on disk.
    x("key", "ctrl+s")
    until(lambda: "Pending edit" in notes.read_text())
    saved_text = notes.read_text()
    assert saved_text.startswith("// Pending edit\npub fn greet("), repr(saved_text)
    print("detached save ok", flush=True)

    # 5. Cycle focus to the transferred terminal and verify SAME shell PID is alive!
    x("key", "alt+Right")
    time.sleep(0.25)
    x("type", "--delay", "10", "--", "echo $$ > alive")
    x("key", "Return")
    until(lambda: (home / "alive").exists())
    alive_pid = (home / "alive").read_text().strip()
    assert alive_pid == shell_pid, f"expected original shell {shell_pid}, got {alive_pid}"
    assert len((home / "shells").read_text().split()) == 1, "transfer must not respawn shell"
    print("live shell continuity ok, pid =", alive_pid, flush=True)

    # 6. Dirty-close guard: edit again, request close, verify blocked, cancel, then discard.
    x("key", "alt+Right")
    time.sleep(0.2)
    x("type", "--delay", "10", "--", "// unsaved guard ")
    time.sleep(0.2)
    x("key", "ctrl+shift+w")
    time.sleep(0.3)
    assert proc.poll() is None, "dirty close should block exit"
    frame(w2, "dirty-close")
    x("key", "Escape")
    time.sleep(0.2)
    assert proc.poll() is None
    x("key", "ctrl+shift+w")
    time.sleep(0.25)
    x("key", "d")
    proc.wait(timeout=5)
    assert "unsaved guard" not in notes.read_text()
    until(lambda: not psutil.pid_exists(int(shell_pid)))
    print("dirty-close guard and cleanup ok", flush=True)
finally:
    if proc.poll() is None:
        proc.terminate()
        proc.wait(timeout=5)
