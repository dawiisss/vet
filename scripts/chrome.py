"""X11 smoke tests: Sixel, Ctrl+Click file with spaces, sidebar, vertical tabs, Welcome/About."""
import os
from pathlib import Path
import subprocess as sp
import sys
import tempfile
import time

from PIL import ImageChops, ImageGrab
import psutil

display = os.environ["DISPLAY"]
assert display != os.environ.get("VET_PARENT_DISPLAY") and os.environ["XAUTHORITY"]
assert any(
    p.info["name"] == "Xvfb" and display in (p.info["cmdline"] or [])
    for p in psutil.process_iter(["name", "cmdline"])
)
backend = sys.argv[1] if len(sys.argv) > 1 else "tiny-skia"
out = Path(tempfile.mkdtemp(prefix="m3-chrome-", dir="target")).resolve()
print(out, flush=True)
home = out / "home"
home.mkdir()
spaced = home / "my notes.rs"
spaced.write_text('pub fn clicked_file() -> &\'static str {\n    "spaced path ok"\n}\n')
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
        time.sleep(0.05)
    raise RuntimeError("timeout waiting for condition")


def frame(name):
    time.sleep(0.3)
    img = ImageGrab.grab((0, 0, 1000, 700), xdisplay=display)
    img.save(out / f"{name}.png")
    return img


def cmd(line):
    x("type", "--delay", "8", "--", line)
    x("key", "Return")
    time.sleep(0.25)


with (out / "log").open("w") as log:
    proc = sp.Popen([exe], stdout=log, stderr=log, cwd=home, env=env)
