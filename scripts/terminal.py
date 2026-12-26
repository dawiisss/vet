"""X11 smoke tests on a disposable display, never the active desktop."""
import json
import statistics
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
assert any(p.info["name"] == "Xvfb" and display in (p.info["cmdline"] or [])
           for p in psutil.process_iter(["name", "cmdline"]))
backend = sys.argv[1] if len(sys.argv) > 1 else "tiny-skia"
out = Path(tempfile.mkdtemp(prefix="m1-", dir="target")).resolve()
print(out, flush=True)
home = out / "home"
home.mkdir()
env = dict(HOME=str(home), DISPLAY=display, XAUTHORITY=os.environ["XAUTHORITY"],
           PATH=os.environ["PATH"], LANG="C.UTF-8", SHELL="/bin/bash",
           XDG_RUNTIME_DIR=str(out), ICED_BACKEND=backend, VET_RENDERER_INFO="1")
(home / ".bashrc").write_text(r"""
PS1='\[\e[48;2;43;187;111m\e[30m\] vet \[\e[0m\] $ '
printf '\033]2;Bash\007'
echo $$ >> shells
stty size > dimensions
demo() {
    printf '\e[1;38;2;203;166;247mVet\e[0m   Terminal preview\n\n'
    printf '\e[32mReady\e[0m  •  24-bit colour   UTF-8   \e[4munderline\e[0m   \e[3mitalic\e[0m\n\n'
    for i in {0..15}; do printf '\e[48;5;%dm    ' "$i"; done
    printf '\e[0m\n\n'
}
""")
exe = Path("target/release/vet").resolve()

def x(*args):
    return sp.check_output(["xdotool", *map(str,args)], text=True).strip()

def until(check, limit=6):
    start = time.monotonic()
    while time.monotonic()-start < limit:
        if check():
            return
        time.sleep(.02)
    raise RuntimeError("timeout waiting for " + str(check))

def frame(name):
    time.sleep(.3)
    image = ImageGrab.grab((0,0,1000,700), xdisplay=display)
    image.save(out / (name + ".png"))
    return image

def command(line):
    x("type", "--delay", "8", "--", line)
    x("key", "Return")
    time.sleep(.25)

def prompt_top_y():
    image = ImageGrab.grab((0,0,150,140), xdisplay=display)
    for y in range(140):
        for x_col in range(150):
            if image.getpixel((x_col, y)) == (43,187,111):
                return y
    return None

def prompt():
    return prompt_top_y() is not None

start = time.monotonic()
with (out/"log").open("w") as log:
    proc = sp.Popen([exe], stdout=log, stderr=log, cwd=home, env=env)
try:
    until(lambda: (home/"dimensions").exists() or proc.poll() is not None)
    assert proc.poll() is None, (out/"log").read_text()[-800:]
    w = x("search","--onlyvisible","--pid",proc.pid).splitlines()[0]
    x("windowmove",w,0,0)
    x("windowfocus",w)
    until(prompt)
    prompt_ms = round(1000*(time.monotonic()-start),2)
    print("prompt ms", prompt_ms, flush=True)
    py = prompt_top_y()
    assert py is not None
    # Measure press-to-visible echo. Include XTest injection and sampling time.
    timings = []
    for i in range(int(sys.argv[2]) if len(sys.argv) > 2 else 0):
        # The cursor moves one column when we alternate a character and backspace.
        began = time.monotonic()
        x("key", "--delay", "0", "BackSpace" if i % 2 else "x")
        while time.monotonic() - began < 2:
            patch = ImageGrab.grab((65, py, 102, py + 19), xdisplay=display)
            cells = [col for col in range(37) if patch.getpixel((col, 2)) == (245,224,220)]
            if cells and (min(cells) >= 23) == (i % 2 == 0):
                break
            time.sleep(.001)
        else:
            frame("timeout")
            raise RuntimeError("key did not echo")
        timings.append(round(1000*(time.monotonic()-began),3))
    if timings:
        print("median key ms", statistics.median(timings))
        (out/"timing.json").write_text(json.dumps(dict(backend=backend, prompt_ms=prompt_ms,
            key_ms=timings), indent=2) + "\n")
    command("demo")
    frame("shell")
    select_y = py + 24
    x("mousemove", 11, select_y)
    x("mousedown", "1")
    x("mousemove", 99, select_y)
    x("mouseup", "1")
    frame("selected")
    x("key","ctrl+shift+c")
    x("type", "echo ")
    x("key","ctrl+shift+v")
    time.sleep(.2)
    command(" > copied")
    assert (home / "copied").read_text().strip() == "Vet"
    command("stty size > before")
    x("windowsize",w,760,450)
    time.sleep(.35)
    command("stty size > after")
    print((home/"before").read_text(),(home/"after").read_text(), flush=True)
    assert (home/"before").read_text() != (home/"after").read_text()
    x("windowsize",w,1000,700)
    time.sleep(.3)
    command("seq 1 180")
    x("key","ctrl+f")
    x("type","--delay","60","123")
    search = frame("find")
    assert any(c == (249,226,175) for _,c in search.getcolors(100000))
    x("key","Escape")
    command("vim -Nu NONE -i NONE notes")
    time.sleep(.4)
    x("key","i")
    x("type","Terminal check")
    frame("vim")
    x("key","Escape")
    command(":wq")
    assert (home/"notes").read_text().strip() == "Terminal check"
    command("seq 1 200 | less")
    x("key", "Page_Down")
    frame("less")
    x("key","q")
    time.sleep(.2)
    command("tmux -L m1 -f /dev/null new-session")
    time.sleep(.5)
    command("echo tmux-ok > tmux-check")
    frame("tmux")
    assert (home/"tmux-check").read_text().strip() == "tmux-ok"
    command("exit")
    time.sleep(.3)
    command("exit 7")
    frame("exit")
    x("key","Return")
    until(lambda: len((home/"shells").read_text().split()) == 2)
    command("sleep 30")
    children = psutil.Process(proc.pid).children(recursive=True)
    assert any(child.name() == "sleep" for child in children)
    x("key","ctrl+shift+w")
    proc.wait(timeout=4)
    until(lambda: not any(child.is_running() and child.status() != psutil.STATUS_ZOMBIE
                          for child in children))
    print("restart and foreground cleanup ok")
finally:
    if proc.poll() is None:
        proc.terminate()
        proc.wait(timeout=5)
