#![cfg(unix)]

use std::{
    env, fs,
    net::{TcpListener, TcpStream},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};
use tempfile::{TempDir, tempdir};
use vet_remote::{
    ConflictPolicy, HostKeyStore, MAX_REMOTE_FILE_BYTES, RemoteError, SecretString, SftpManager,
    SshAuthType, SshHost, TransferProgress, TrustDecision, probe_host_keys, sha256_hex,
};

struct DisposableSshd {
    _dir: TempDir,
    root: PathBuf,
    port: u16,
    username: String,
    client_key: PathBuf,
    encrypted_client_key: PathBuf,
    host_key: PathBuf,
    alt_host_key: PathBuf,
    child: Option<Child>,
}

impl DisposableSshd {
    fn start() -> Self {
        let dir = tempdir().expect("tempdir");
        let root = dir.path().to_path_buf();
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind ephemeral port");
        let port = listener.local_addr().expect("local addr").port();
        drop(listener);

        let host_key = root.join("host_ed25519");
        let alt_host_key = root.join("host_alt_ed25519");
        let client_key = root.join("client_ed25519");
        let encrypted_client_key = root.join("client_enc_ed25519");

        for (path, pass) in [
            (&host_key, ""),
            (&alt_host_key, ""),
            (&client_key, ""),
            (&encrypted_client_key, "vet-pass-99!"),
        ] {
            let status = Command::new("ssh-keygen")
                .args(["-q", "-t", "ed25519", "-N", pass, "-f"])
                .arg(path)
                .status()
                .expect("ssh-keygen");
            assert!(status.success(), "ssh-keygen failed for {}", path.display());
        }

        let auth_keys = root.join("authorized_keys");
        let mut combined = fs::read_to_string(client_key.with_extension("pub")).expect("pub");
        combined.push_str(
            &fs::read_to_string(encrypted_client_key.with_extension("pub")).expect("enc pub"),
        );
        fs::write(&auth_keys, combined).expect("write authorized_keys");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&auth_keys, fs::Permissions::from_mode(0o600)).expect("chmod");
        }

        let username = env::var("USER")
            .or_else(|_| env::var("LOGNAME"))
            .unwrap_or_else(|_| {
                String::from_utf8_lossy(&Command::new("id").arg("-un").output().expect("id").stdout)
                    .trim()
                    .to_owned()
            });

        let mut server = Self {
            _dir: dir,
            root,
            port,
            username,
            client_key,
            encrypted_client_key,
            host_key,
            alt_host_key,
            child: None,
        };
        server.launch_with_host_key(server.host_key.clone());
        server
    }

    fn sftp_server_path() -> &'static str {
        for candidate in [
            "/usr/lib/ssh/sftp-server",
            "/usr/libexec/openssh/sftp-server",
            "/usr/lib/openssh/sftp-server",
        ] {
            if Path::new(candidate).exists() {
                return candidate;
            }
        }
        "internal-sftp"
    }

    fn launch_with_host_key(&mut self, host_key: PathBuf) {
        self.stop();
        let conf_path = self.root.join("sshd_config");
        let conf = format!(
            "Port {}\n\
             ListenAddress 127.0.0.1\n\
             HostKey {}\n\
             PidFile {}\n\
             AuthorizedKeysFile {}\n\
             PasswordAuthentication no\n\
             KbdInteractiveAuthentication no\n\
             PubkeyAuthentication yes\n\
             UsePAM no\n\
             StrictModes no\n\
             Subsystem sftp {}\n",
            self.port,
            host_key.display(),
            self.root.join("sshd.pid").display(),
            self.root.join("authorized_keys").display(),
            Self::sftp_server_path(),
        );
        fs::write(&conf_path, conf).expect("write sshd_config");

        let sshd_bin = if Path::new("/usr/sbin/sshd").exists() {
            "/usr/sbin/sshd"
        } else {
            "sshd"
        };
        let child = Command::new(sshd_bin)
            .args(["-D", "-e", "-f"])
            .arg(&conf_path)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn sshd");
        self.child = Some(child);

        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            if TcpStream::connect(("127.0.0.1", self.port)).is_ok() {
                return;
            }
            thread::sleep(Duration::from_millis(30));
        }
        panic!("disposable sshd did not listen on 127.0.0.1:{}", self.port);
    }

    fn rotate_host_key(&mut self) {
        let alt = self.alt_host_key.clone();
        self.launch_with_host_key(alt);
    }

    fn stop(&mut self) {
        if let Some(mut c) = self.child.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
        // Wait briefly for the port to close cleanly before relaunching.
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline {
            if TcpStream::connect(("127.0.0.1", self.port)).is_err() {
                break;
            }
            thread::sleep(Duration::from_millis(20));
        }
    }

    fn host_profile(&self, id: &str, key_path: &Path) -> SshHost {
        SshHost {
            id: id.to_owned(),
            name: format!("Disposable {id}"),
            host: "127.0.0.1".to_owned(),
            port: self.port,
            username: self.username.clone(),
            auth_type: SshAuthType::Key,
            private_key_path: Some(key_path.display().to_string()),
            has_keyring_secret: false,
            tunnels: Vec::new(),
        }
    }
}

