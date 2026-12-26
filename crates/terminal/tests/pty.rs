use futures_executor::block_on;
use std::{io, sync::mpsc, thread, time::Duration};
use vet_terminal::{Launch, Output, Session, Size};

fn collect(mut session: Session) -> (String, u32) {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let mut output = Vec::new();
        let mut screen = vet_terminal::Screen::new(SMALL);
        loop {
            let batch = block_on(session.next_batch());
            for item in session.consume(batch) {
                match item {
                    Output::Data(data) => {
                        let reply = screen.feed(&data);
                        if !reply.is_empty() {
                            let _ = session.write(reply);
                        }
                        output.extend(data)
                    }
                    Output::Error(e) => panic!("{e}"),
                    Output::Exited(code) => {
                        tx.send((String::from_utf8_lossy(&output).into_owned(), code))
                            .unwrap();
                        return;
                    }
                }
            }
        }
    });
    rx.recv_timeout(Duration::from_secs(12))
        .expect("PTY did not complete")
}

const SMALL: Size = Size {
    rows: 25,
    cols: 80,
    width: 9,
    height: 18,
};

#[test]
fn failed_launch_is_recoverable() {
    let mut spec = Launch::local().unwrap();
    spec.program = "vet-nonexistent-program-238492".into();
    assert!(Session::spawn(&spec, SMALL).is_err());
    spec.cwd = spec.cwd.join("does-not-exist-238492");
    assert_eq!(
        Session::spawn(&spec, SMALL).err().unwrap().kind(),
        io::ErrorKind::NotADirectory
    );
}

#[cfg(unix)]
fn shell(script: &str) -> Session {
    let mut cmd = Launch::local().unwrap();
    cmd.program = "/bin/sh".into();
    cmd.args = vec!["-c".into(), script.into()];
    cmd.cwd = "/".into();
    cmd.env = vec![("VET_TEST".into(), "hello world".into())];
    Session::spawn(&cmd, SMALL).unwrap()
}

#[cfg(unix)]
#[test]
fn interactive_input_and_resize() {
    let pty = shell("read -r line; stty size; pwd; echo \"$TERM:$VET_TEST:$line\"; exit 7");
    pty.resize(Size::new(91, 37, 9, 18)).unwrap();
    pty.write(b"from-keyboard\r".to_vec()).unwrap();
    let (text, code) = collect(pty);
    assert!(
        text.contains("37 91\r\n/\r\nxterm-256color:hello world:from-keyboard"),
        "status={code}, {text:?}"
    );
    assert_eq!(code, 7);
}

#[cfg(unix)]
#[test]
fn final_output_drains_before_exit_under_backpressure() {
    let pty = shell("head -c 1200000 /dev/zero | tr '\\000' z; printf DONE");
    let (text, code) = collect(pty);
    assert_eq!(code, 0);
    assert_eq!(text.len(), 1_200_004);
    assert!(text.ends_with("DONE"));
}

#[cfg(target_os = "linux")]
#[test]
fn drop_reaps_child() {
    let pty = shell("exec sleep 30");
    let pid = pty.pid().unwrap();
    drop(pty);
    assert!(!std::path::Path::new(&format!("/proc/{pid}")).exists());
}

#[cfg(unix)]
#[test]
fn commands_receive_literal_arguments_and_isolated_environment() {
    let mut launch = Launch::local().unwrap();
    launch.program = "/bin/sh".into();
    launch.args = vec![
        "-c".into(),
        "printf '%s:%s' \"$SAMPLE\" \"$1\"".into(),
        "sh".into(),
        "a $b;#c".into(),
    ];
    launch.env.push(("SAMPLE".into(), "local profile".into()));
    let (text, code) = collect(Session::spawn(&launch, SMALL).unwrap());
    assert_eq!(text.trim_end_matches(['\r', '\n']), "local profile:a $b;#c");
    assert_eq!(code, 0);
}

#[cfg(unix)]
#[test]
fn independent_sessions_keep_distinct_output() {
    let one = shell("read -r data; printf 'first=%s' \"$data\"");
    let two = shell("read -r data; printf 'second=%s' \"$data\"");
    two.write(b"beta\r".to_vec()).unwrap();
    one.write(b"alpha\r".to_vec()).unwrap();
    let a = collect(one).0;
    let b = collect(two).0;
    assert!(a.contains("first=alpha") && !a.contains("beta"));
    assert!(b.contains("second=beta") && !b.contains("alpha"));
}

#[cfg(windows)]
#[test]
fn windows_conpty_spawns_runs_and_exits_cleanly() {
    let mut launch = Launch::local().unwrap();
    launch.program = "cmd.exe".into();
    launch.args = vec!["/C".into(), "echo VET_CONPTY_OK".into()];
    let (text, code) = collect(Session::spawn(&launch, SMALL).unwrap());
    assert!(text.contains("VET_CONPTY_OK"), "status={code}, {text:?}");
    assert_eq!(code, 0);
}
