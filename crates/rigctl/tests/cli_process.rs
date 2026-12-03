#![cfg(unix)]

#[path = "support/cli_fixture.rs"]
mod cli_fixture;
#[path = "../../../test-support/process.rs"]
mod process;

use cli_fixture::{Fixture, status, success};
use serde_json::{Value, json};
use std::{ffi::OsString, os::unix::ffi::OsStringExt};

fn code(output: &std::process::Output, expected: i32) {
    assert_eq!(
        output.status.code(),
        Some(expected),
        "stdout={} stderr={}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn local_version_and_help_do_not_need_runtime_directory() {
    let fixture = Fixture::new();
    for args in [vec!["version", "--json"], vec!["--json", "version"]] {
        for runtime in [None, Some("relative-invalid-runtime")] {
            let mut command = fixture.command(&args);
            if let Some(value) = runtime {
                command.env("XDG_RUNTIME_DIR", value);
            } else {
                command.env_remove("XDG_RUNTIME_DIR");
            }
            let output = process::TestChild::spawn(&mut command).wait_output("local version");
            code(&output, 0);
            assert!(output.stderr.is_empty());
            assert_eq!(
                serde_json::from_slice::<Value>(&output.stdout).unwrap(),
                json!({"version":env!("CARGO_PKG_VERSION"),"protocol_version":1})
            );
        }
    }
    for args in [
        vec!["--help"],
        vec!["--json", "--help"],
        vec!["--version"],
        vec!["--json", "--version"],
        vec!["status", "--help"],
        vec!["version", "--help"],
        vec!["--json", "version", "--help"],
        vec!["--verbose", "version", "--help"],
        vec!["version", "--json", "--verbose", "--help"],
    ] {
        let output = fixture.run(args);
        code(&output, 0);
        assert!(output.stderr.is_empty());
        assert!(
            std::str::from_utf8(&output.stdout)
                .unwrap()
                .contains("rigctl")
        );
        assert!(serde_json::from_slice::<Value>(&output.stdout).is_err());
        assert!(
            !String::from_utf8_lossy(&output.stdout)
                .to_lowercase()
                .contains("placeholder")
        );
    }
    let output = fixture.run(["--help"]);
    let help = std::str::from_utf8(&output.stdout).unwrap();
    let commands = help
        .split_once("Commands:\n")
        .unwrap()
        .1
        .split_once("\n\n")
        .unwrap()
        .0;
    let names: Vec<_> = commands
        .lines()
        .map(|line| line.split_whitespace().next().unwrap())
        .collect();
    assert_eq!(names, ["status", "version"]);
}

#[test]
fn usage_flags_and_non_utf8_are_classified_without_panics() {
    let fixture = Fixture::new();
    for (args, json_error) in [
        (vec![], false),
        (vec!["--json"], true),
        (vec!["bad", "--json"], true),
        (vec!["--json", "bad"], true),
        (vec!["bad", "--", "--json"], false),
        (vec!["--json", "--json", "version"], true),
        (vec!["--verbose", "--verbose", "version"], false),
        (vec!["status", "--bogus"], false),
        (vec!["--json=false", "status"], false),
        (vec!["status", "--verbose=true"], false),
        (vec!["--json", "status", "extra"], true),
        (vec!["version", "extra"], false),
    ] {
        let output = fixture.run(args);
        code(&output, 2);
        assert!(output.stdout.is_empty());
        if json_error {
            assert_eq!(
                serde_json::from_slice::<Value>(&output.stderr).unwrap()["error"]["code"],
                "invalid_request"
            );
        } else {
            assert!(serde_json::from_slice::<Value>(&output.stderr).is_err());
        }
        assert!(!String::from_utf8_lossy(&output.stderr).contains("panicked"));
    }
    for args in [
        vec![OsString::from_vec(vec![0xff])],
        vec![OsString::from("--json"), OsString::from_vec(vec![0xff])],
        vec![OsString::from("--help"), OsString::from_vec(vec![0xff])],
        vec![OsString::from("--version"), OsString::from_vec(vec![0xff])],
        vec![
            OsString::from("version"),
            OsString::from("--help"),
            OsString::from_vec(vec![0xff]),
        ],
        vec![
            OsString::from("--json"),
            OsString::from("--help"),
            OsString::from_vec(vec![0xff]),
        ],
    ] {
        let output = fixture.run(args);
        code(&output, 2);
        assert!(output.stdout.is_empty());
        assert!(!String::from_utf8_lossy(&output.stderr).contains("panicked"));
    }
}

#[test]
fn status_json_preserves_result_and_global_flags() {
    let mut result = status();
    result["configuration"]["state"] = json!("future_state");
    result["subsystems"]["mouse"]["state"] = json!("future_subsystem");
    for args in [
        vec!["--json", "status"],
        vec!["status", "--json"],
        vec!["--verbose", "--json", "status"],
        vec!["status", "--verbose", "--json"],
    ] {
        let fixture = Fixture::new();
        let output = fixture.exchange(&args, Some(&success(&result)), false);
        code(&output, 0);
        assert_eq!(
            serde_json::from_slice::<Value>(&output.stdout).unwrap(),
            result
        );
        if !args.contains(&"--verbose") {
            assert!(output.stderr.is_empty());
        }
        assert!(
            !String::from_utf8_lossy(&output.stderr).contains(fixture.dir.path().to_str().unwrap())
        );
    }
    let fixture = Fixture::new();
    let output = fixture.exchange(&["status"], Some(&success(&result)), false);
    code(&output, 0);
    let text = String::from_utf8(output.stdout).unwrap().to_lowercase();
    assert!(text.contains("unknown"));
    assert!(!text.contains("future_state"));
}

#[test]
fn degraded_status_is_success_and_renders_error() {
    let mut result = status();
    result["configuration"]["state"] = json!("degraded");
    result["configuration"]["error"] =
        json!({"code":"invalid_profile","message":"fixture config failure"});
    for json_output in [false, true] {
        let fixture = Fixture::new();
        let args = if json_output {
            vec!["status", "--json"]
        } else {
            vec!["status"]
        };
        let output = fixture.exchange(&args, Some(&success(&result)), false);
        code(&output, 0);
        if json_output {
            assert_eq!(
                serde_json::from_slice::<Value>(&output.stdout).unwrap(),
                result
            );
        } else {
            let text = String::from_utf8(output.stdout).unwrap();
            assert!(text.to_lowercase().contains("degraded"));
            assert!(text.contains("fixture config failure"));
        }
    }
}

#[test]
fn human_status_renders_every_public_configuration_state() {
    // `degraded` is covered by degraded_status_is_success_and_renders_error;
    // unknown states are covered by status_json_preserves_result_and_global_flags.
    for state in ["defaults", "loaded", "not_loaded"] {
        let mut result = status();
        result["configuration"]["state"] = json!(state);
        let fixture = Fixture::new();
        let output = fixture.exchange(&["status"], Some(&success(&result)), false);
        code(&output, 0);
        let text = String::from_utf8(output.stdout).unwrap();
        assert!(
            text.contains(&format!("Configuration: {state}")),
            "{state}: {text}"
        );
    }
}

#[test]
fn errors_protocol_disconnect_and_timeout_are_sanitized() {
    let error = json!({"code":"future_code","message":"Public failure","details":{"future":42}});
    let response = json!({"version":1,"type":"response","id":1,"status":"error","error":error});
    for args in [
        vec!["status", "--json"],
        vec!["--verbose", "--json", "status"],
    ] {
        let fixture = Fixture::new();
        let output = fixture.exchange(&args, Some(&response.to_string()), false);
        code(&output, 1);
        assert!(output.stdout.is_empty());
        let stderr = std::str::from_utf8(&output.stderr).unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(stderr.lines().last().unwrap()).unwrap(),
            json!({"error":error})
        );
        if !args.contains(&"--verbose") {
            assert_eq!(stderr.lines().count(), 1);
        }
    }
    for reply in [
        "{SECRET malformed}",
        r#"{"version":2,"type":"response","id":1,"status":"ok","result":{}}"#,
        r#"{"version":1,"type":"response","id":2,"status":"ok","result":{}}"#,
        r#"{"version":1,"type":"response","id":1,"status":"ok","result":{}}"#,
        r#"{"version":1,"type":"response","id":1,"status":"future","result":{}}"#,
    ] {
        let fixture = Fixture::new();
        let baseline = fixture.exchange(&["--json", "status"], Some(reply), false);
        code(&baseline, 1);
        let baseline_error: Value = serde_json::from_slice(&baseline.stderr).unwrap();
        let fixture = Fixture::new();
        let output = fixture.exchange(&["--verbose", "--json", "status"], Some(reply), false);
        code(&output, 1);
        assert!(output.stdout.is_empty());
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(!stderr.contains("SECRET"));
        assert!(!stderr.contains(fixture.dir.path().to_str().unwrap()));
        assert_eq!(
            serde_json::from_str::<Value>(stderr.lines().last().unwrap()).unwrap(),
            baseline_error
        );
    }
    let mut wrong = status();
    wrong["daemon"]["protocol_version"] = json!(2);
    let fixture = Fixture::new();
    code(
        &fixture.exchange(&["status"], Some(&success(&wrong)), false),
        1,
    );
    let fixture = Fixture::new();
    code(&fixture.exchange(&["status"], None, false), 3);
    let fixture = Fixture::new();
    let output = fixture.exchange(&["--json", "status"], None, true);
    code(&output, 1);
    assert!(output.stdout.is_empty());
    assert_eq!(
        serde_json::from_slice::<Value>(&output.stderr).unwrap(),
        json!({"error":{"code":"timeout","message":"Daemon communication timed out"}})
    );
}