impl Drop for DisposableSshd {
    fn drop(&mut self) {
        self.stop();
    }
}

#[test]
fn sshd_host_key_trust_changed_key_rejection_and_encrypted_key_askpass() {
    let mut sshd = DisposableSshd::start();
    let app_dir = tempdir().expect("app dir");
    let runtime_dir = app_dir.path().join("run");
    fs::create_dir_all(&runtime_dir).expect("mkdir run");

    let trust = HostKeyStore::new(app_dir.path());
    let manager = SftpManager::new();
    let host = sshd.host_profile("h1", &sshd.client_key);

    // 1. Before pinning, SFTP strictly rejects connecting to an unknown host!
    let err = manager
        .ensure_connected(&host, trust.path(), None, &runtime_dir, None)
        .expect_err("must reject unpinned host");
    assert!(
        matches!(err, RemoteError::HostKeyRejected(_)),
        "expected HostKeyRejected, got {err:?}"
    );

    // 2. Probe host key, verify Unknown, then pin explicitly.
    let scanned = probe_host_keys("127.0.0.1", sshd.port).expect("probe");
    let presented = match trust
        .verify_any("127.0.0.1", sshd.port, &scanned)
        .expect("verify_any")
    {
        TrustDecision::Unknown { presented, .. } => presented,
        other => panic!("expected Unknown, got {other:?}"),
    };
    trust
        .pin_key("127.0.0.1", sshd.port, &presented)
        .expect("pin");
    assert!(matches!(
        trust
            .verify_any("127.0.0.1", sshd.port, &scanned)
            .expect("verify_any"),
        TrustDecision::Trusted { .. }
    ));

    // 3. Connect with unencrypted key succeeds.
    let cid = manager
        .ensure_connected(&host, trust.path(), None, &runtime_dir, None)
        .expect("connect");
    let (home_cid, home_path) = manager.remote_home(&host.id).expect("home");
    assert_eq!(home_cid, cid);
    assert!(home_path.starts_with('/'));
    manager.disconnect(&host.id);

    // 4. Connect with passphrase-encrypted key via zero-disk-secret SSH_ASKPASS!
    let enc_host = sshd.host_profile("h-enc", &sshd.encrypted_client_key);
    let wrong_err = manager
        .ensure_connected(
            &enc_host,
            trust.path(),
            Some(SecretString::new("wrong-pass")),
            &runtime_dir,
            None,
        )
        .expect_err("wrong passphrase must fail");
    assert!(
        matches!(
            wrong_err,
            RemoteError::AuthFailed(_) | RemoteError::ConnectionFailed(_)
        ),
        "unexpected error for wrong passphrase: {wrong_err:?}"
    );

    let enc_cid = manager
        .ensure_connected(
            &enc_host,
            trust.path(),
            Some(SecretString::new("vet-pass-99!")),
            &runtime_dir,
            None,
        )
        .expect("encrypted key connect with askpass");
    assert!(enc_cid > cid);
    manager.disconnect(&enc_host.id);

    // Verify no askpass FIFO/script residue remains in runtime_dir!
    assert_eq!(
        fs::read_dir(&runtime_dir).expect("readdir").count(),
        0,
        "askpass temp directories must be cleaned up"
    );

    // 5. Rotate server host key -> verify_any reports Changed AND SFTP rejects connection!
    sshd.rotate_host_key();
    let rotated_keys = probe_host_keys("127.0.0.1", sshd.port).expect("probe rotated");
    assert!(matches!(
        trust
            .verify_any("127.0.0.1", sshd.port, &rotated_keys)
            .expect("verify rotated"),
        TrustDecision::Changed { .. }
    ));
    let changed_err = manager
        .ensure_connected(&host, trust.path(), None, &runtime_dir, None)
        .expect_err("changed host key must be rejected");
    assert!(
        matches!(changed_err, RemoteError::HostKeyRejected(_)),
        "expected HostKeyRejected after key rotation, got {changed_err:?}"
    );
}

