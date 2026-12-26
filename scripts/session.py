"""X11 smoke tests: session restore, named workspaces, and recovery banner retry."""
import json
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
out = Path(tempfile.mkdtemp(prefix="m4-session-", dir="target")).resolve()
print(out, flush=True)
home = out / "home"
home.mkdir()
notes = home / "notes.rs"
notes.write_text('pub fn session_demo() -> &\'static str {\n    "saved across restarts"\n}\n')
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
data_dir = home / ".local" / "share" / "vet"
session_file = data_dir / "session.json"
workspaces_file = data_dir / "workspaces.json"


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


def shell_pids():
    p = home / "shells"
    if not p.exists():
        return []
    return [int(line) for line in p.read_text().split() if line.strip()]


def launch_and_focus(log_name, expected_shells_after):
    log_file = (out / log_name).open("w")
    proc = sp.Popen([exe], stdout=log_file, stderr=log_file, cwd=home, env=env)
    until(lambda: len(shell_pids()) >= expected_shells_after or proc.poll() is not None)
    assert proc.poll() is None, (out / log_name).read_text()[-800:]
    w1 = until(lambda: windows(proc.pid))[0]
    x("windowmove", w1, 0, 0)
    x("windowfocus", w1)
    time.sleep(0.35)
    return proc, log_file, w1


def close_and_reap(proc, log_file):
    pids = shell_pids()
    x("key", "ctrl+shift+w")
    proc.wait(timeout=6)
    log_file.close()
    for pid in pids:
        until(lambda p=pid: not psutil.pid_exists(p))


# Run 1: Build 2 tabs + split editor notes.rs, save named workspace "dev", and exit cleanly.
proc, lf, _ = launch_and_focus("run1.log", 1)
try:
    x("key", "ctrl+o")
    time.sleep(0.2)
    x("type", "--delay", "10", "--", "notes.rs")
    x("key", "Return")
    time.sleep(0.3)

    x("key", "ctrl+shift+t")
    until(lambda: len(shell_pids()) == 2)
    time.sleep(0.25)

    # Focus Tab 1 so editor + terminal split is active when saved.
    x("key", "ctrl+1")
    time.sleep(0.25)

    # Save named workspace "dev" via Command Palette.
    x("key", "ctrl+shift+p")
    time.sleep(0.2)
    x("type", "--delay", "10", "--", "Save Named Workspace")
    x("key", "Return")
    time.sleep(0.2)
    x("type", "--delay", "10", "--", "dev")
    x("key", "Return")
    until(lambda: workspaces_file.exists() and '"dev"' in workspaces_file.read_text())
    print("run1 saved named workspace dev", flush=True)

    close_and_reap(proc, lf)
finally:
    if proc.poll() is None:
        proc.terminate()
        proc.wait(timeout=5)

assert session_file.exists(), "session.json not written on clean exit"
snap1 = json.loads(session_file.read_text())
assert snap1["schemaVersion"] == 1 and len(snap1["tabs"]) == 2, snap1
print("run1 session.json verified", flush=True)

# Run 2: Relaunch in the same profile and verify automatic session restore (2 tabs + split editor).
before_run2 = len(shell_pids())
proc, lf, _ = launch_and_focus("run2.log", before_run2 + 2)
try:
    frame("restored-session")
    # Editor in Tab 1 is restored and focused — edit and save to prove live editor state.
    x("type", "--delay", "10", "--", "// restored ")
    x("key", "ctrl+s")
    until(lambda: "// restored " in notes.read_text())
    print("run2 automatic session restore + live editor verified", flush=True)
    close_and_reap(proc, lf)
finally:
    if proc.poll() is None:
        proc.terminate()
        proc.wait(timeout=5)

# Run 3: Break Tab 2's cwd in session.json -> verify recovery banner + paused autosave -> repair -> Retry!
broken = json.loads(session_file.read_text())
missing_dir = home / "missing-worktree"
broken["tabs"][1]["root"]["cwd"] = str(missing_dir)
broken_text = json.dumps(broken, indent=2) + "\n"
session_file.write_text(broken_text)

before_run3 = len(shell_pids())
proc, lf, _ = launch_and_focus("run3.log", before_run3 + 1)
try:
    frame("recovery-banner")
    # Verify autosave is paused: open a tab, then confirm session.json on disk is untouched!
    x("key", "ctrl+shift+t")
    until(lambda: len(shell_pids()) >= before_run3 + 2)
    time.sleep(0.3)
    assert session_file.read_text() == broken_text, "autosave overwrote failed session.json!"
    print("run3 recovery banner + paused autosave verified", flush=True)

    # Create the missing directory and trigger Retry Session Recovery via Command Palette!
    missing_dir.mkdir()
    before_retry = len(shell_pids())
    x("key", "ctrl+shift+p")
    time.sleep(0.2)
    x("type", "--delay", "10", "--", "Retry Session Recovery")
    x("key", "Return")
    until(lambda: len(shell_pids()) >= before_retry + 2)
    frame("recovery-restored")
    print("run3 retry recovery verified", flush=True)

    close_and_reap(proc, lf)
finally:
    if proc.poll() is None:
        proc.terminate()
        proc.wait(timeout=5)

print("cleanup ok", flush=True)
