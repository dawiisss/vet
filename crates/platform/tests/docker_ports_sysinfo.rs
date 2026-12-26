#[cfg(unix)]
use std::fs;
#[cfg(target_os = "linux")]
use std::{
    io::{BufRead, BufReader},
    process::{Command, Stdio},
};
use std::{thread, time::Duration};
#[cfg(unix)]
use tempfile::tempdir;
#[cfg(unix)]
use vet_platform::{
    ContainerState, DockerAction, DockerClient, DockerError, build_docker_exec_args,
    parse_published_ports, sanitize_docker_shell,
};
#[cfg(target_os = "linux")]
use vet_platform::{ListeningPort, PortStopError, list_listening_ports, stop_listening_port};
use vet_platform::{
    SystemMonitor, format_bytes, format_rate, format_uptime, parse_physical_mounts_text,
    parse_proc_diskstats_text, parse_proc_meminfo_text, parse_proc_net_dev_text,
    parse_proc_net_tcp, parse_proc_stat_identity,
};

#[cfg(unix)]
#[test]
fn docker_client_lists_acts_logs_exec_args_and_rejects_flag_targets() {
    let dir = tempdir().expect("tempdir");
    let log_file = dir.path().join("argv.log");
    let fake_docker = dir.path().join("fake-docker.sh");
    fs::write(
        &fake_docker,
        format!(
            r#"#!/bin/sh
printf '%s\n' "$*" >> "{log}"
case "$1" in
  ps)
    printf 'abc123\tweb-api\tnginx:1.27\trunning\tUp 2 hours\t0.0.0.0:8080->80/tcp, [::]:8080->80/tcp, 443/tcp\t2026-12-18\n'
    printf 'def456\tworker\talpine:3\texited\tExited (0)\t\t2026-12-17\n'
    ;;
  images)
    printf 'img1\tnginx\t1.27\t188MB\t2 weeks ago\n'
    ;;
  logs)
    printf 'line1\nline2\n'
    ;;
  start|stop|restart|rm)
    exit 0
    ;;
  *)
    printf 'Cannot connect to the Docker daemon at unix:///var/run/docker.sock\n' >&2
    exit 1
    ;;
esac
"#,
            log = log_file.display()
        ),
    )
    .expect("write fake docker");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&fake_docker, fs::Permissions::from_mode(0o755)).expect("chmod");
    }

    let client = DockerClient::with_binary(&fake_docker);
    let containers = client.list_containers().expect("list_containers");
    assert_eq!(containers.len(), 2);
    assert_eq!(containers[0].name, "web-api");
    assert_eq!(containers[0].state, ContainerState::Running);
    assert_eq!(containers[0].published_ports.len(), 1);
    assert_eq!(containers[0].published_ports[0].host_port, 8080);
    assert_eq!(
        containers[0].published_ports[0].localhost_url,
        "http://127.0.0.1:8080"
    );
    assert_eq!(containers[1].state, ContainerState::Exited);

    let images = client.list_images().expect("list_images");
    assert_eq!(images.len(), 1);
    assert_eq!(images[0].repository, "nginx");

    // Flag-like targets are strictly rejected before spawning docker.
    assert!(matches!(
        client.container_action("-f", DockerAction::Remove),
        Err(DockerError::InvalidTarget(_))
    ));
    assert!(matches!(
        client.container_logs("--all", 50),
        Err(DockerError::InvalidTarget(_))
    ));
    assert!(matches!(
        build_docker_exec_args("-it", "/bin/sh"),
        Err(DockerError::InvalidTarget(_))
    ));

    // Valid actions use `--` delimiter.
    client
        .container_action("web-api", DockerAction::Restart)
        .expect("restart");
    let logs = client.container_logs("web-api", 50).expect("logs");
    assert!(logs.contains("line1") && logs.contains("line2"));

    let argv_log = fs::read_to_string(&log_file).expect("read log");
    assert!(argv_log.contains("restart -- web-api"));
    assert!(argv_log.contains("logs --tail 50 -- web-api"));

    // Exec args sanitize shell cleanly.
    let exec_args = build_docker_exec_args("web-api", "/bin/sh").expect("exec args");
    assert_eq!(exec_args, vec!["exec", "-it", "--", "web-api", "/bin/sh"]);
    assert_eq!(sanitize_docker_shell("-evil"), "/bin/bash");

    // Unavailable binary & unavailable daemon stderr both classify as DockerError::Unavailable.
    let missing = DockerClient::with_binary("/nonexistent/vet-docker-bin");
    assert!(matches!(
        missing.list_containers(),
        Err(DockerError::Unavailable(_))
    ));

    let down_script = dir.path().join("down-docker.sh");
    fs::write(
        &down_script,
        "#!/bin/sh\necho 'failed to connect to the docker API at unix:///var/run/docker.sock' >&2\nexit 1\n",
    )
    .expect("write down");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&down_script, fs::Permissions::from_mode(0o755)).expect("chmod");
    }
    let down = DockerClient::with_binary(&down_script);
    assert!(matches!(
        down.list_containers(),
        Err(DockerError::Unavailable(_))
    ));

    // Port parser handles ranges & IPv6 cleanly.
    let ports = parse_published_ports("127.0.0.1:3000-3002->3000/tcp, 0.0.0.0:9000->9000/tcp");
    assert_eq!(ports.len(), 2);
    assert_eq!(ports[0].localhost_url, "http://127.0.0.1:3000");
    assert_eq!(ports[1].localhost_url, "http://127.0.0.1:9000");
}

