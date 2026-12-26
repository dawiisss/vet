use crate::Size;
use async_channel::{Receiver, Sender};
use portable_pty::{ChildKiller, CommandBuilder, MasterPty, PtySize, native_pty_system};
#[cfg(unix)]
use rustix::process::{Pid, Signal, getpgrp, kill_process_group};
#[cfg(target_os = "linux")]
use rustix::process::{PidfdFlags, pidfd_open, pidfd_send_signal};
#[cfg(target_os = "linux")]
use std::os::fd::OwnedFd;
use std::{
    env,
    ffi::OsString,
    io::{self, Read, Write},
    path::PathBuf,
    sync::mpsc,
    thread,
    time::Duration,
};

#[derive(Clone, Debug)]
pub struct Launch {
    pub program: OsString,
    pub args: Vec<OsString>,
    pub cwd: PathBuf,
    pub env: Vec<(OsString, OsString)>,
}

impl Launch {
    pub fn local() -> io::Result<Self> {
        Ok(Self {
            program: default_local_shell(),
            args: vec![],
            cwd: env::current_dir()?,
            env: vec![],
        })
    }

    fn command(&self) -> CommandBuilder {
        let mut cmd = CommandBuilder::new(&self.program);
        cmd.args(&self.args);
        cmd.cwd(&self.cwd);
        cmd.env("TERM", "xterm-256color");
        cmd.env("COLORTERM", "truecolor");
        cmd.env("TERM_PROGRAM", "vet");
        for (name, value) in &self.env {
            cmd.env(name, value);
        }
        cmd
    }
}

impl From<Size> for PtySize {
    fn from(s: Size) -> Self {
        Self {
            rows: s.rows,
            cols: s.cols,
            pixel_width: s.cols.saturating_mul(s.width),
            pixel_height: s.rows.saturating_mul(s.height),
        }
    }
}

#[derive(Clone, Debug)]
pub enum Output {
    Data(Vec<u8>),
    Error(String),
    Exited(u32),
}

#[derive(Debug, Clone)]
enum Notice {
    Bytes(Vec<u8>),
    Failure(String),
    Drained,
    Reaped(u32),
}

// The reader can see EOF before wait returns, or the process can exit
// while bytes are still queued. Only publish exit after both have finished.
pub struct Session {
    master: Option<Box<dyn MasterPty + Send>>,
    input: Sender<Vec<u8>>,
    events: Receiver<Notice>,
    killer: Box<dyn ChildKiller + Send + Sync>,
    finished: mpsc::Receiver<()>,
    pid: Option<u32>,
    #[cfg(target_os = "linux")]
    pidfd: Option<OwnedFd>,
    status: Option<u32>,
    drained: bool,
}

