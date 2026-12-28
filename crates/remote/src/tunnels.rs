//! Managed background OpenSSH port-forwarding tunnels (`ssh -N -L/-R/-D`).

use crate::store::{SshHost, SshTunnel, build_tunnel_ssh_args};
use std::{
    collections::BTreeMap,
    path::Path,
    process::{Child, Command, Stdio},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActiveTunnelInfo {
    pub host_id: String,
    pub host_name: String,
    pub tunnel: SshTunnel,
    pub pid: u32,
}

struct RunningTunnel {
    host_id: String,
    host_name: String,
    tunnel: SshTunnel,
    child: Child,
}

/// Owns background `ssh -N` tunnel child processes and tears them all down cleanly on drop.
#[derive(Default)]
pub struct TunnelManager {
    running: BTreeMap<String, RunningTunnel>,
}

impl TunnelManager {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_active(&mut self, tunnel_id: &str) -> bool {
        self.reap_exited();
        self.running.contains_key(tunnel_id)
    }

    pub fn active_tunnels(&mut self) -> Vec<ActiveTunnelInfo> {
        self.reap_exited();
        self.running
            .values()
            .map(|r| ActiveTunnelInfo {
                host_id: r.host_id.clone(),
                host_name: r.host_name.clone(),
                tunnel: r.tunnel.clone(),
                pid: r.child.id(),
            })
            .collect()
    }

    pub fn start_tunnel(
        &mut self,
        host: &SshHost,
        tunnel: &SshTunnel,
        known_hosts_path: &Path,
        home: Option<&Path>,
    ) -> Result<u32, String> {
        self.reap_exited();
        if self.running.contains_key(&tunnel.id) {
            return Err(format!(
                "Tunnel '{}' is already active",
                tunnel.display_summary()
            ));
        }
        let args = build_tunnel_ssh_args(host, tunnel, known_hosts_path, home)?;
        let mut cmd = Command::new("ssh");
        crate::no_window(&mut cmd);
        let child = cmd
            .args(&args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("Failed to start ssh tunnel: {e}"))?;
        let pid = child.id();
        self.running.insert(
            tunnel.id.clone(),
            RunningTunnel {
                host_id: host.id.clone(),
                host_name: host.name.clone(),
                tunnel: tunnel.clone(),
                child,
            },
        );
        Ok(pid)
    }

    pub fn stop_tunnel(&mut self, tunnel_id: &str) -> bool {
        let Some(mut entry) = self.running.remove(tunnel_id) else {
            return false;
        };
        let _ = entry.child.kill();
        let _ = entry.child.wait();
        true
    }

    pub fn stop_host_tunnels(&mut self, host_id: &str) -> usize {
        let ids: Vec<String> = self
            .running
            .iter()
            .filter(|(_, r)| r.host_id == host_id)
            .map(|(id, _)| id.clone())
            .collect();
        let count = ids.len();
        for id in ids {
            self.stop_tunnel(&id);
        }
        count
    }

    pub fn stop_all(&mut self) {
        let ids: Vec<String> = self.running.keys().cloned().collect();
        for id in ids {
            self.stop_tunnel(&id);
        }
    }

    pub fn reap_exited(&mut self) -> Vec<String> {
        let mut exited = Vec::new();
        for (id, entry) in &mut self.running {
            if matches!(entry.child.try_wait(), Ok(Some(_)) | Err(_)) {
                exited.push(id.clone());
            }
        }
        for id in &exited {
            self.running.remove(id);
        }
        exited
    }
}

impl Drop for TunnelManager {
    fn drop(&mut self) {
        self.stop_all();
    }
}
