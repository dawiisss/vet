"""X11 smoke tests: Connections panel, SSH config aliases, host-key trust & rejection, SFTP, and remote editor."""
import getpass
import os
from pathlib import Path
import socket
import stat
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
out = Path(tempfile.mkdtemp(prefix="m6-remote-", dir="target")).resolve()
print(out, flush=True)

home = out / "home"
home.mkdir()
ssh_dir = home / ".ssh"
ssh_dir.mkdir(mode=0o700)
profile_dir = out / "profile"
profile_dir.mkdir(mode=0o700)
remote_sandbox = out / "remote_root"
remote_sandbox.mkdir()
(remote_sandbox / "deploy").mkdir()
(remote_sandbox / "src").mkdir()
(remote_sandbox / "notes#draft.txt").write_text("remote line 1\n")
(remote_sandbox / "README.md").write_text("# Remote Service\n")

# Local binary payload to test explicit binary-safe Upload with SHA-256 verification.
local_payload = home / "artifact.bin"
local_payload.write_bytes(bytes([i % 256 for i in range(4096)]))

# Generate ephemeral keys for disposable sshd.
host_key = out / "host_ed25519"
alt_host_key = out / "host_alt_ed25519"
client_key = out / "client_ed25519"
for k in (host_key, alt_host_key, client_key):
    sp.check_call(["ssh-keygen", "-q", "-t", "ed25519", "-N", "", "-f", str(k)])

auth_keys = out / "authorized_keys"
auth_keys.write_text(client_key.with_suffix(".pub").read_text())
auth_keys.chmod(0o600)

# Pick a free ephemeral localhost port.
with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as s:
    s.bind(("127.0.0.1", 0))
    port = s.getsockname()[1]

sftp_server = next(
    (
        p
        for p in (
            "/usr/lib/ssh/sftp-server",
            "/usr/libexec/openssh/sftp-server",
            "/usr/lib/openssh/sftp-server",
        )
        if Path(p).exists()
    ),
    "internal-sftp",
)
sshd_bin = "/usr/sbin/sshd" if Path("/usr/sbin/sshd").exists() else "sshd"
user = getpass.getuser()

# Write read-only ~/.ssh/config inside isolated HOME.
(ssh_dir / "config").write_text(
    f"""
Host lab-alias
    HostName 127.0.0.1
    User {user}
    Port {port}
    IdentityFile {client_key}

Host staging-box
    HostName 10.20.30.40
    User deploy
    Port 2222

Host *
    ServerAliveInterval 60
"""
)

(home / ".bashrc").write_text(
    r"""
PROMPT_COMMAND=''
PS1='\[\e[48;2;43;187;111m\e[30m\] vet \[\e[0m\] $ '
printf '\033]2;Bash\007'
echo $$ >> "$HOME/shells"
"""
)


def start_sshd(key_path):
    conf = out / "sshd_config"
    conf.write_text(
        f"""Port {port}
ListenAddress 127.0.0.1
HostKey {key_path}
PidFile {out / 'sshd.pid'}
AuthorizedKeysFile {auth_keys}
PasswordAuthentication no
KbdInteractiveAuthentication no
PubkeyAuthentication yes
UsePAM no
StrictModes no
Subsystem sftp {sftp_server} -d {remote_sandbox}
"""
    )
    proc = sp.Popen(
        [sshd_bin, "-D", "-e", "-f", str(conf)],
        stdin=sp.DEVNULL,
        stdout=sp.DEVNULL,
        stderr=sp.DEVNULL,
    )
    deadline = time.monotonic() + 5.0
    while time.monotonic() < deadline:
        try:
            with socket.create_connection(("127.0.0.1", port), timeout=0.2):
                return proc
        except OSError:
            time.sleep(0.05)
    raise RuntimeError(f"sshd did not start on 127.0.0.1:{port}")


def stop_sshd(proc):
    if proc is not None and proc.poll() is None:
        proc.terminate()
        try:
            proc.wait(timeout=3)
        except sp.TimeoutExpired:
            proc.kill()
            proc.wait(timeout=3)
    deadline = time.monotonic() + 2.0
    while time.monotonic() < deadline:
        try:
            with socket.create_connection(("127.0.0.1", port), timeout=0.1):
                time.sleep(0.05)
        except OSError:
            return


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
    time.sleep(0.4)
    img = ImageGrab.grab((0, 0, 1000, 700), xdisplay=display)
    img.save(out / f"{name}.png")
    return img


def run_palette(query):
    x("key", "ctrl+shift+p")
    time.sleep(0.2)
    x("type", "--delay", "8", "--", query)
    time.sleep(0.15)
    x("key", "Return")
    time.sleep(0.35)