impl Session {
    pub fn spawn(launch: &Launch, size: Size) -> io::Result<Self> {
        if !launch.cwd.is_dir() {
            return Err(io::Error::new(
                io::ErrorKind::NotADirectory,
                launch.cwd.display().to_string(),
            ));
        }
        let pair = native_pty_system()
            .openpty(size.into())
            .map_err(io::Error::other)?;
        let mut reader = pair.master.try_clone_reader().map_err(io::Error::other)?;
        let mut writer = pair.master.take_writer().map_err(io::Error::other)?;
        let mut child = pair
            .slave
            .spawn_command(launch.command())
            .map_err(io::Error::other)?;
        drop(pair.slave);
        let killer = child.clone_killer();
        let pid = child.process_id();
        // Open before the waiter can reap the child. A delayed signal must
        // never target another process that happens to reuse the numeric PID.
        #[cfg(target_os = "linux")]
        let pidfd = pid
            .and_then(|id| Pid::from_raw(id as i32))
            .and_then(|id| pidfd_open(id, PidfdFlags::empty()).ok());
        let (tx, events) = async_channel::bounded(32);
        let (input, rx) = async_channel::bounded::<Vec<u8>>(128);
        let (done, finished) = mpsc::channel();

        let exit = tx.clone();
        thread::spawn(move || {
            let result = child.wait();
            let _ = done.send(());
            let code = match result {
                Ok(status) => status.exit_code(),
                Err(e) => {
                    let _ = exit.send_blocking(Notice::Failure(e.to_string()));
                    1
                }
            };
            let _ = exit.send_blocking(Notice::Reaped(code));
        });
        let errors = tx.clone();
        thread::spawn(move || {
            while let Ok(data) = rx.recv_blocking() {
                if let Err(e) = writer.write_all(&data) {
                    let _ = errors.send_blocking(Notice::Failure(e.to_string()));
                    break;
                }
            }
        });
        thread::spawn(move || {
            let mut buf = [0; 16384];
            loop {
                match reader.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => {
                        if tx.send_blocking(Notice::Bytes(buf[..n].to_vec())).is_err() {
                            return;
                        }
                    }
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                    Err(e) => {
                        let _ = tx.send_blocking(Notice::Failure(e.to_string()));
                        break;
                    }
                }
            }
            let _ = tx.send_blocking(Notice::Drained);
        });
        Ok(Self {
            master: Some(pair.master),
            input,
            events,
            killer,
            finished,
            pid,
            #[cfg(target_os = "linux")]
            pidfd,
            status: None,
            drained: false,
        })
    }

    pub fn pid(&self) -> Option<u32> {
        self.pid
    }

    pub fn write(&self, data: Vec<u8>) -> io::Result<()> {
        if data.len() > 1024 * 1024 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Input exceeds 1 MiB",
            ));
        }
        self.input.try_send(data).map_err(|e| {
            io::Error::other(if e.is_full() {
                "Input queue full"
            } else {
                "Terminal closed"
            })
        })
    }

    pub fn resize(&self, size: Size) -> io::Result<()> {
        if let Some(master) = &self.master {
            master.resize(size.into()).map_err(io::Error::other)?;
        }
        Ok(())
    }

    // Limit each UI dispatch to a bounded batch, with a single outstanding read.
    pub fn next_batch(&self) -> impl Future<Output = Batch> + Send + 'static {
        let rx = self.events.clone();
        async move {
            let mut notices = Vec::new();
            if let Ok(first) = rx.recv().await {
                notices.push(first);
                while notices.len() < 8 {
                    let Ok(next) = rx.try_recv() else { break };
                    notices.push(next);
                }
            }
            Batch(notices)
        }
    }

    pub fn consume(&mut self, batch: Batch) -> Vec<Output> {
        let mut result = Vec::new();
        for event in batch.0 {
            match event {
                Notice::Bytes(data) => result.push(Output::Data(data)),
                Notice::Failure(error) => result.push(Output::Error(error)),
                Notice::Drained => self.drained = true,
                Notice::Reaped(code) => {
                    self.status = Some(code);
                    self.input.close();
                    self.master.take();
                }
            }
        }
        if self.drained
            && let Some(code) = self.status
        {
            result.push(Output::Exited(code));
        }
        result
    }
}

#[derive(Debug, Clone)]
pub struct Batch(Vec<Notice>);

