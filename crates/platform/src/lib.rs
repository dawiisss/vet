//! Platform tools and system monitors for Vet (Docker, listening ports, system monitor, updates).

mod docker;
mod ports;
mod sysinfo;
mod updates;

pub(crate) fn no_window(cmd: &mut std::process::Command) -> &mut std::process::Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

pub use docker::{
    ContainerState, DockerAction, DockerClient, DockerContainer, DockerError, DockerImage,
    PublishedPort, build_docker_exec_args, parse_published_ports, sanitize_docker_shell,
    validate_docker_target,
};
pub use ports::{
    ListeningPort, PortStopError, SocketEntry, list_listening_ports, parse_proc_net_tcp,
    parse_proc_stat_identity, parse_windows_netstat_listening, read_proc_identity,
    stop_listening_port,
};
pub use sysinfo::{
    BatteryInfo, DiskMount, GpuInfo, SystemMonitor, SystemSnapshot, format_bytes, format_rate,
    format_uptime, parse_physical_mounts_text, parse_proc_diskstats_text, parse_proc_meminfo_text,
    parse_proc_net_dev_text, parse_windows_sysinfo_lines,
};
pub use updates::{
    CURRENT_ARCH, CURRENT_PLATFORM, InstallMode, StagedUpdate, UPDATE_CHANNEL,
    UPDATE_SIGN_NAMESPACE, UpdateCheckOutcome, UpdateError, UpdateManifest,
    check_controlled_restart, compare_semver, detect_install_mode, parse_update_manifest,
    sha256_file_hex, stage_update_artifact, verify_signed_manifest,
};