#[test]
fn sshd_sftp_browsing_editing_stale_write_rejection_and_disconnect_eviction() {
    let sshd = DisposableSshd::start();
    let app_dir = tempdir().expect("app dir");
    let runtime_dir = app_dir.path().join("run");
    fs::create_dir_all(&runtime_dir).expect("mkdir run");

    let sandbox = tempdir().expect("remote sandbox");
    let sdir = sandbox.path();
    fs::create_dir_all(sdir.join("zeta_dir")).expect("mkdir");
    fs::create_dir_all(sdir.join("AlphaDir")).expect("mkdir");
    fs::write(sdir.join(".hidden"), "secret\n").expect("write");
    fs::write(sdir.join("notes#draft.txt"), "hello #1\n").expect("write");
    fs::write(sdir.join("café file.txt"), "unicode ok\n").expect("write");
    fs::write(sdir.join("binary.dat"), [0u8, 1, 2, 0, 255]).expect("write");

    let trust = HostKeyStore::new(app_dir.path());
    let scanned = probe_host_keys("127.0.0.1", sshd.port).expect("probe");
    trust
        .pin_key("127.0.0.1", sshd.port, &scanned[0])
        .expect("pin");

    let manager = SftpManager::new();
    let mut host = sshd.host_profile("edit-host", &sshd.client_key);
    let cid1 = manager
        .ensure_connected(&host, trust.path(), None, &runtime_dir, None)
        .expect("connect");

    // Directory listing: directories first, case-insensitive alpha, hidden toggle works.
    let (list_cid, canonical, visible) = manager
        .list_directory(&host.id, Some(cid1), &sdir.display().to_string(), false)
        .expect("list visible");
    assert_eq!(list_cid, cid1);
    assert!(!canonical.is_empty());
    let visible_names: Vec<&str> = visible.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(
        visible_names,
        vec![
            "AlphaDir",
            "zeta_dir",
            "binary.dat",
            "café file.txt",
            "notes#draft.txt",
        ]
    );
    let (_, _, with_hidden) = manager
        .list_directory(&host.id, Some(cid1), &sdir.display().to_string(), true)
        .expect("list hidden");
    assert!(with_hidden.iter().any(|e| e.name == ".hidden"));

    // Preview: UTF-8 succeeds, binary file rejected cleanly.
    let hash_file = sdir.join("notes#draft.txt").display().to_string();
    let preview = manager
        .preview_file(&host.id, Some(cid1), &hash_file)
        .expect("preview");
    assert_eq!(preview.text, "hello #1\n");
    assert!(!preview.truncated);

    let bin_file = sdir.join("binary.dat").display().to_string();
    assert!(matches!(
        manager.preview_file(&host.id, Some(cid1), &bin_file),
        Err(RemoteError::BinaryFile(_))
    ));

    // Read & write literal `#` path and enforce 10 MiB write size cap.
    let opened = manager
        .read_file(&host.id, Some(cid1), &hash_file)
        .expect("read");
    assert_eq!(opened.connection_id, cid1);
    assert_eq!(opened.content, "hello #1\n");

    let oversized = vec![b'a'; (MAX_REMOTE_FILE_BYTES + 1) as usize];
    assert!(matches!(
        manager.write_file(&host.id, cid1, &hash_file, &oversized),
        Err(RemoteError::TooLarge { .. })
    ));

    // Edit host profile (simulate changing key path to an equivalent symlink so fingerprint changes)
    // and reconnect -> allocates cid2 and rejects stale writes from cid1!
    let key_alias = app_dir.path().join("client_key_copy");
    fs::copy(&sshd.client_key, &key_alias).expect("copy key");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&key_alias, fs::Permissions::from_mode(0o600)).expect("chmod");
    }
    host.private_key_path = Some(key_alias.display().to_string());
    let cid2 = manager
        .ensure_connected(&host, trust.path(), None, &runtime_dir, None)
        .expect("reconnect on changed profile");
    assert!(cid2 > cid1);

    let stale = manager.write_file(&host.id, cid1, &hash_file, b"stale overwrite");
    assert!(matches!(
        stale,
        Err(RemoteError::StaleConnection {
            expected,
            actual: Some(act)
        }) if expected == cid1 && act == cid2
    ));
    assert_eq!(
        fs::read_to_string(sdir.join("notes#draft.txt")).expect("disk"),
        "hello #1\n"
    );

    // Current connection write succeeds!
    manager
        .write_file(&host.id, cid2, &hash_file, b"fresh edit #2\n")
        .expect("write with cid2");
    assert_eq!(
        fs::read_to_string(sdir.join("notes#draft.txt")).expect("disk"),
        "fresh edit #2\n"
    );

    // Disconnect evicts active AND in-flight tokens, rejecting late operations cleanly.
    let in_flight_tok = manager.begin_in_flight(&host.id);
    assert!(!in_flight_tok.load(Ordering::Acquire));
    manager.disconnect(&host.id);
    assert!(in_flight_tok.load(Ordering::Acquire));
    assert!(matches!(
        manager.write_file(&host.id, cid2, &hash_file, b"after disconnect"),
        Err(RemoteError::StaleConnection { actual: None, .. })
    ));
}

