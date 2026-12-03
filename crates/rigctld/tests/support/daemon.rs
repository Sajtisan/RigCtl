//! Shared daemon process fixtures: one environment builder, one readiness
//! wait and one termination sequence for suites that spawn the real binary.

#[path = "../../../../test-support/process.rs"]
mod process;
pub use process::TestChild;

use std::{
    path::{Path, PathBuf},
    process::{Command, Output},
    thread,
    time::{Duration, Instant},
};

const DEADLINE: Duration = Duration::from_secs(5);

/// The isolated standard-XDG environment used by every daemon process test.
pub fn command(temp: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_rigctld"));
    command
        .env_remove("RUST_LOG")
        .env("HOME", temp.join("home"))
        .env("XDG_CONFIG_HOME", temp.join("config"))
        .env("XDG_STATE_HOME", temp.join("state"))
        .env("XDG_RUNTIME_DIR", temp.join("runtime"));
    command
}

pub fn socket_path(temp: &Path) -> PathBuf {
    temp.join("runtime/rigctl/rigctld.sock")
}

pub fn wait_ready(child: &mut TestChild, socket: &Path) {
    let deadline = Instant::now() + DEADLINE;
    loop {
        assert!(
            child.child.try_wait().unwrap().is_none(),
            "daemon exited before binding its socket: {:?}",
            child.wait_output("startup failure")
        );
        if socket.exists() {
            return;
        }
        if Instant::now() >= deadline {
            let kill_result = child.child.kill();
            panic!(
                "daemon did not bind its socket; kill={kill_result:?}: {:?}",
                child.wait_output("readiness timeout")
            );
        }
        thread::sleep(Duration::from_millis(10));
    }
}

/// Each suite compiles this module independently and uses a different subset,
/// so the startup process suite is the only caller of this fixture.
#[allow(dead_code)]
pub fn stop(child: &mut TestChild, socket: &Path) -> Output {
    let mut command = Command::new("kill");
    command.arg("-TERM").arg(child.child.id().to_string());
    let output = TestChild::spawn(&mut command).wait_output("signal owned daemon child");
    assert!(
        output.status.success(),
        "failed to signal daemon: {output:?}"
    );
    let exit = child.wait_output("orderly daemon shutdown");
    assert!(exit.status.success(), "{exit:?}");
    assert!(!socket.exists(), "daemon did not remove its socket");
    exit
}
