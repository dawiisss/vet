"""X11 smoke tests: SQLite FTS5 history, shell profiles, snippets, and clipboard panels."""
import json
import os
from pathlib import Path
import sqlite3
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
out = Path(tempfile.mkdtemp(prefix="m4-panels-", dir="target")).resolve()
print(out, flush=True)
home = out / "home"
home.mkdir()
notes = home / "notes.rs"
notes.write_text('pub fn clip_demo() -> &\'static str {\n    "clipboard captured"\n}\n')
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
    time.sleep(0.3)


with (out / "log").open("w") as log:
    proc = sp.Popen([exe], stdout=log, stderr=log, cwd=home, env=env)
try:
    until(lambda: (home / "shells").exists() or proc.poll() is not None)
    assert proc.poll() is None, (out / "log").read_text()[-800:]
    w1 = until(lambda: windows(proc.pid))[0]
    x("windowmove", w1, 0, 0)
    x("windowfocus", w1)
    time.sleep(0.35)

    # 1. Run a unique command in the terminal so SQLite FTS5 logs it.
    x("type", "--delay", "8", "--", "echo HIST_FTS5_MARKER_42")
    x("key", "Return")
    time.sleep(0.35)

    # 2. Open notes.rs, select all, and copy to capture into ClipboardStore.
    x("key", "ctrl+o")
    time.sleep(0.2)
    x("type", "--delay", "10", "--", "notes.rs")
    x("key", "Return")
    time.sleep(0.3)
    x("key", "ctrl+a")
    time.sleep(0.1)
    x("key", "ctrl+c")
    clip_file = data_dir / "clipboard-history.json"
    until(lambda: clip_file.exists() and "clipboard captured" in clip_file.read_text())
    print("clipboard capture ok", flush=True)

    # 3. Create a shell profile and a command snippet via Command Palette prompts.
    run_palette("New Shell Profile")
    x("type", "--delay", "10", "--", "POSIX | /bin/sh")
    x("key", "Return")
    prof_file = data_dir / "profiles.json"
    until(lambda: prof_file.exists() and "POSIX" in prof_file.read_text())
    print("shell profile persist ok", flush=True)

    run_palette("New Command Snippet")
    x("type", "--delay", "10", "--", "Greet :: echo SNIPPET_INJECTED_OK")
    x("key", "Return")
    snip_file = data_dir / "snippets.json"
    until(lambda: snip_file.exists() and "SNIPPET_INJECTED_OK" in snip_file.read_text())
    print("snippet persist ok", flush=True)

    # 4. Focus terminal pane and inject snippet via Command Palette, then press Enter.
    x("key", "alt+Right")
    time.sleep(0.2)
    run_palette("Snippet: Greet")
    time.sleep(0.15)
    x("key", "Return")
    time.sleep(0.35)

    # 5. Open and capture all 4 sidebar panels (History, Snippets, Clipboard, Profiles).
    run_palette("Show Terminal History Panel")
    frame("history-panel")

    run_palette("Show Snippets Panel")
    frame("snippets-panel")

    run_palette("Show Clipboard History Panel")
    frame("clipboard-panel")

    run_palette("Show Profiles & Workspaces Panel")
    frame("profiles-panel")
    print("4 sidebar panels captured", flush=True)

    # 6. Clean exit and verify SQLite DB FTS5 contents + zero browser tables + reaped shells.
    pids = [int(p) for p in (home / "shells").read_text().split()]
    x("key", "ctrl+shift+w")
    proc.wait(timeout=6)
    for pid in pids:
        until(lambda p=pid: not psutil.pid_exists(p))

    db_path = data_dir / "vet_history.db"
    assert db_path.exists(), "vet_history.db missing"
    conn = sqlite3.connect(db_path)
    cur = conn.cursor()
    cur.execute("SELECT COUNT(*) FROM sqlite_master WHERE name LIKE '%browser%'")
    assert cur.fetchone()[0] == 0, "unexpected browser table in SQLite DB"
    cur.execute(
        "SELECT COUNT(*) FROM session_search WHERE session_search MATCH '\"HIST_FTS5_MARKER_42\"'"
    )
    assert cur.fetchone()[0] >= 1, "FTS5 marker not indexed"
    cur.execute(
        "SELECT COUNT(*) FROM session_search WHERE session_search MATCH '\"SNIPPET_INJECTED_OK\"'"
    )
    assert cur.fetchone()[0] >= 1, "injected snippet output not indexed"
    conn.close()
    print("sqlite fts5 + snippet execution verified", flush=True)
    print("cleanup ok", flush=True)
finally:
    if proc.poll() is None:
        proc.terminate()
        proc.wait(timeout=5)
