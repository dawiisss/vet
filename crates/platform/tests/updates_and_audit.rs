use std::{
    fs,
    io::{self, Read},
    path::Path,
    process::Command,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
use tempfile::tempdir;
use vet_platform::{
    CURRENT_ARCH, CURRENT_PLATFORM, InstallMode, UPDATE_CHANNEL, UPDATE_SIGN_NAMESPACE,
    UpdateCheckOutcome, UpdateError, check_controlled_restart, compare_semver, detect_install_mode,
    parse_update_manifest, sha256_file_hex, stage_update_artifact, verify_signed_manifest,
};

fn sign_bytes(key_path: &Path, payload_path: &Path) -> std::path::PathBuf {
    let status = Command::new("ssh-keygen")
        .args([
            "-Y",
            "sign",
            "-f",
            &key_path.display().to_string(),
            "-n",
            UPDATE_SIGN_NAMESPACE,
        ])
        .arg(payload_path)
        .status()
        .expect("ssh-keygen -Y sign");
    assert!(status.success(), "ssh-keygen -Y sign failed");
    payload_path.with_extension("manifest.sig")
}

#[test]
fn signed_preview_update_verifies_ed25519_digest_rejects_bad_sig_downgrade_and_interrupted() {
    let dir = tempdir().expect("tempdir");
    let signing_key = dir.path().join("release_ed25519");
    let rogue_key = dir.path().join("rogue_ed25519");
    for k in [&signing_key, &rogue_key] {
        assert!(
            Command::new("ssh-keygen")
                .args(["-q", "-t", "ed25519", "-N", "", "-f"])
                .arg(k)
                .status()
                .expect("ssh-keygen")
                .success()
        );
    }

    let pub_key = fs::read_to_string(signing_key.with_extension("pub")).expect("pub");
    let allowed_signers = dir.path().join("allowed_signers");
    fs::write(&allowed_signers, format!("vet-release@vet.local {pub_key}")).expect("write signers");

    // Create synthetic release archive payload (200 KiB).
    let artifact_bytes: Vec<u8> = (0..(200 * 1024)).map(|i| ((i * 17) & 0xff) as u8).collect();
    let artifact_src = dir.path().join("vet-0.2.0-preview.1-linux-x86_64.tar.gz");
    fs::write(&artifact_src, &artifact_bytes).expect("write artifact");
    // Pin the fixture digest independently of both the file reader and the staging code.
    let expected_sha = "d3a0d3a861ccda18d0ff89ddc7ff1206bb31775baf2f3f5e1afcafe6dbef83b5";
    assert_eq!(
        sha256_file_hex(&artifact_src).expect("sha256"),
        expected_sha
    );

    let manifest_text = format!(
        "channel={UPDATE_CHANNEL}\n\
         platform={CURRENT_PLATFORM}\n\
         arch={CURRENT_ARCH}\n\
         version=0.2.0-preview.1\n\
         artifact=vet-0.2.0-preview.1-linux-x86_64.tar.gz\n\
         sha256={expected_sha}\n\
         ---\n\
         Release update with signed packaging and digest checks.\n"
    );
    let manifest_path = dir.path().join("update.manifest");
    fs::write(&manifest_path, &manifest_text).expect("write manifest");
    let sig_path = sign_bytes(&signing_key, &manifest_path);

    // 1. Valid signed preview update verifies cleanly!
    let outcome = verify_signed_manifest(
        manifest_text.as_bytes(),
        &sig_path,
        &allowed_signers,
        "vet-release@vet.local",
        "0.1.0-dev",
        UPDATE_CHANNEL,
        CURRENT_PLATFORM,
        CURRENT_ARCH,
    )
    .expect("valid manifest");
    let manifest = match outcome {
        UpdateCheckOutcome::UpdateAvailable { manifest, .. } => manifest,
        other => panic!("expected UpdateAvailable, got {other:?}"),
    };
    assert_eq!(manifest.version, "0.2.0-preview.1");
    assert!(manifest.release_notes.contains("signed packaging"));

    // 2. Tampered manifest fails signature verification!
    let tampered = manifest_text.replace("0.2.0-preview.1", "0.2.0-preview.9");
    assert!(matches!(
        verify_signed_manifest(
            tampered.as_bytes(),
            &sig_path,
            &allowed_signers,
            "vet-release@vet.local",
            "0.1.0-dev",
            UPDATE_CHANNEL,
            CURRENT_PLATFORM,
            CURRENT_ARCH,
        ),
        Err(UpdateError::BadSignature(_))
    ));

    // 3. Manifest signed by a rogue key fails signature verification!
    let rogue_manifest = dir.path().join("rogue.manifest");
    fs::write(&rogue_manifest, &manifest_text).expect("write rogue");
    let rogue_sig = sign_bytes(&rogue_key, &rogue_manifest);
    assert!(matches!(
        verify_signed_manifest(
            manifest_text.as_bytes(),
            &rogue_sig,
            &allowed_signers,
            "vet-release@vet.local",
            "0.1.0-dev",
            UPDATE_CHANNEL,
            CURRENT_PLATFORM,
            CURRENT_ARCH,
        ),
        Err(UpdateError::BadSignature(_))
    ));

    // 4. Wrong channel (e.g. Electron feed) is rejected with TargetMismatch!
    assert!(matches!(
        verify_signed_manifest(
            manifest_text.as_bytes(),
            &sig_path,
            &allowed_signers,
            "vet-release@vet.local",
            "0.1.0-dev",
            "electron-stable",
            CURRENT_PLATFORM,
            CURRENT_ARCH,
        ),
        Err(UpdateError::TargetMismatch(_))
    ));

    // 5. Downgrade (current 0.3.0 > offered 0.2.0-preview.1) is refused!
    assert!(matches!(
        verify_signed_manifest(
            manifest_text.as_bytes(),
            &sig_path,
            &allowed_signers,
            "vet-release@vet.local",
            "0.3.0",
            UPDATE_CHANNEL,
            CURRENT_PLATFORM,
            CURRENT_ARCH,
        ),
        Err(UpdateError::DowngradeRejected { .. })
    ));

    // Equal version reports UpToDate.
    assert!(matches!(
        verify_signed_manifest(
            manifest_text.as_bytes(),
            &sig_path,
            &allowed_signers,
            "vet-release@vet.local",
            "0.2.0-preview.1",
            UPDATE_CHANNEL,
            CURRENT_PLATFORM,
            CURRENT_ARCH,
        ),
        Ok(UpdateCheckOutcome::UpToDate { .. })
    ));

    // 6. Staging valid artifact succeeds with progress & verified SHA-256!
    let stage_dir = dir.path().join("staged");
    let cancel = AtomicBool::new(false);
    let mut progress_seen = Vec::new();
    let staged = stage_update_artifact(&manifest, &artifact_bytes[..], &stage_dir, &cancel, |b| {
        progress_seen.push(b)
    })
    .expect("stage valid artifact");
    assert_eq!(staged.bytes, artifact_bytes.len() as u64);
    assert_eq!(staged.sha256, expected_sha);
    assert!(staged.staged_path.is_file());
    assert!(progress_seen.len() >= 3);

    // 7. Interrupted / truncated download fails with DigestMismatch and cleans up partial file!
    let stage_bad = dir.path().join("staged-bad");
    let truncated = &artifact_bytes[..artifact_bytes.len() / 2];
    assert!(matches!(
        stage_update_artifact(&manifest, truncated, &stage_bad, &cancel, |_| {}),
        Err(UpdateError::DigestMismatch { .. })
    ));
    assert_eq!(fs::read_dir(&stage_bad).expect("readdir").count(), 0);

    // 8. Stream I/O error cleans up partial file!
    struct FailingReader;
    impl Read for FailingReader {
        fn read(&mut self, _buf: &mut [u8]) -> io::Result<usize> {
            Err(io::Error::new(
                io::ErrorKind::ConnectionReset,
                "network interrupted",
            ))
        }
    }
    let stage_err = dir.path().join("staged-err");
    assert!(matches!(
        stage_update_artifact(&manifest, FailingReader, &stage_err, &cancel, |_| {}),
        Err(UpdateError::Io(_))
    ));
    assert_eq!(fs::read_dir(&stage_err).expect("readdir").count(), 0);

    // 9. Mid-download cancellation deletes partial file cleanly!
    let stage_cancel = dir.path().join("staged-cancel");
    let cancel_mid = Arc::new(AtomicBool::new(false));
    let trigger = Arc::clone(&cancel_mid);
    assert!(matches!(
        stage_update_artifact(
            &manifest,
            &artifact_bytes[..],
            &stage_cancel,
            &cancel_mid,
            |b| {
                if b > 0 {
                    trigger.store(true, Ordering::Release);
                }
            }
        ),
        Err(UpdateError::Cancelled)
    ));
    assert_eq!(fs::read_dir(&stage_cancel).expect("readdir").count(), 0);

    // 10. Package-managed vs standalone install detection + controlled restart gating + semver ordering.
    assert!(matches!(
        detect_install_mode(Path::new("/usr/bin/vet")),
        InstallMode::PackageManaged { .. }
    ));
    assert!(matches!(
        detect_install_mode(Path::new("/home/user/.local/bin/vet")),
        InstallMode::Standalone { .. }
    ));
    assert!(matches!(
        check_controlled_restart(true),
        Err(UpdateError::DirtyEditorsBlockRestart)
    ));
    assert!(check_controlled_restart(false).is_ok());

    assert_eq!(
        compare_semver("0.1.0-dev", "0.1.0-preview.1").unwrap(),
        std::cmp::Ordering::Less
    );
    assert_eq!(
        compare_semver("0.1.0-preview.1", "0.1.0").unwrap(),
        std::cmp::Ordering::Less
    );
    assert!(parse_update_manifest("channel=x\nartifact=../evil.tar.gz\n").is_err());
}