impl Drop for Session {
    fn drop(&mut self) {
        self.events.close();
        self.input.close();
        if self.status.is_some() || self.finished.try_recv().is_ok() {
            return;
        }
        #[cfg(unix)]
        {
            let group = self
                .master
                .as_ref()
                .and_then(|m| m.process_group_leader())
                .and_then(Pid::from_raw)
                .filter(|p| *p != getpgrp());
            if let Some(group) = group {
                let _ = kill_process_group(group, Signal::HUP);
            }
            #[cfg(target_os = "linux")]
            let signalled_pidfd = if let Some(fd) = &self.pidfd {
                let _ = pidfd_send_signal(fd, Signal::HUP);
                true
            } else {
                false
            };
            #[cfg(not(target_os = "linux"))]
            let signalled_pidfd = false;

            if !signalled_pidfd {
                let _ = self.killer.kill();
            }
            if self
                .finished
                .recv_timeout(Duration::from_millis(250))
                .is_err()
            {
                #[cfg(target_os = "linux")]
                if let Some(fd) = &self.pidfd {
                    let _ = pidfd_send_signal(fd, Signal::KILL);
                }
                #[cfg(not(target_os = "linux"))]
                {
                    let _ = self.killer.kill();
                }
                let _ = self.finished.recv_timeout(Duration::from_millis(500));
            }
        }
        #[cfg(not(unix))]
        {
            let _ = self.killer.kill();
            // Closing the ConPTY master handle also signals attached console
            // processes on Windows if `killer.kill()` did not immediately reap them.
            self.master.take();
            let _ = self.finished.recv_timeout(Duration::from_millis(500));
        }
    }
}

fn default_local_shell() -> OsString {
    #[cfg(windows)]
    {
        select_windows_shell(
            env::var_os("SHELL"),
            env::var_os("COMSPEC"),
            find_executable_in_path("pwsh.exe"),
            find_executable_in_path("powershell.exe"),
        )
    }
    #[cfg(not(windows))]
    {
        env::var_os("SHELL")
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "/bin/bash".into())
    }
}

#[cfg(any(windows, test))]
fn select_windows_shell(
    shell_env: Option<OsString>,
    comspec_env: Option<OsString>,
    pwsh_path: Option<PathBuf>,
    powershell_path: Option<PathBuf>,
) -> OsString {
    if let Some(shell) = shell_env.filter(|s| !s.is_empty()) {
        return shell;
    }
    if let Some(pwsh) = pwsh_path {
        return pwsh.into_os_string();
    }
    if let Some(ps) = powershell_path {
        return ps.into_os_string();
    }
    if let Some(comspec) = comspec_env.filter(|s| !s.is_empty()) {
        return comspec;
    }
    OsString::from("cmd.exe")
}

#[cfg(windows)]
fn find_executable_in_path(name: &str) -> Option<PathBuf> {
    let path_var = env::var_os("PATH")?;
    for dir in env::split_paths(&path_var) {
        let candidate = dir.join(name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_shell_selection_prefers_override_then_pwsh_then_powershell_then_comspec() {
        assert_eq!(
            select_windows_shell(
                Some("C:\\msys64\\usr\\bin\\bash.exe".into()),
                Some("C:\\Windows\\System32\\cmd.exe".into()),
                Some(PathBuf::from("C:\\Program Files\\PowerShell\\7\\pwsh.exe")),
                Some(PathBuf::from(
                    "C:\\Windows\\System32\\WindowsPowerShell\\v1.0\\powershell.exe"
                )),
            ),
            OsString::from("C:\\msys64\\usr\\bin\\bash.exe")
        );
        assert_eq!(
            select_windows_shell(
                None,
                Some("C:\\Windows\\System32\\cmd.exe".into()),
                Some(PathBuf::from("C:\\Program Files\\PowerShell\\7\\pwsh.exe")),
                Some(PathBuf::from("C:\\powershell.exe")),
            ),
            OsString::from("C:\\Program Files\\PowerShell\\7\\pwsh.exe")
        );
        assert_eq!(
            select_windows_shell(
                None,
                Some("C:\\Windows\\System32\\cmd.exe".into()),
                None,
                Some(PathBuf::from("C:\\powershell.exe")),
            ),
            OsString::from("C:\\powershell.exe")
        );
        assert_eq!(
            select_windows_shell(
                None,
                Some("C:\\Windows\\System32\\cmd.exe".into()),
                None,
                None,
            ),
            OsString::from("C:\\Windows\\System32\\cmd.exe")
        );
        assert_eq!(
            select_windows_shell(None, None, None, None),
            OsString::from("cmd.exe")
        );
    }
}