#[test]
fn ports_parse_live_listener_rechecks_identity_and_stops_safely() {
    // 1. Unit parsing checks for /proc/net/tcp, /proc/net/tcp6, and /proc/<pid>/stat.
    let tcp_sample = "\
  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode
   0: 0100007F:0BB8 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 99881 1
   1: 0100007F:1F90 0100007F:C350 01 00000000:00000000 00:00000000 00000000  1000        0 99882 1
";
    let v4 = parse_proc_net_tcp(tcp_sample, false);
    assert_eq!(v4.len(), 1);
    assert_eq!(v4[0].local_addr, "127.0.0.1");
    assert_eq!(v4[0].port, 3000);
    assert_eq!(v4[0].inode, 99881);

    let stat_line =
        "1234 (my (app) srv) S 1 1234 1234 0 -1 4194304 1 0 0 0 10 2 0 0 20 0 1 0 556677 100 10";
    let (comm, ticks) = parse_proc_stat_identity(stat_line).expect("stat identity");
    assert_eq!(comm, "my (app) srv");
    assert_eq!(ticks, 556_677);

    #[cfg(target_os = "linux")]
    {
        // 2. Spawn a real disposable TCP listener subprocess on 127.0.0.1:0.
        let mut child = Command::new("python3")
        .args([
            "-c",
            "import socket, time; s=socket.socket(); s.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1); s.bind(('127.0.0.1', 0)); s.listen(1); print(s.getsockname()[1], flush=True); time.sleep(30)",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn disposable listener");
        let pid = child.id();
        let mut stdout = BufReader::new(child.stdout.take().expect("stdout"));
        let mut line = String::new();
        stdout.read_line(&mut line).expect("read port");
        let port: u16 = line.trim().parse().expect("parse ephemeral port");

        let live = list_listening_ports()
            .into_iter()
            .find(|p| p.pid == Some(pid) && p.port == port)
            .expect("disposable listener must appear in list_listening_ports");
        assert!(live.start_time_ticks.is_some());
        assert_eq!(live.localhost_url, format!("http://127.0.0.1:{port}"));

        // 3. Stale PID (mismatched start_time_ticks or process name) is refused without killing!
        let mut stale = live.clone();
        stale.start_time_ticks = stale.start_time_ticks.map(|t| t.wrapping_add(1));
        assert!(matches!(
            stop_listening_port(&stale),
            Err(PortStopError::StalePid { .. })
        ));
        assert!(child.try_wait().expect("try_wait").is_none());

        // 4. Not-listening port mismatch is refused without killing!
        let mut wrong_port = live.clone();
        wrong_port.port = port.wrapping_add(1);
        assert!(matches!(
            stop_listening_port(&wrong_port),
            Err(PortStopError::NotListening { .. })
        ));
        assert!(child.try_wait().expect("try_wait").is_none());

        // 5. Refused system / self PIDs.
        let self_entry = ListeningPort {
            port,
            local_addr: "127.0.0.1".to_owned(),
            protocol: "tcp",
            pid: Some(std::process::id()),
            process: "self".to_owned(),
            cmdline: String::new(),
            start_time_ticks: None,
            localhost_url: String::new(),
        };
        assert!(matches!(
            stop_listening_port(&self_entry),
            Err(PortStopError::InvalidPid(_))
        ));

        // 6. Confirmed stop terminates the live listener cleanly!
        stop_listening_port(&live).expect("confirmed stop succeeds");
        let _ = child.wait();

        // 7. Calling stop again on the already-exited PID returns AlreadyExited safely!
        assert!(matches!(
            stop_listening_port(&live),
            Err(PortStopError::AlreadyExited(p)) if p == pid
        ));
    }
}

#[test]
fn sysinfo_deduplicates_btrfs_mounts_filters_virtual_fs_and_samples_live() {
    let mounts_sample = "\
proc /proc proc rw,nosuid 0 0
tmpfs /run tmpfs rw 0 0
efivarfs /sys/firmware/efi/efivars efivarfs rw 0 0
/dev/loop0 /snap/core squashfs ro 0 0
/dev/nvme0n1p2 / btrfs rw,subvol=/@ 0 0
/dev/nvme0n1p2 /home btrfs rw,subvol=/@home 0 0
/dev/nvme0n1p2 /var/log btrfs rw,subvol=/@log 0 0
/dev/sda1 /mnt/Data\\040Drive ext4 rw 0 0
sshfs#user@host:/ /mnt/remote fuse.sshfs rw 0 0
";
    let parsed = parse_physical_mounts_text(mounts_sample);
    assert_eq!(
        parsed,
        vec![
            (
                "/dev/nvme0n1p2".to_owned(),
                "/".to_owned(),
                "btrfs".to_owned()
            ),
            (
                "/dev/sda1".to_owned(),
                "/mnt/Data Drive".to_owned(),
                "ext4".to_owned()
            ),
        ]
    );

    let mem_sample = "\
MemTotal:       16384000 kB
MemFree:         2000000 kB
MemAvailable:    8192000 kB
SwapTotal:       4096000 kB
SwapFree:        3096000 kB
";
    let (used, total, swap_used, swap_total) = parse_proc_meminfo_text(mem_sample);
    assert_eq!(total, 16_384_000 * 1024);
    assert_eq!(used, 8_192_000 * 1024);
    assert_eq!(swap_total, 4_096_000 * 1024);
    assert_eq!(swap_used, 1_000_000 * 1024);

    let net_sample = "\
Inter-|   Receive |  Transmit
 face |bytes packets errs drop fifo frame compressed multicast|bytes packets
    lo: 99999 10 0 0 0 0 0 0 99999 10 0 0 0 0 0 0
  eth0: 1000 10 0 0 0 0 0 0 2000 10 0 0 0 0 0 0
 wlan0: 500 5 0 0 0 0 0 0 700 5 0 0 0 0 0 0
";
    assert_eq!(parse_proc_net_dev_text(net_sample), (1500, 2700));

    let disk_sample = "\
   7 0 loop0 100 0 200 0 0 0 0 0 0 0 0
 259 0 nvme0n1 10 0 400 0 5 0 600 0 0 0 0
 259 1 nvme0n1p1 10 0 400 0 5 0 600 0 0 0 0
   8 0 sda 2 0 100 0 1 0 200 0 0 0 0
   8 1 sda1 2 0 100 0 1 0 200 0 0 0 0
";
    assert_eq!(
        parse_proc_diskstats_text(disk_sample),
        (500 * 512, 800 * 512)
    );

    assert_eq!(format_bytes(512), "512 B");
    assert_eq!(format_bytes(2048), "2.0 KiB");
    assert_eq!(format_rate(1024.0 * 1024.0), "1.0 MiB/s");
    assert_eq!(format_uptime(90_061), "1d 1h 1m");

    // Live sampling on the current host (Linux /proc or Windows CIM).
    let mut mon = SystemMonitor::new();
    let s1 = mon.sample();
    thread::sleep(Duration::from_millis(60));
    let s2 = mon.sample();
    assert_eq!(mon.sample_count(), 2);
    assert!(s2.cpu_cores >= 1);
    assert!(s2.mem_total_bytes > 0);
    assert!(s2.app_rss_bytes > 0);
    assert!(s2.uptime_secs > 0);
    assert!((0.0..=100.0).contains(&s2.cpu_percent));
    // Every reported mount must be a deduplicated physical device (`/dev/` on Linux, drive letter on Windows).
    let mut seen = std::collections::HashSet::new();
    for m in &s1.mounts {
        let valid_physical = if cfg!(windows) {
            m.device.contains(':')
        } else {
            m.device.starts_with("/dev/")
        };
        assert!(valid_physical, "non-physical mount {}", m.device);
        assert!(
            seen.insert(&m.device),
            "duplicate mount device {}",
            m.device
        );
    }
}
