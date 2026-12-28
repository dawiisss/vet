//! Remote SSH and SFTP workflows for Vet.

mod config;
mod crypto;
mod keyring;
mod sftp;
mod store;
mod trust;
mod tunnels;

pub(crate) fn no_window(cmd: &mut std::process::Command) -> &mut std::process::Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

pub(crate) fn global_known_hosts_null_arg() -> &'static str {
    #[cfg(windows)]
    {
        "GlobalKnownHostsFile=NUL"
    }
    #[cfg(not(windows))]
    {
        "GlobalKnownHostsFile=/dev/null"
    }
}

pub use config::{
    DetectedSshTarget, SshConfigAlias, detect_ssh_targets_for_pids, discover_ssh_config_aliases,
    discover_ssh_config_aliases_from, expand_tilde, parse_ssh_argv, parse_ssh_config_text,
    split_windows_cmdline,
};
pub use crypto::{Sha256, base64_decode, base64_encode_no_pad, sha256_bytes, sha256_hex};
pub use keyring::{
    KEYRING_SERVICE, KeyringBackend, KeyringError, MemoryKeyring, SecretKind, SecretString,
    SecretToolKeyring, StalePromptError, TemporarySecretStore, WindowsKeyring, default_keyring,
};
pub use sftp::{
    ConflictPolicy, MAX_REMOTE_FILE_BYTES, RemoteAttrs, RemoteDirEntry, RemoteError,
    RemoteFileContent, RemoteFilePreview, SftpClient, SftpManager, TransferProgress,
    TransferReceipt, join_remote_path, parent_remote_path,
};
pub use store::{
    SshAuthType, SshHost, SshHostStore, SshTunnel, SshTunnelKind, build_alias_ssh_args,
    build_interactive_ssh_args, build_tunnel_ssh_args, parse_hosts_json, validate_hostname,
    validate_ssh_host, validate_ssh_tunnel, validate_username,
};
pub use trust::{
    HostKeyStore, HostPublicKey, KnownHostEntry, TrustDecision, TrustError, canonical_host_pattern,
    probe_host_keys,
};
pub use tunnels::{ActiveTunnelInfo, TunnelManager};
