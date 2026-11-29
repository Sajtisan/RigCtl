use std::{
    fs,
    path::PathBuf,
    process::{Child, Command, Output, Stdio},
    thread,
    time::{Duration, Instant},
};

use tempfile::{TempDir, tempdir};

const DEADLINE: Duration = Duration::from_secs(5);

struct Daemon {
    child: Option<Child>,
    temp: TempDir,
}

impl Daemon {
    fn start(runtime_set: bool, occupied: bool) -> Self {
        Self::start_with_environment(runtime_set, occupied, |_| {})
    }

    fn start_with_environment(
        runtime_set: bool,
        occupied: bool,
        configure: impl FnOnce(&mut Command),
    ) -> Self {
        let temp = tempdir().unwrap();
        let runtime = temp.path().join("runtime");
        if occupied {
            fs::create_dir_all(runtime.join("rigctl")).unwrap();
            fs::write(runtime.join("rigctl/rigctld.sock"), "keep me").unwrap();
        }
        let mut command = Command::new(env!("CARGO_BIN_EXE_rigctld"));
        command
            .env_remove("RUST_LOG")
            .env("XDG_CONFIG_HOME", temp.path().join("config"))
            .env("XDG_STATE_HOME", temp.path().join("state"))
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if runtime_set {
            command.env("XDG_RUNTIME_DIR", runtime);
        } else {
            command.env_remove("XDG_RUNTIME_DIR");
        }
        configure(&mut command);
        Self {
            child: Some(command.spawn().expect("start daemon")),
            temp,
        }
    }

    fn socket(&self) -> PathBuf {
        self.temp.path().join("runtime/rigctl/rigctld.sock")
    }

    fn wait_ready(&mut self) {
        let deadline = Instant::now() + DEADLINE;
        loop {
            assert!(
                self.child.as_mut().unwrap().try_wait().unwrap().is_none(),
                "daemon exited before binding its socket"
            );
            if self.socket().exists() {
                return;
            }
            assert!(Instant::now() < deadline, "daemon did not bind its socket");
            thread::sleep(Duration::from_millis(10));
        }
    }

    fn wait_exit(&mut self) -> Output {
        let deadline = Instant::now() + DEADLINE;
        loop {
            if self.child.as_mut().unwrap().try_wait().unwrap().is_some() {
                return self.child.take().unwrap().wait_with_output().unwrap();
            }
            assert!(Instant::now() < deadline, "daemon did not exit");
            thread::sleep(Duration::from_millis(10));
        }
    }

    fn send_signal(&self, signal: &str) {
        let status = Command::new("kill")
            .arg(signal)
            .arg(self.child.as_ref().unwrap().id().to_string())
            .status()
            .expect("execute external kill utility");
        assert!(status.success(), "failed to signal daemon");
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

fn assert_lifecycle_diagnostics(output: &Output) {
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("Daemon starting"), "{output:?}");
    assert!(stderr.contains("IPC listener bound"), "{output:?}");
    assert!(stderr.contains("Daemon stopped"), "{output:?}");
    assert!(!stderr.contains("ERROR"), "{output:?}");
}

fn assert_clean_signal_shutdown(signal: &str) {
    let mut daemon = Daemon::start(true, false);
    daemon.wait_ready();
    daemon.send_signal(signal);
    let output = daemon.wait_exit();
    assert!(output.status.success(), "{output:?}");
    assert!(output.stdout.is_empty(), "{output:?}");
    assert_lifecycle_diagnostics(&output);
    assert!(!daemon.socket().exists());
    assert!(daemon.temp.path().join("runtime/rigctl").is_dir());
    assert!(!daemon.temp.path().join("config").exists());
    assert!(!daemon.temp.path().join("state").exists());
}

#[test]
fn sigint_shuts_down_cleanly() {
    assert_clean_signal_shutdown("-INT");
}

#[test]
fn sigterm_shuts_down_cleanly() {
    assert_clean_signal_shutdown("-TERM");
}

#[test]
fn missing_runtime_environment_exits_with_failure() {
    let mut daemon = Daemon::start(false, false);
    let output = daemon.wait_exit();
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(output.stdout.is_empty());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("XDG_RUNTIME_DIR"));
    assert!(stderr.contains("internal_error"));
    assert!(!stderr.contains("os error"));
}

#[test]
fn occupied_socket_path_exits_with_failure_without_deleting_file() {
    let mut daemon = Daemon::start(true, true);
    let output = daemon.wait_exit();
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(output.stdout.is_empty());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("starting IPC server"));
    assert!(stderr.contains("conflict"));
    assert!(!stderr.contains("os error"));
    assert_eq!(fs::read_to_string(daemon.socket()).unwrap(), "keep me");
}

#[test]
fn socket_startup_does_not_require_config_or_state_bases() {
    let mut daemon = Daemon::start_with_environment(true, false, |command| {
        command
            .env_remove("HOME")
            .env("XDG_CONFIG_HOME", "relative/config")
            .env("XDG_STATE_HOME", "");
    });
    daemon.wait_ready();
    daemon.send_signal("-TERM");
    let output = daemon.wait_exit();
    assert!(output.status.success(), "{output:?}");
    assert_lifecycle_diagnostics(&output);
    assert!(output.stdout.is_empty());
    assert!(!daemon.socket().exists());
}

#[test]
fn filtering_never_suppresses_the_returned_startup_error() {
    let mut daemon = Daemon::start_with_environment(false, false, |command| {
        command.env("RUST_LOG", "off");
    });
    let output = daemon.wait_exit();
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("rigctld: starting IPC server (check XDG_RUNTIME_DIR and runtime path) failed (internal_error)"));
    assert!(!stderr.contains("Daemon starting"));
}

#[test]
fn invalid_filter_warns_without_exposing_its_value_or_changing_lifecycle() {
    let mut daemon = Daemon::start_with_environment(true, false, |command| {
        command.env("RUST_LOG", "SECRET=invalid-level");
    });
    daemon.wait_ready();
    daemon.send_signal("-TERM");
    let output = daemon.wait_exit();
    assert!(output.status.success());
    assert!(output.stdout.is_empty());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("invalid RUST_LOG; using INFO"));
    assert!(stderr.contains("Daemon stopped"));
    assert!(!stderr.contains("SECRET"));
    assert!(!daemon.socket().exists());
}

#[test]
fn rust_log_selects_implementation_diagnostics_without_stdout_output() {
    for (filter, verbose) in [
        ("info", false),
        ("debug", true),
        ("info,rigctld::app=trace", true),
    ] {
        let mut daemon = Daemon::start_with_environment(true, false, |command| {
            command.env("RUST_LOG", filter);
        });
        daemon.wait_ready();
        daemon.send_signal("-TERM");
        let output = daemon.wait_exit();
        assert!(output.status.success());
        assert!(output.stdout.is_empty());
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(
            stderr.contains("startup stages remain placeholders"),
            verbose,
            "{stderr}"
        );
        assert_eq!(
            stderr.contains("Shutdown signal received"),
            verbose,
            "{stderr}"
        );
        assert!(stderr.contains("Daemon stopped"));
        assert!(!daemon.socket().exists());
    }
}