#[test]
fn daemon_public_error_codes_are_operation_failures_with_details() {
    for error_code in ["permission_denied", "timeout", "invalid_request"] {
        let error = json!({"code":error_code,"message":"Public daemon error","details":{"retry":false,"count":7}});
        let response = json!({"version":1,"type":"response","id":1,"status":"error","error":error});
        for args in [
            vec!["--json", "status"],
            vec!["status", "--verbose", "--json"],
        ] {
            let fixture = Fixture::new();
            let output = fixture.exchange(&args, Some(&response.to_string()), false);
            code(&output, 1);
            assert!(output.stdout.is_empty());
            let stderr = std::str::from_utf8(&output.stderr).unwrap();
            assert_eq!(
                serde_json::from_str::<Value>(stderr.lines().last().unwrap()).unwrap(),
                json!({"error":error})
            );
            if !args.contains(&"--verbose") {
                assert_eq!(stderr.lines().count(), 1);
            }
        }
    }
}

#[test]
fn missing_and_refused_daemon_do_not_create_socket() {
    for refused in [false, true] {
        let fixture = Fixture::new();
        if refused {
            drop(std::os::unix::net::UnixListener::bind(&fixture.socket).unwrap());
        }
        let output = fixture.run(["--json", "status"]);
        code(&output, 3);
        assert!(output.stdout.is_empty());
        assert_eq!(fixture.socket.exists(), refused);
        assert!(
            !String::from_utf8_lossy(&output.stderr).contains(fixture.dir.path().to_str().unwrap())
        );
    }
}

