use std::{fs, path::Path, process::Command};
use tempfile::tempdir;
use vet_remote::{
    HostKeyStore, HostPublicKey, KEYRING_SERVICE, KeyringBackend, KeyringError, MemoryKeyring,
    SecretKind, SecretString, SecretToolKeyring, SshAuthType, SshHost, SshHostStore,
    TemporarySecretStore, TrustDecision, TrustError, base64_decode, base64_encode_no_pad,
    build_alias_ssh_args, build_interactive_ssh_args, discover_ssh_config_aliases_from,
    parse_hosts_json, parse_ssh_argv, parse_ssh_config_text, sha256_hex,
};

#[test]
fn sha256_and_base64_match_standard_vectors() {
    assert_eq!(
        sha256_hex(b""),
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );
    assert_eq!(
        sha256_hex(b"abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    let long = b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq";
    assert_eq!(
        sha256_hex(long),
        "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
    );

    let enc = base64_encode_no_pad(b"hello world!");
    assert_eq!(enc, "aGVsbG8gd29ybGQh");
    assert_eq!(base64_decode(&enc).expect("decode"), b"hello world!");
    assert!(base64_decode("bad!char").is_err());
}

#[test]
fn ssh_config_parser_handles_wildcards_dedup_includes_and_missing_file() {
    let dir = tempdir().expect("tempdir");
    let home = dir.path();
    let ssh_dir = home.join(".ssh");
    fs::create_dir_all(ssh_dir.join("config.d")).expect("mkdir");

    // Missing config returns empty list cleanly.
    assert!(discover_ssh_config_aliases_from(&ssh_dir.join("missing"), home).is_empty());

    // Included config with a cyclic include back to main config (must not loop!).
    fs::write(
        ssh_dir.join("config.d/work.conf"),
        r#"
Include ~/.ssh/config
Host prod-db staging-db *.internal !excluded
    HostName 10.0.0.10
    User deploy
    Port 2222
    IdentityFile ~/.ssh/id_work
"#,
    )
    .expect("write include");

    let main_cfg = ssh_dir.join("config");
    fs::write(
        &main_cfg,
        r#"
# Comment line
Include config.d/*.conf

Host app-box
    HostName 192.168.1.50
    User alice
    Port 2200
    IdentityFile ~/.ssh/id_ed25519
    ProxyJump bastion

Host app-box
    # OpenSSH first-match-wins: must not overwrite earlier HostName/User/Port
    HostName 192.168.1.99
    User bob
    Port 9999

Host *
    ServerAliveInterval 60

Match host conditional-only
    HostName 127.0.0.9
"#,
    )
    .expect("write main config");

    let aliases = discover_ssh_config_aliases_from(&main_cfg, home);
    let names: Vec<&str> = aliases.iter().map(|a| a.alias.as_str()).collect();
    assert_eq!(names, vec!["prod-db", "staging-db", "app-box"]);

    let prod = &aliases[0];
    assert_eq!(prod.hostname, "10.0.0.10");
    assert_eq!(prod.username.as_deref(), Some("deploy"));
    assert_eq!(prod.port, 2222);
    assert_eq!(
        prod.identity_file.as_deref(),
        Some(ssh_dir.join("id_work").to_string_lossy().as_ref())
    );

    let app = &aliases[2];
    assert_eq!(app.hostname, "192.168.1.50");
    assert_eq!(app.username.as_deref(), Some("alice"));
    assert_eq!(app.port, 2200);
    assert_eq!(app.proxy_jump.as_deref(), Some("bastion"));

    // Reject flag-like Host aliases safely.
    let parsed = parse_ssh_config_text(
        "Host -oProxyCommand=bad goodhost\n  HostName 1.2.3.4\n",
        Path::new("mem"),
        home,
    );
    assert_eq!(parsed.len(), 1);
    assert_eq!(parsed[0].alias, "goodhost");
}

#[test]
fn parse_ssh_argv_extracts_interactive_targets_and_skips_sftp_subsystems() {
    let args: Vec<String> = [
        "/usr/bin/ssh",
        "-p",
        "2222",
        "-i",
        "/tmp/key",
        "--",
        "alice@example.com",
    ]
    .iter()
    .map(|s| (*s).to_owned())
    .collect();
    let det = parse_ssh_argv(42, &args).expect("detected");
    assert_eq!(det.pid, 42);
    assert_eq!(det.username.as_deref(), Some("alice"));
    assert_eq!(det.host, "example.com");
    assert_eq!(det.port, 2222);
    assert_eq!(det.identity_file.as_deref(), Some("/tmp/key"));

    // Internal SFTP subsystem commands (`-s`) are ignored.
    let sftp_args: Vec<String> = ["ssh", "-s", "--", "alice@example.com", "sftp"]
        .iter()
        .map(|s| (*s).to_owned())
        .collect();
    assert!(parse_ssh_argv(99, &sftp_args).is_none());
}

#[test]
fn saved_host_store_persists_0600_forbids_plaintext_secrets_and_rejects_flag_injection() {
    let dir = tempdir().expect("tempdir");
    let mut store = SshHostStore::open(dir.path());
    let host = SshHost {
        id: "ssh-1".to_owned(),
        name: "Prod Box".to_owned(),
        host: "10.1.2.3".to_owned(),
        port: 2222,
        username: "ops".to_owned(),
        auth_type: SshAuthType::Key,
        private_key_path: Some("~/.ssh/id_ed25519".to_owned()),
        has_keyring_secret: true,
        tunnels: Vec::new(),
    };
    store.upsert(host.clone()).expect("upsert");

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(store.path())
            .expect("meta")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600);
    }

    let disk = fs::read_to_string(store.path()).expect("read");
    assert!(!disk.contains("password"));
    assert!(!disk.contains("passphrase"));

    let reloaded = SshHostStore::open(dir.path());
    assert_eq!(reloaded.hosts(), std::slice::from_ref(&host));

    // Reject tampered JSON containing plaintext password/passphrase fields.
    let tampered = r#"{"schemaVersion":1,"hosts":[{"id":"x","name":"X","host":"1.2.3.4","port":22,"username":"u","authType":"password","password":"leak"}]}"#;
    assert!(parse_hosts_json(tampered).is_err());

    // Corrupt store refuses to overwrite on save.
    let corrupt_path = dir.path().join("corrupt_hosts.json");
    fs::write(&corrupt_path, "{broken json").expect("write");
    let mut corrupt_store = SshHostStore::open_file(corrupt_path);
    assert!(corrupt_store.last_error().is_some());
    assert!(corrupt_store.upsert(host.clone()).is_err());

    // Reject flag-like hostnames and verify `--` delimiter in built ssh args.
    let mut bad = host.clone();
    bad.host = "-oProxyCommand=evil".to_owned();
    assert!(build_interactive_ssh_args(&bad, Path::new("/tmp/kh"), None).is_err());
    assert!(build_alias_ssh_args("-oBad", Path::new("/tmp/kh")).is_err());

    let args = build_interactive_ssh_args(&host, Path::new("/tmp/kh"), Some(Path::new("/home/u")))
        .expect("args");
    assert!(args.contains(&"StrictHostKeyChecking=yes".to_owned()));
    assert!(args.contains(&"--".to_owned()));
    assert_eq!(args.last().map(String::as_str), Some("ops@10.1.2.3"));
}

#[test]
fn host_key_store_matches_openssh_fingerprint_rejects_changed_and_damaged_stores() {
    let dir = tempdir().expect("tempdir");
    let key1_path = dir.path().join("host1");
    let key2_path = dir.path().join("host2");
    assert!(
        Command::new("ssh-keygen")
            .args(["-q", "-t", "ed25519", "-N", "", "-f"])
            .arg(&key1_path)
            .status()
            .expect("ssh-keygen")
            .success()
    );
    assert!(
        Command::new("ssh-keygen")
            .args(["-q", "-t", "ed25519", "-N", "", "-f"])
            .arg(&key2_path)
            .status()
            .expect("ssh-keygen")
            .success()
    );

    let pub1 = fs::read_to_string(key1_path.with_extension("pub")).expect("pub1");
    let p1: Vec<&str> = pub1.split_whitespace().collect();
    let hk1 = HostPublicKey::from_parts(p1[0], p1[1]).expect("hk1");

    // Verify our SHA-256 fingerprint matches `ssh-keygen -lf` byte-for-byte!
    let kg_out = Command::new("ssh-keygen")
        .args(["-lf"])
        .arg(key1_path.with_extension("pub"))
        .output()
        .expect("ssh-keygen -lf");
    let kg_stdout = String::from_utf8_lossy(&kg_out.stdout);
    let expected_fp = kg_stdout.split_whitespace().nth(1).expect("fp token");
    assert_eq!(hk1.fingerprint, expected_fp);

    let pub2 = fs::read_to_string(key2_path.with_extension("pub")).expect("pub2");
    let p2: Vec<&str> = pub2.split_whitespace().collect();
    let hk2 = HostPublicKey::from_parts(p2[0], p2[1]).expect("hk2");
    assert_ne!(hk1.fingerprint, hk2.fingerprint);

    let store = HostKeyStore::new(dir.path());
    assert!(matches!(
        store.verify("127.0.0.1", 2222, &hk1).expect("verify"),
        TrustDecision::Unknown { .. }
    ));

    store.pin_key("127.0.0.1", 2222, &hk1).expect("pin");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(store.path())
            .expect("meta")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600);
    }

    assert!(matches!(
        store.verify("127.0.0.1", 2222, &hk1).expect("verify"),
        TrustDecision::Trusted { .. }
    ));

    // Changed key is rejected with both expected and presented fingerprints!
    match store.verify("127.0.0.1", 2222, &hk2).expect("verify") {
        TrustDecision::Changed {
            expected,
            presented,
            ..
        } => {
            assert_eq!(expected.fingerprint, hk1.fingerprint);
            assert_eq!(presented.fingerprint, hk2.fingerprint);
        }
        other => panic!("expected Changed, got {other:?}"),
    }

    // `pin_key` refuses to silently overwrite an existing pinned key.
    assert!(store.pin_key("127.0.0.1", 2222, &hk2).is_err());
    // Explicit `replace_key` updates it cleanly.
    store.replace_key("127.0.0.1", 2222, &hk2).expect("replace");
    assert!(matches!(
        store.verify("127.0.0.1", 2222, &hk2).expect("verify"),
        TrustDecision::Trusted { .. }
    ));

    // Damaged trust store fails hard.
    let damaged_path = dir.path().join("damaged_known_hosts");
    fs::write(&damaged_path, "only-two-tokens ssh-ed25519\n").expect("write");
    let damaged = HostKeyStore::from_file(damaged_path);
    assert!(matches!(
        damaged.verify("127.0.0.1", 2222, &hk1),
        Err(TrustError::StoreDamaged { .. })
    ));

    // Inaccessible (directory instead of regular file) fails hard.
    let bad_dir = dir.path().join("known_hosts_dir");
    fs::create_dir_all(&bad_dir).expect("mkdir");
    let inaccessible = HostKeyStore::from_file(bad_dir);
    assert!(matches!(
        inaccessible.verify("127.0.0.1", 2222, &hk1),
        Err(TrustError::StoreInaccessible { .. })
    ));
}

#[test]
fn keyring_redaction_locked_unavailable_and_one_shot_temp_secret_staleness() {
    assert_eq!(KEYRING_SERVICE, "com.vet.app");

    let secret = SecretString::new("super-secret-value");
    assert_eq!(format!("{secret:?}"), "[REDACTED]");
    assert_eq!(format!("{secret}"), "[REDACTED]");

    let mem = MemoryKeyring::new();
    mem.store("host-1", SecretKind::Password, &secret)
        .expect("store");
    assert_eq!(
        mem.lookup("host-1", SecretKind::Password)
            .expect("lookup")
            .as_bytes(),
        b"super-secret-value"
    );

    // Locked keyring fails safely without returning stale secrets.
    mem.set_locked(true);
    assert!(matches!(
        mem.lookup("host-1", SecretKind::Password),
        Err(KeyringError::Locked(_))
    ));
    mem.set_locked(false);

    // Unavailable keyring fails safely.
    mem.set_unavailable(true);
    assert!(matches!(
        mem.store("host-2", SecretKind::Passphrase, &secret),
        Err(KeyringError::Unavailable(_))
    ));

    // SecretToolKeyring with missing binary surfaces Unavailable safely.
    let st = SecretToolKeyring::with_binary("/nonexistent/vet-secret-tool-binary");
    assert_eq!(st.service_name(), "com.vet.app");
    assert!(matches!(
        st.lookup("host-1", SecretKind::Password),
        Err(KeyringError::Unavailable(_))
    ));

    // One-shot temporary credential: consumed once, and rejects stale profile fingerprints!
    let temp = TemporarySecretStore::new();
    temp.stage(
        "host-1",
        "fp-v1",
        SecretKind::Password,
        SecretString::new("once-only"),
    );
    let taken = temp
        .take("host-1", "fp-v1", SecretKind::Password)
        .expect("valid")
        .expect("present");
    assert_eq!(taken.as_bytes(), b"once-only");
    // Second attempt yields None (one-shot!).
    assert!(
        temp.take("host-1", "fp-v1", SecretKind::Password)
            .expect("ok")
            .is_none()
    );

    // Profile changed between prompt and connection -> stale error!
    temp.stage(
        "host-1",
        "fp-v1",
        SecretKind::Passphrase,
        SecretString::new("stale-pass"),
    );
    assert!(
        temp.take("host-1", "fp-v2", SecretKind::Passphrase)
            .is_err()
    );
}

#[test]
fn ssh_tunnels_parse_validate_persist_and_build_strict_args() {
    use vet_remote::{SshTunnel, SshTunnelKind, build_tunnel_ssh_args};

    let t_local = SshTunnel::parse_spec("t1".to_owned(), "L 5432:127.0.0.1:5432").expect("local");
    assert_eq!(t_local.kind, SshTunnelKind::Local);
    assert_eq!(t_local.ssh_spec().unwrap(), "127.0.0.1:5432:127.0.0.1:5432");

    let t_remote =
        SshTunnel::parse_spec("t2".to_owned(), "R 0.0.0.0:8080:127.0.0.1:3000").expect("remote");
    assert_eq!(t_remote.kind, SshTunnelKind::Remote);
    assert_eq!(t_remote.ssh_spec().unwrap(), "0.0.0.0:8080:127.0.0.1:3000");

    let t_socks = SshTunnel::parse_spec("t3".to_owned(), "D 1080").expect("socks");
    assert_eq!(t_socks.kind, SshTunnelKind::Dynamic);
    assert_eq!(t_socks.ssh_spec().unwrap(), "127.0.0.1:1080");

    // Reject flag injection and port 0.
    assert!(SshTunnel::parse_spec("bad1".to_owned(), "L 0:127.0.0.1:80").is_err());
    assert!(SshTunnel::parse_spec("bad2".to_owned(), "L 8080:-oProxyCommand=x:80").is_err());

    let dir = tempdir().expect("tempdir");
    let mut store = SshHostStore::open(dir.path());
    let host = SshHost {
        id: "ssh-tun".to_owned(),
        name: "Tunnel Box".to_owned(),
        host: "10.0.0.5".to_owned(),
        port: 2222,
        username: "ops".to_owned(),
        auth_type: SshAuthType::Key,
        private_key_path: Some("~/.ssh/id_ed25519".to_owned()),
        has_keyring_secret: false,
        tunnels: vec![t_local.clone(), t_remote.clone(), t_socks.clone()],
    };
    store.upsert(host.clone()).expect("save with tunnels");

    let reloaded = SshHostStore::open(dir.path());
    let loaded = reloaded.get("ssh-tun").expect("reloaded host");
    assert_eq!(loaded.tunnels.len(), 3);
    assert_eq!(loaded.tunnels[0], t_local);
    assert_eq!(loaded.tunnels[2], t_socks);

    let known = dir.path().join("known_hosts");
    let args = build_tunnel_ssh_args(loaded, &t_local, &known, Some(dir.path())).expect("args");
    assert!(args.contains(&"-N".to_owned()));
    assert!(args.contains(&"ExitOnForwardFailure=yes".to_owned()));
    assert!(args.contains(&"-L".to_owned()));
    assert!(args.contains(&"127.0.0.1:5432:127.0.0.1:5432".to_owned()));
    assert!(args.contains(&"--".to_owned()));
}