sshd_proc = start_sshd(host_key)
proc = None
try:
    with (out / "log").open("w") as log:
        proc = sp.Popen(
            [exe, "--profile", str(profile_dir), "--cwd", str(home)],
            stdout=log,
            stderr=log,
            cwd=home,
            env=env,
        )
    until(lambda: (home / "shells").exists() or proc.poll() is not None)
    assert proc.poll() is None, (out / "log").read_text()[-800:]
    w1 = until(lambda: windows(proc.pid))[0]
    x("windowmove", w1, 0, 0)
    x("windowfocus", w1)
    time.sleep(0.35)

    # 1. Open Connections panel and add saved SSH host via Command Palette.
    run_palette("Add SSH Host...")
    host_spec = f"LabSSH | {user}@127.0.0.1:{port} | key:{client_key}"
    x("type", "--delay", "5", "--", host_spec)
    time.sleep(0.15)
    x("key", "Return")

    hosts_file = profile_dir / "data" / "ssh_hosts.json"
    until(lambda: hosts_file.exists())
    mode = stat.S_IMODE(hosts_file.stat().st_mode)
    assert mode == 0o600, f"expected 0o600 ssh_hosts.json, got {oct(mode)}"
    hosts_text = hosts_file.read_text()
    assert "LabSSH" in hosts_text and "password" not in hosts_text
    frame("connections-hosts")
    print("connections hosts panel captured", flush=True)

    # 2. Click SFTP button on LabSSH (center ~824, 221) -> triggers unknown host-key trust prompt!
    x("mousemove", 824, 221)
    x("click", "1")
    time.sleep(0.5)
    frame("connections-trust-prompt")
    print("host-key trust prompt captured", flush=True)

    # 3. Click "Trust & Connect" inside Verify SSH Host Key card (~815, 211) -> pins key & connects SFTP!
    x("mousemove", 815, 211)
    x("click", "1")
    known_hosts = profile_dir / "data" / "ssh_known_hosts"
    until(lambda: known_hosts.exists() and f"[127.0.0.1]:{port}" in known_hosts.read_text())
    kh_mode = stat.S_IMODE(known_hosts.stat().st_mode)
    assert kh_mode == 0o600, f"expected 0o600 ssh_known_hosts, got {oct(kh_mode)}"
    time.sleep(0.8)
    frame("connections-sftp")
    print("live SFTP browser captured", flush=True)

    # 3b. Click `notes#draft.txt` (row 3 in SFTP list ~810, 267).
    #     Open in connection-bound Remote Editor, edit, Ctrl+S, and verify remote file updated via SFTP!
    x("mousemove", 810, 267)
    x("click", "1")
    time.sleep(0.5)
    # Type an edit and save via Ctrl+S!
    x("type", "--delay", "10", "--", "edited ")
    time.sleep(0.2)
    x("key", "ctrl+s")
    until(lambda: (remote_sandbox / "notes#draft.txt").read_text().startswith("edited "))
    print("remote editor save ok", flush=True)

    # 3c. Click Upload button (~x=895, y=165) and upload binary `artifact.bin` with SHA-256 verification!
    x("mousemove", 895, 165)
    x("click", "1")
    time.sleep(0.25)
    x("type", "--delay", "8", "--", "artifact.bin")
    time.sleep(0.15)
    x("key", "Return")
    until(lambda: (remote_sandbox / "artifact.bin").exists() and (remote_sandbox / "artifact.bin").read_bytes() == local_payload.read_bytes())
    time.sleep(0.4)
    frame("connections-remote-editor")
    print("remote editor + verified binary upload captured", flush=True)

    # 4. Disconnect SFTP via Command Palette, rotate server host key, and click SSH on LabSSH
    #    to prove explicit HOST KEY CHANGED rejection!
    run_palette("Disconnect Active SFTP Session")
    stop_sshd(sshd_proc)
    sshd_proc = start_sshd(alt_host_key)

    # Click SSH button on LabSSH (center ~789, 221) -> triggers red HOST KEY CHANGED · BLOCKED alert!
    x("mousemove", 789, 221)
    x("click", "1")
    time.sleep(0.5)
    frame("connections-host-key-changed")
    print("changed host-key rejection captured", flush=True)

    # 5. Clean exit and reap shell.
    pids = [int(p) for p in (home / "shells").read_text().split()]
    x("key", "ctrl+shift+w")
    proc.wait(timeout=6)
    for pid in pids:
        until(lambda p=pid: not psutil.pid_exists(p))
    print("cleanup ok", flush=True)
finally:
    if proc is not None and proc.poll() is None:
        proc.terminate()
        proc.wait(timeout=5)
    stop_sshd(sshd_proc)
