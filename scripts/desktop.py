"""X11-only reference run. Invoke via desktop.sh on a fresh virtual display."""
import json
import os
import subprocess as sp
import sys
import tempfile
import time
from pathlib import Path

import psutil
from PIL import ImageGrab

display = os.environ["DISPLAY"]
if (display == os.environ.get("VET_PARENT_DISPLAY") or not os.environ.get("XAUTHORITY")
        or not any(p.info["name"] == "Xvfb" and display in (p.info["cmdline"] or [])
                   for p in psutil.process_iter(["name", "cmdline"]))):
    sys.exit("Use desktop.sh with its own Xvfb server")
for _ in range(50):
    if sp.run(["xdpyinfo"], stdout=sp.DEVNULL, stderr=sp.DEVNULL).returncode == 0:
        break
    time.sleep(.05)
else:
    sys.exit("Xvfb failed to initialise")
ref = Path(sys.argv[1]).resolve()
vet = ref / "source/dist/linux-unpacked/vet"
native = Path("target/release/vet").resolve()
out = Path(tempfile.mkdtemp(prefix="desktop.", dir="target")).resolve()
print(out, flush=True)
home = out / "home"
cfg = home / ".config/vet"
cfg.mkdir(parents=True)
runtime = home / "runtime"
runtime.mkdir(mode=0o700)
env = dict(HOME=str(home), PATH="/usr/bin:/bin", LANG="C.UTF-8", SHELL="/bin/bash",
           XDG_RUNTIME_DIR=str(runtime), XAUTHORITY=os.environ["XAUTHORITY"], DISPLAY=display)
(home / "notes.rs").write_text('fn main() {\n    println!("Vet workspace");\n}\n')
# A unique prompt background is a pixel probe, not a shell-ready timestamp.
(home / ".bashrc").write_text(r"PS1='\[\e[48;2;43;187;111m\e[30m\] vet \[\e[0m\] $ '" + "\n")
(cfg / "config.json5").write_text(json.dumps(dict(showIntroOnStartup=False,
    sidebarOpen=False, showStatusBar=False, shell="/bin/bash", cursorBlink=False)))
processes = []

def x(*args):
    return sp.check_output(["xdotool", *map(str, args)], text=True).strip()

def launch(exe, *args):
    start = time.monotonic()
    with (out / (exe.name + ".log")).open("a") as log:
        proc = sp.Popen([exe, *args], cwd=home, env=env, stdout=log, stderr=log)
    processes.append(proc)
    while time.monotonic() - start < 12 and proc.poll() is None:
        try:
            wid = x("search", "--onlyvisible", "--pid", proc.pid).splitlines()[0]
            return proc, wid, start
        except (sp.CalledProcessError, IndexError):
            time.sleep(.02)
    raise RuntimeError(f"window missing for {exe.name}, see {out}")

def frame(wid):
    geo = dict(v.split("=") for v in x("getwindowgeometry", "--shell", wid).splitlines())
    left, top, w, h = (int(geo[k]) for k in ("X","Y","WIDTH","HEIGHT"))
    return ImageGrab.grab((left, top, left+w, top+h), xdisplay=display)

def stop(p):
    if p.poll() is None:
        p.terminate()
        try:
            p.wait(timeout=5)
        except sp.TimeoutExpired:
            p.kill()
            p.wait()

def start_terminal(use_native=False):
    if use_native:
        p, w, start = launch(native)
    else:
        p, w, start = launch(vet, "--ozone-platform=x11", "--disable-background-networking")
    x("windowmove", w, 50, 50)
    x("windowfocus", w)
    while time.monotonic() - start < 10:
        patch = ImageGrab.grab((50, 50, 150, 200), xdisplay=display)
        if any(c == (43, 187, 111) for _, c in patch.getcolors(15000)):
            return p, w, round((time.monotonic() - start)*1000, 2)
        time.sleep(.01)
    frame(w).save(out / "failed.png")
    raise RuntimeError("bash prompt not detected")

