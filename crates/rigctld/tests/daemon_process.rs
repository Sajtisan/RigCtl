#[path = "../../../test-support/process.rs"]
mod process;
use process::TestChild;

use std::{
    fs,
    path::PathBuf,
    process::{Command, Output},
    thread,
    time::{Duration, Instant},
};

use tempfile::{TempDir, tempdir};

const DEADLINE: Duration = Duration::from_secs(5);

struct Daemon {
    child: TestChild,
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
            .env("HOME", temp.path().join("home"))
            .env("XDG_CONFIG_HOME", temp.path().join("config"))
            .env("XDG_STATE_HOME", temp.path().join("state"));
        if runtime_set {
            command.env("XDG_RUNTIME_DIR", runtime);
        } else {
            command.env_remove("XDG_RUNTIME_DIR");
        }
        configure(&mut command);
        Self {
            child: TestChild::spawn(&mut command),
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
                self.child.child.try_wait().unwrap().is_none(),
                "daemon exited before binding its socket: {:?}",
                self.child.wait_output("startup failure")
            );
            if self.socket().exists() {
                return;
            }
            if Instant::now() >= deadline {
                let kill_result = self.child.child.kill();
                panic!(
                    "daemon did not bind its socket; kill={kill_result:?}: {:?}",
                    self.child.wait_output("readiness timeout")
                );
            }
            thread::sleep(Duration::from_millis(10));
        }
    }

    fn wait_exit(&mut self) -> Output {
        self.child.wait_output("daemon exit")
    }

    fn send_signal(&self, signal: &str) {
        let mut command = Command::new("kill");
        command.arg(signal).arg(self.child.child.id().to_string());
        let output = TestChild::spawn(&mut command).wait_output("signal owned daemon child");
        assert!(
            output.status.success(),
            "failed to signal daemon: {output:?}"
        );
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