try:
    until(lambda: (home / "shells").exists() or proc.poll() is not None)
    assert proc.poll() is None, (out / "log").read_text()[-800:]
    w1 = until(lambda: windows(proc.pid))[0]
    x("windowmove", w1, 0, 0)
    x("windowfocus", w1)
    time.sleep(0.35)

    # 1. Emit a bounded 60x18 orange Sixel block (#1;2;100;40;0 -> RGB 255,102,0) and verify rendered pixels!
    cmd(r"printf '\ePq#1;2;100;40;0#1!60~-!60~-!60~\e\\\n\n\n'")
    sixel_img = frame("sixel")
    colors = sixel_img.getcolors(200000) or []
    assert any(c == (255, 102, 0) for _, c in colors), "Sixel orange block not rendered"
    print("sixel render ok", flush=True)

    # 2. Print a file path with spaces + :line:col and Ctrl+Click it to open in the native editor!
    cmd('clear; printf \'"my notes.rs":2:1\\n\'')
    time.sleep(0.25)
    # Row 0 (y ~ 18), col ~ 5 (x ~ 55) is inside "my notes.rs"
    x("mousemove", 55, 86)
    x("keydown", "Control_L")
    x("click", "1")
    x("keyup", "Control_L")
    time.sleep(0.35)
    # Verify editor opened and is focused by editing + saving my notes.rs!
    x("type", "--delay", "10", "--", "// ctrl-clicked ")
    x("key", "ctrl+s")
    until(lambda: "// ctrl-clicked " in spaced.read_text())
    print("ctrl+click spaced file open + save ok", flush=True)

    # 3. Toggle Sidebar (Ctrl+B), open a 2nd tab (Ctrl+Shift+T), and cycle tab bar to Left via palette.
    x("key", "ctrl+b")
    time.sleep(0.3)
    x("key", "ctrl+shift+t")
    until(lambda: len((home / "shells").read_text().split()) == 2)
    x("key", "ctrl+shift+p")
    time.sleep(0.25)
    x("type", "--delay", "10", "--", "Cycle Tab Bar")
    x("key", "Return")
    time.sleep(0.3)
    frame("sidebar-left-tabs")
    print("sidebar + vertical left tab bar ok", flush=True)

    # 3b. Verify Ctrl+Tab & Ctrl+Shift+Tab switch both tab highlight and terminal pane content!
    def box_diff(a, b, box):
        diff = ImageChops.difference(a.crop(box), b.crop(box))
        return sum(1 for px in diff.getdata() if max(px) > 10)

    cmd("printf '\\033[41m      TAB_TWO_MARKER      \\033[0m\\n'")
    img_tab2 = frame("tab2-active")
    x("key", "ctrl+Tab")
    img_tab1 = frame("tab1-after-ctrl-tab")
    assert box_diff(img_tab2, img_tab1, (0, 32, 200, 160)) > 200, "tab bar should highlight tab 1"
    assert box_diff(img_tab2, img_tab1, (210, 40, 680, 420)) > 200, "pane content should switch to tab 1"
    x("key", "ctrl+shift+ISO_Left_Tab")
    img_tab2_back = frame("tab2-after-ctrl-shift-tab")
    assert box_diff(img_tab1, img_tab2_back, (210, 40, 680, 420)) > 200, "Ctrl+Shift+Tab should switch back to tab 2"
    cmd("echo TAB2_FOCUS_OK > tab2_focus_check")
    until(lambda: (home / "tab2_focus_check").exists())
    print("ctrl+tab / ctrl+shift+tab switching ok", flush=True)

    # 3c. Verify sidebar focus: close -> open focuses sidebar for ArrowDown navigation, close restores terminal focus!
    x("key", "ctrl+b")
    time.sleep(0.25)
    x("key", "ctrl+b")
    img_sb_open = frame("sidebar-focused")
    x("key", "Down")
    img_sb_next = frame("sidebar-arrow-down")
    assert box_diff(img_sb_open, img_sb_next, (700, 32, 1000, 500)) > 100, "ArrowDown should navigate sidebar panel"
    # Typing while sidebar is focused must NOT leak into the terminal.
    x("type", "--delay", "8", "--", "touch leaked_to_term")
    x("key", "Return")
    time.sleep(0.25)
    assert not (home / "leaked_to_term").exists(), "keys while sidebar is focused must not reach terminal"
    # Closing sidebar restores terminal focus immediately.
    x("key", "ctrl+b")
    time.sleep(0.25)
    cmd("echo BACK_IN_TERM > back_in_term")
    until(lambda: (home / "back_in_term").exists())
    print("sidebar focus + arrow navigation + focus return ok", flush=True)

    # 3d. Verify double-click tab rename and drag-and-drop reordering for tabs & sidebar rail!
    # Tab 2 is at y ≈ 86 in the left vertical tab bar (32px titlebar + 36px tab1 + 1px sep + 17px center).
    img_before_rename = frame("before-tab-rename")
    x("mousemove", "--window", w1, 80, 86)
    x("click", "--repeat", "2", "--delay", "80", "1")
    time.sleep(0.25)
    x("type", "--delay", "10", "--", "RenamedTab")
    x("key", "Return")
    img_after_rename = frame("after-tab-rename")
    assert box_diff(img_before_rename, img_after_rename, (0, 68, 175, 106)) > 60, "tab rename should update label"

    # Drag Tab 2 (y=86) up onto Tab 1 (y=50) to reorder tabs via pointer drag-and-drop.
    x("mousemove", "--window", w1, 80, 86)
    x("mousedown", "1")
    time.sleep(0.1)
    x("mousemove", "--window", w1, 80, 65)
    time.sleep(0.1)
    x("mousemove", "--window", w1, 80, 50)
    time.sleep(0.15)
    x("mouseup", "1")
    img_after_tab_drag = frame("after-tab-drag")
    assert box_diff(img_after_rename, img_after_tab_drag, (0, 32, 175, 106)) > 200, "tab drag-and-drop should reorder tabs"
    print("tab rename + tab drag-and-drop reorder ok", flush=True)

    # Open sidebar and drag the first icon ("workspace" at x≈734, y≈60) down to the 3rd icon ("git" at y≈144).
    x("key", "ctrl+b")
    time.sleep(0.3)
    cfg_file = home / ".config" / "vet" / "config.json5"
    before_cfg = cfg_file.read_text() if cfg_file.exists() else ""
    x("mousemove", "--window", w1, 734, 60)
    x("mousedown", "1")
    time.sleep(0.1)
    x("mousemove", "--window", w1, 734, 102)
    time.sleep(0.1)
    x("mousemove", "--window", w1, 734, 144)
    time.sleep(0.15)
    x("mouseup", "1")
    time.sleep(0.3)
    after_cfg = cfg_file.read_text()
    assert after_cfg != before_cfg, "sidebar icon drag-and-drop should persist reordered sidebarPanelsOrder"
    assert '"search", "git", "workspace"' in after_cfg, f"unexpected sidebarPanelsOrder: {after_cfg}"
    print("sidebar drag-and-drop reorder ok", flush=True)

    # 3e. Drag inactive tab 2 (y=86 in left tab bar) to the right edge of the workspace (x=670, y=300)
    #     to merge it into a live split view without respawning shells!
    x("mousemove", "--window", w1, 80, 86)
    x("mousedown", "1")
    time.sleep(0.1)
    x("mousemove", "--window", w1, 380, 300)
    time.sleep(0.1)
    x("mousemove", "--window", w1, 670, 300)
    img_split_preview = frame("split-drop-preview")
    x("mouseup", "1")
    img_after_split = frame("after-tab-split-drop")
    assert box_diff(img_split_preview, img_after_split, (210, 40, 690, 500)) > 200, "dropping tab on right edge should create split view"
    assert len((home / "shells").read_text().split()) == 2, "tab-to-split drag must not respawn shells"
    print("tab drag-to-split view ok", flush=True)

    # 3f. Drag the sidebar's inner edge (x≈712 for right-placed 290px sidebar in 1000px window) left
    #     by 80px to widen the sidebar and verify `sidebarWidth` is persisted in config.json5!
    x("mousemove", "--window", w1, 712, 250)
    x("mousedown", "1")
    time.sleep(0.1)
    x("mousemove", "--window", w1, 672, 250)
    time.sleep(0.1)
    x("mousemove", "--window", w1, 632, 250)
    time.sleep(0.1)
    x("mouseup", "1")
    time.sleep(0.3)
    resized_cfg = cfg_file.read_text()
    import re as _re
    m = _re.search(r"sidebarWidth:\s*(\d+)", resized_cfg)
    assert m and int(m.group(1)) >= 350, f"expected widened sidebarWidth >= 350, got: {resized_cfg}"
    print("sidebar edge drag-resize ok, width =", m.group(1), flush=True)

    # 4. Open Welcome Guide via palette, capture, Escape; then About, capture, Escape.
    x("key", "ctrl+shift+p")
    time.sleep(0.25)
    x("type", "--delay", "10", "--", "Show Welcome")
    x("key", "Return")
    frame("welcome")
    x("key", "Escape")
    time.sleep(0.25)

    x("key", "ctrl+shift+p")
    time.sleep(0.25)
    x("type", "--delay", "10", "--", "About Vet")
    x("key", "Return")
    frame("about")
    x("key", "Escape")
    time.sleep(0.25)
    print("welcome and about overlays ok", flush=True)

    # 5. Clean exit and reap all shells.
    pids = [int(p) for p in (home / "shells").read_text().split()]
    x("key", "ctrl+shift+w")
    proc.wait(timeout=5)
    for pid in pids:
        until(lambda p=pid: not psutil.pid_exists(p))
    print("cleanup ok", flush=True)
finally:
    if proc.poll() is None:
        proc.terminate()
        proc.wait(timeout=5)
