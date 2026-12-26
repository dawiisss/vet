"""X11 smoke tests: tabs, recursive splits, drag-resize, extract, hibernation."""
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
out = Path(tempfile.mkdtemp(prefix="m3-", dir="target")).resolve()
print(out, flush=True)
home = out / "home"
home.mkdir()
notes = home / "notes.rs"
notes.write_text('pub fn status() -> &\'static str {\n    "ok"\n}\n')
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
        [exe, "--max-active-terminals", "1", "--edit", str(notes)],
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

    # 1. Nested vertical split under the right-hand editor pane -> 3-pane mixed tree.
    x("key", "ctrl+shift+k")
    until(lambda: len((home / "shells").read_text().split()) == 2)
    pids = [int(p) for p in (home / "shells").read_text().split()]
    time.sleep(0.3)
    frame(w1, "nested-splits")
    print("nested splits ok, shells =", pids, flush=True)

    # 2. Drag the horizontal root divider (x ~ 500) to the right (x = 650), then double-click reset.
    x("mousemove", 500, 250)
    x("mousedown", "1")
    x("mousemove", 650, 250)
    x("mouseup", "1")
    time.sleep(0.25)
    frame(w1, "resized")
    x("mousemove", 650, 250)
    x("click", "--repeat", "2", "--delay", "80", "1")
    time.sleep(0.25)
    print("divider drag and reset ok", flush=True)

    # 3. Extract the active bottom-right terminal pane into its own tab (preserves PID).
    x("key", "ctrl+shift+x")
    time.sleep(0.35)
    assert len((home / "shells").read_text().split()) == 2, "extract must not respawn shell"
    frame(w1, "extracted-tab")
    print("extract pane to tab ok", flush=True)

    # 4. Open Tab 3 -> with --max-active-terminals 1, background tabs hibernate while keeping live PIDs.
    x("key", "ctrl+shift+t")
    until(lambda: len((home / "shells").read_text().split()) == 3)
    pids = [int(p) for p in (home / "shells").read_text().split()]
    time.sleep(0.35)
    for pid in pids:
        assert psutil.pid_exists(pid), f"hibernated shell {pid} exited unexpectedly"
    frame(w1, "tabs-hibernated")
    print("tabs and hibernation ok, live shells =", pids, flush=True)

    # 5. Switch back to Tab 1 (Ctrl+1), verify restored shell in Tab 1 still responds with original PID.
    x("key", "ctrl+1")
    time.sleep(0.3)
    # Focus left terminal pane in Tab 1 (click inside left pane) and write its PID.
    x("mousemove", 120, 140)
    x("click", "1")
    time.sleep(0.2)
    x("type", "--delay", "10", "--", "echo $$ > restored")
    x("key", "Return")
    until(lambda: (home / "restored").exists())
    restored_pid = int((home / "restored").read_text().strip())
    assert restored_pid == pids[0], f"expected tab 1 shell {pids[0]}, got {restored_pid}"
    print("restore from hibernation ok, pid =", restored_pid, flush=True)

    # 6. Reorder Tab 1 right (Ctrl+Shift+Page_Down) and detach active tab into a second window (Ctrl+Alt+t).
    x("key", "ctrl+shift+Page_Down")
    time.sleep(0.2)
    x("key", "ctrl+alt+t")
    w2 = until(lambda: [w for w in windows(proc.pid) if w != w1] or None)[0]
    time.sleep(0.35)
    assert len(windows(proc.pid)) == 2, "expected 2 windows after tab detach"
    assert len((home / "shells").read_text().split()) == 3, "tab detach must not respawn shells"
    print("reorder and whole-tab detach ok", flush=True)

    # 6b. Detaching again from the single-tab detached window must NOT spawn a 3rd window;
    #     reattaching (Ctrl+Alt+R) returns the tab to w1 and closes w2 without respawning shells!
    x("windowfocus", w2)
    time.sleep(0.2)
    x("key", "ctrl+alt+t")
    time.sleep(0.35)
    assert len(windows(proc.pid)) == 2, "must not infinitely detach a single-tab window"
    x("key", "ctrl+alt+r")
    until(lambda: windows(proc.pid) == [w1])
    assert len((home / "shells").read_text().split()) == 3, "reattach must not respawn shells"
    print("detach guard + reattach ok", flush=True)

    # 7. Close main window cleanly and confirm all 3 shell PIDs are reaped.
    x("windowfocus", w1)
    time.sleep(0.15)
    x("key", "ctrl+shift+w")
    proc.wait(timeout=5)
    for pid in pids:
        until(lambda p=pid: not psutil.pid_exists(p))
    print("cleanup ok", flush=True)
finally:
    if proc.poll() is None:
        proc.terminate()
        proc.wait(timeout=5)