def resources(p):
    parent = psutil.Process(p.pid)
    pss = cpu = 0
    for child in [parent] + parent.children(recursive=True):
        try:
            pss += child.memory_full_info().pss
            stats = child.cpu_times()
            cpu += stats.user + stats.system
        except psutil.NoSuchProcess:
            continue
    return (pss, cpu)

def benchmark(count):
    timings = []
    use_native = sys.argv[1] == "--native"
    close = "ctrl+shift+w" if use_native else "ctrl+q"
    if use_native:
        env["ICED_BACKEND"] = os.environ.get("ICED_BACKEND", "tiny-skia")
        env["VET_RENDERER_INFO"] = "1"
    for i in range(count + 1):
        p, w, elapsed = start_terminal(use_native)
        timings.append(elapsed)
        print("launch", i, elapsed, flush=True)
        if i < count:
            time.sleep(.25)
            x("key", close)
            p.wait(timeout=6)
    time.sleep(4)
    readings = []
    start = time.monotonic()
    for i in range(13):
        time.sleep(max(0, start + 5*i - time.monotonic()))
        readings.append([round(time.monotonic() - start, 3), *resources(p)])
    report = dict(first_launch_ms=timings[0], warm_launch_ms=timings[1:],
                  idle_seconds_pss_bytes_cpu_seconds=readings)
    if use_native:
        report["backend"] = env["ICED_BACKEND"]
    (out / "measurements.json").write_text(json.dumps(report, indent=2) + "\n")
    print(report)
    x("key", close)
    p.wait(timeout=6)

def capture():
    n, nw, _ = launch(native)
    x("windowmove", nw, 1100, 50)
    second = sp.run([native], cwd=home, env=env, capture_output=True, timeout=5)
    assert second.returncode != 0 and b"already in use" in second.stderr
    assert not (cfg / "vet_history.db").exists()
    p, w, elapsed = start_terminal()
    time.sleep(.8)
    print(x("getwindowname", nw), x("getwindowname", w), elapsed)
    identity = sp.check_output(["xprop", "-id", nw, "WM_CLASS"], text=True)
    print(identity)
    assert "com.vet.app" in identity
    assert (home / ".local/state/vet/instance.lock").exists()
    assert (cfg / "vet_history.db").exists()
    frame(nw).save(out / "native.png")
    frame(w).save(out / "shell.png")
    ImageGrab.grab((50, 50, 2100, 750), xdisplay=display).save(out / "coexist.png")
    # xdotool only targets the isolated X display.
    x("key", "ctrl+shift+d")
    time.sleep(.4)
    x("key", "ctrl+shift+d")
    time.sleep(.4)
    x("key", "ctrl+shift+d")
    time.sleep(1)
    frame(w).save(out / "four.png")
    x("key", "ctrl+shift+t")
    time.sleep(.7)
    x("type", "e notes.rs")
    x("key", "Return")
    time.sleep(1)
    x("mousemove", "--window", w, 800, 115)
    x("click", "1")
    x("key", "ctrl+Home")
    x("type", "// Pending edit")
    x("key", "Return")
    time.sleep(.4)
    frame(w).save(out / "dirty.png")
    x("key", "ctrl+shift+p")
    time.sleep(.3)
    x("type", "detach")
    time.sleep(.3)
    x("key", "Return")
    time.sleep(1.2)
    others = set(x("search", "--onlyvisible", "--pid", p.pid).splitlines()) - {w}
    if len(others) != 1:
        frame(w).save(out / "failed.png")
        raise RuntimeError(f"expected detached window, found {others}")
    detached = others.pop()
    frame(detached).save(out / "detached.png")
    assert n.poll() is None
    assert "Pending edit" not in (home / "notes.rs").read_text()
    x("windowfocus", detached)
    x("key", "ctrl+s")
    time.sleep(.6)
    assert "Pending edit" in (home / "notes.rs").read_text()
    x("key", "ctrl+q")
    p.wait(timeout=6)
    assert n.poll() is None

try:
    if len(sys.argv) > 2:
        benchmark(int(sys.argv[2]))
    else:
        capture()
finally:
    for proc in reversed(processes):
        stop(proc)