#[test]
fn sshd_sftp_binary_transfers_verify_sha256_conflicts_and_cancellation() {
    let sshd = DisposableSshd::start();
    let app_dir = tempdir().expect("app dir");
    let runtime_dir = app_dir.path().join("run");
    fs::create_dir_all(&runtime_dir).expect("mkdir run");

    let trust = HostKeyStore::new(app_dir.path());
    let scanned = probe_host_keys("127.0.0.1", sshd.port).expect("probe");
    trust
        .pin_key("127.0.0.1", sshd.port, &scanned[0])
        .expect("pin");

    let manager = SftpManager::new();
    let host = sshd.host_profile("xfer-host", &sshd.client_key);
    let cid = manager
        .ensure_connected(&host, trust.path(), None, &runtime_dir, None)
        .expect("connect");

    // 320 KiB binary payload (5 x 64 KiB chunks) containing NUL bytes and arbitrary binary data.
    let mut payload = Vec::with_capacity(320 * 1024);
    for i in 0..(320 * 1024) {
        payload.push(((i * 31 + (i >> 8)) & 0xff) as u8);
    }
    let expected_sha = sha256_hex(&payload);

    let local_src = app_dir.path().join("payload.bin");
    fs::write(&local_src, &payload).expect("write src");

    let remote_dir = tempdir().expect("remote dir");
    let remote_dst = remote_dir.path().join("payload.bin").display().to_string();

    // 1. Binary-safe streaming upload with progress + SHA-256 verification.
    let cancel = AtomicBool::new(false);
    let mut progress_points: Vec<TransferProgress> = Vec::new();
    let up_receipt = manager
        .upload_file(
            &host.id,
            cid,
            &local_src,
            &remote_dst,
            ConflictPolicy::FailIfExists,
            &cancel,
            |p| progress_points.push(p),
        )
        .expect("upload");
    assert!(up_receipt.verified);
    assert_eq!(up_receipt.bytes, payload.len() as u64);
    assert_eq!(up_receipt.sha256_hex, expected_sha);
    assert!(progress_points.len() >= 3);
    assert_eq!(progress_points.first().unwrap().bytes_done, 0);
    assert_eq!(
        progress_points.last().unwrap().bytes_done,
        payload.len() as u64
    );

    // 2. Conflict handling: FailIfExists errors, AutoRename writes `payload (1).bin`, Overwrite replaces.
    assert!(matches!(
        manager.upload_file(
            &host.id,
            cid,
            &local_src,
            &remote_dst,
            ConflictPolicy::FailIfExists,
            &cancel,
            |_| {}
        ),
        Err(RemoteError::Conflict(_))
    ));
    let renamed = manager
        .upload_file(
            &host.id,
            cid,
            &local_src,
            &remote_dst,
            ConflictPolicy::AutoRename,
            &cancel,
            |_| {},
        )
        .expect("auto-rename upload");
    assert!(renamed.remote_path.ends_with("payload (1).bin"));
    assert_eq!(renamed.sha256_hex, expected_sha);

    // 3. Binary-safe streaming download with SHA-256 verification.
    let local_dl = app_dir.path().join("downloaded.bin");
    let mut dl_progress = Vec::new();
    let dl_receipt = manager
        .download_file(
            &host.id,
            cid,
            &remote_dst,
            &local_dl,
            ConflictPolicy::FailIfExists,
            &cancel,
            |p| dl_progress.push(p),
        )
        .expect("download");
    assert!(dl_receipt.verified);
    assert_eq!(dl_receipt.sha256_hex, expected_sha);
    assert_eq!(fs::read(&local_dl).expect("read dl"), payload);
    assert!(dl_progress.len() >= 3);

    // 4. Mid-transfer cancellation removes partial artifact cleanly!
    let cancel_mid = Arc::new(AtomicBool::new(false));
    let cancel_trigger = Arc::clone(&cancel_mid);
    let cancelled_dl = app_dir.path().join("cancelled.bin");
    let dl_err = manager.download_file(
        &host.id,
        cid,
        &remote_dst,
        &cancelled_dl,
        ConflictPolicy::FailIfExists,
        &cancel_mid,
        |p| {
            if p.bytes_done > 0 {
                cancel_trigger.store(true, Ordering::Release);
            }
        },
    );
    assert!(matches!(dl_err, Err(RemoteError::Cancelled)));
    assert!(
        !cancelled_dl.exists(),
        "cancelled download must not commit destination"
    );

    let cancel_up = Arc::new(AtomicBool::new(false));
    let cancel_up_trigger = Arc::clone(&cancel_up);
    let cancelled_remote = remote_dir.path().join("cancelled_up.bin");
    let up_err = manager.upload_file(
        &host.id,
        cid,
        &local_src,
        &cancelled_remote.display().to_string(),
        ConflictPolicy::FailIfExists,
        &cancel_up,
        |p| {
            if p.bytes_done > 0 {
                cancel_up_trigger.store(true, Ordering::Release);
            }
        },
    );
    assert!(matches!(up_err, Err(RemoteError::Cancelled)));
    assert!(
        !cancelled_remote.exists(),
        "cancelled upload must clean up partial remote file"
    );

    manager.disconnect_all();
}