#[cfg(target_os = "linux")]
#[test]
fn local_and_status_commands_do_not_open_config_or_profile_files() {
    use std::{
        ffi::CString,
        fs,
        io::Read,
        os::fd::{AsRawFd, FromRawFd},
        os::unix::ffi::OsStrExt,
    };

    unsafe extern "C" {
        fn inotify_init1(flags: i32) -> i32;
        fn inotify_add_watch(fd: i32, path: *const i8, mask: u32) -> i32;
    }
    const IN_NONBLOCK: i32 = 0o4000;
    const IN_CLOEXEC: i32 = 0o2000000;
    const IN_ACCESS: u32 = 0x00000001;
    const IN_OPEN: u32 = 0x00000020;
    let fixture = Fixture::new();
    let config = fixture.dir.path().join("config/rigctl");
    let profiles = config.join("profiles");
    fs::create_dir_all(&profiles).unwrap();
    let config_file = config.join("config.toml");
    let profile_file = profiles.join("sentinel.toml");
    fs::write(&config_file, "sentinel").unwrap();
    fs::write(&profile_file, "sentinel").unwrap();
    // SAFETY: inotify_init1 has no pointer arguments; a successful descriptor is uniquely owned below.
    let fd = unsafe { inotify_init1(IN_NONBLOCK | IN_CLOEXEC) };
    assert!(
        fd >= 0,
        "inotify_init1: {}",
        std::io::Error::last_os_error()
    );
    // SAFETY: fd is freshly returned by inotify_init1 and ownership transfers to File.
    let mut watcher = unsafe { fs::File::from_raw_fd(fd) };
    for path in [&config, &profiles, &config_file, &profile_file] {
        let name = CString::new(path.as_os_str().as_bytes()).unwrap();
        // SAFETY: name is a live NUL-terminated path and watcher owns a valid inotify descriptor.
        let result =
            unsafe { inotify_add_watch(watcher.as_raw_fd(), name.as_ptr(), IN_ACCESS | IN_OPEN) };
        assert!(
            result >= 0,
            "watch {path:?}: {}",
            std::io::Error::last_os_error()
        );
    }
    code(&fixture.run(["version"]), 0);
    code(&fixture.run(["--help"]), 0);
    code(&fixture.run(["status"]), 3);
    code(
        &fixture.exchange(&["status", "--json"], Some(&success(&status())), false),
        0,
    );
    let mut events = [0; 4096];
    match watcher.read(&mut events) {
        Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {}
        Ok(0) => {}
        Ok(n) => panic!("CLI opened or read a watched config/profile path ({n} event bytes)"),
        Err(error) => panic!("read inotify events: {error}"),
    }
}

#[test]
fn unavailable_status_does_not_invoke_daemon_or_service_commands() {
    use std::{fs, os::unix::fs::PermissionsExt};
    let fixture = Fixture::new();
    let bin = fixture.dir.path().join("bin");
    fs::create_dir(&bin).unwrap();
    let marker = fixture.dir.path().join("invoked");
    for name in ["rigctld", "systemctl", "service"] {
        let path = bin.join(name);
        fs::write(
            &path,
            format!("#!/bin/sh\nprintf invoked > '{}'\n", marker.display()),
        )
        .unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
    }
    let mut command = fixture.command(["status"]);
    command.env("PATH", &bin);
    let output = process::TestChild::spawn(&mut command).wait_output("unavailable daemon");
    code(&output, 3);
    assert!(!marker.exists());
    assert!(!fixture.socket.exists());
}
