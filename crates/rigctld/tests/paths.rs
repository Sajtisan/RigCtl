use std::{ffi::OsString, fs, os::unix::ffi::OsStringExt, path::Path};

use rigctl_ipc::error_codes;
use rigctld::paths::{ProfileKind, RigCtlPaths};

fn paths(values: &[(&str, &str)]) -> RigCtlPaths {
    RigCtlPaths::from_env(|name| {
        values
            .iter()
            .find(|(key, _)| *key == name)
            .map(|(_, value)| OsString::from(value))
    })
}

#[test]
fn explicit_xdg_bases_need_no_home() {
    let paths = paths(&[
        ("XDG_CONFIG_HOME", "/custom/config"),
        ("XDG_STATE_HOME", "/custom/state"),
        ("XDG_RUNTIME_DIR", "/custom/runtime"),
        ("HOME", "relative/ignored"),
    ]);
    assert_eq!(
        paths.config_dir().unwrap(),
        Path::new("/custom/config/rigctl")
    );
    assert_eq!(
        paths.config_file().unwrap(),
        Path::new("/custom/config/rigctl/config.toml")
    );
    assert_eq!(
        paths.state_dir().unwrap(),
        Path::new("/custom/state/rigctl")
    );
    assert_eq!(
        paths.runtime_dir().unwrap(),
        Path::new("/custom/runtime/rigctl")
    );
    assert_eq!(
        paths.socket_path().unwrap(),
        Path::new("/custom/runtime/rigctl/rigctld.sock")
    );
}

#[test]
fn unset_empty_and_relative_xdg_values_use_home_fallbacks() {
    for value in [None, Some(""), Some("relative/base"), Some("~/base")] {
        let mut values = vec![("HOME", "/home/test-user")];
        if let Some(value) = value {
            values.extend([("XDG_CONFIG_HOME", value), ("XDG_STATE_HOME", value)]);
        }
        let paths = paths(&values);
        assert_eq!(
            paths.config_dir().unwrap(),
            Path::new("/home/test-user/.config/rigctl")
        );
        assert_eq!(
            paths.state_dir().unwrap(),
            Path::new("/home/test-user/.local/state/rigctl")
        );
        assert_eq!(
            paths.config_file().unwrap(),
            Path::new("/home/test-user/.config/rigctl/config.toml")
        );
    }
}

#[test]
fn missing_empty_and_relative_home_fail_only_when_needed() {
    for home in [None, Some(""), Some("relative/home")] {
        let mut values = vec![("XDG_RUNTIME_DIR", "/run/user/1000")];
        if let Some(home) = home {
            values.push(("HOME", home));
        }
        let paths = paths(&values);
        for error in [
            paths.config_dir().unwrap_err(),
            paths.state_dir().unwrap_err(),
            paths.config_file().unwrap_err(),
            paths.profile_dir(ProfileKind::Mouse).unwrap_err(),
        ] {
            assert_eq!(error.code, error_codes::INTERNAL_ERROR);
            assert!(error.message.contains("HOME"));
            assert!(error.details.is_none());
        }
        assert_eq!(
            paths.socket_path().unwrap(),
            Path::new("/run/user/1000/rigctl/rigctld.sock")
        );
    }
}

#[test]
fn invalid_runtime_has_no_home_fallback() {
    for runtime in [None, Some(""), Some("relative/runtime")] {
        let mut values = vec![("HOME", "/home/test-user")];
        if let Some(runtime) = runtime {
            values.push(("XDG_RUNTIME_DIR", runtime));
        }
        let paths = paths(&values);
        for error in [
            paths.runtime_dir().unwrap_err(),
            paths.socket_path().unwrap_err(),
        ] {
            assert_eq!(error.code, error_codes::INTERNAL_ERROR);
            assert!(error.message.contains("XDG_RUNTIME_DIR"));
        }
        assert!(paths.config_dir().is_ok());
        assert!(paths.state_dir().is_ok());
    }
}

#[test]
fn config_and_state_are_independently_resolved() {
    let config_only = paths(&[("XDG_CONFIG_HOME", "/config")]);
    assert!(config_only.config_file().is_ok());
    assert!(config_only.state_dir().is_err());
    let state_only = paths(&[("XDG_STATE_HOME", "/state")]);
    assert!(state_only.state_dir().is_ok());
    assert!(state_only.config_file().is_err());
}

#[test]
fn profiles_live_beneath_configuration() {
    for values in [
        vec![("XDG_CONFIG_HOME", "/config")],
        vec![("HOME", "/home/user")],
    ] {
        let paths = paths(&values);
        for (kind, name) in [
            (ProfileKind::Mouse, "mouse"),
            (ProfileKind::Keyboard, "keyboard"),
            (ProfileKind::Audio, "audio"),
        ] {
            assert_eq!(
                paths.profile_dir(kind).unwrap(),
                paths.config_dir().unwrap().join("profiles").join(name)
            );
        }
    }
}

#[test]
fn injected_runtime_directory_is_used_directly() {
    assert_eq!(
        RigCtlPaths::socket_path_in("/test/rigctl"),
        Path::new("/test/rigctl/rigctld.sock")
    );
}

#[test]
fn non_utf8_absolute_paths_are_preserved() {
    let base = OsString::from_vec(b"/tmp/non-utf8-\xff".to_vec());
    let paths = RigCtlPaths::from_env(|_| Some(base.clone()));
    let expected = Path::new(&base).join("rigctl");
    assert_eq!(paths.config_dir().unwrap(), expected);
    assert_eq!(paths.state_dir().unwrap(), expected);
    assert_eq!(paths.runtime_dir().unwrap(), expected);
}

#[test]
fn resolution_does_not_create_or_modify_filesystem_objects() {
    let temp = tempfile::tempdir().unwrap();
    let blocker = temp.path().join("base-file");
    fs::write(&blocker, "keep me").unwrap();
    let mode = fs::metadata(&blocker).unwrap().permissions();
    // A base need not exist or even be a directory: filesystem validation belongs
    // to the operation that eventually opens or creates files, not resolution.
    for base in [temp.path().join("absent"), blocker.clone()] {
        let paths = RigCtlPaths::from_env(|_| Some(base.clone().into_os_string()));
        paths.config_dir().unwrap();
        paths.config_file().unwrap();
        paths.state_dir().unwrap();
        paths.runtime_dir().unwrap();
        paths.socket_path().unwrap();
        for kind in [
            ProfileKind::Mouse,
            ProfileKind::Keyboard,
            ProfileKind::Audio,
        ] {
            paths.profile_dir(kind).unwrap();
        }
    }
    assert_eq!(fs::read_dir(temp.path()).unwrap().count(), 1);
    assert_eq!(fs::read(&blocker).unwrap(), b"keep me");
    assert_eq!(fs::metadata(&blocker).unwrap().permissions(), mode);
}
