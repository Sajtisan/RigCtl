//! F04 startup loading: one bounded, read-only snapshot with honest
//! classification. No document contents, source errors or private paths cross
//! the public boundary, and loading never writes.

use std::{
    ffi::CString,
    fs::{self, File, Metadata, OpenOptions},
    io,
    os::unix::{ffi::OsStrExt, fs::symlink},
    path::{Path, PathBuf},
};

use rigctl_ipc::{
    ConfigurationState, ProfileReferenceState,
    error_codes::{INTERNAL_ERROR, INVALID_PROFILE, INVALID_VALUE, PERMISSION_DENIED, TIMEOUT},
};
use rigctld::{
    paths::RigCtlPaths,
    startup::{
        DocumentIo, MAX_DOCUMENT_BYTES, StartupConfiguration, load_configuration, load_with,
    },
};
use tempfile::{TempDir, tempdir};

fn paths_in(temp: &TempDir) -> RigCtlPaths {
    RigCtlPaths::from_env(|name| match name {
        "XDG_CONFIG_HOME" => Some(temp.path().join("config").into_os_string()),
        "XDG_STATE_HOME" => Some(temp.path().join("state").into_os_string()),
        "XDG_RUNTIME_DIR" => Some(temp.path().join("runtime").into_os_string()),
        _ => None,
    })
}

fn config_dir(temp: &TempDir) -> PathBuf {
    temp.path().join("config/rigctl")
}

fn write_global(temp: &TempDir, source: &str) -> PathBuf {
    fs::create_dir_all(config_dir(temp)).unwrap();
    let path = config_dir(temp).join("config.toml");
    fs::write(&path, source).unwrap();
    path
}

fn write_mouse(temp: &TempDir, name: &str, source: &str) -> PathBuf {
    let directory = config_dir(temp).join("profiles/mouse");
    fs::create_dir_all(&directory).unwrap();
    let path = directory.join(format!("{name}.toml"));
    fs::write(&path, source).unwrap();
    path
}

fn mouse_reference_source(name: &str) -> String {
    format!("schema_version = 1\n[mouse]\ndefault_profile = '{name}'\n")
}

fn reason(error: rigctl_ipc::RigCtlError, code: &str, reason: &str) {
    assert_eq!(error.code, code);
    assert_eq!(error.details.unwrap()["reason"], reason);
}

#[test]
fn absent_global_configuration_is_defaults_with_absent_references_and_no_files() {
    let temp = tempdir().unwrap();
    let configuration = load_configuration(&paths_in(&temp));
    assert_eq!(configuration, StartupConfiguration::Defaults);
    let status = configuration.status();
    assert_eq!(status.state, ConfigurationState::Defaults);
    assert!(status.error.is_none());
    let references = status.profile_references.expect("absence is knowable");
    for reference in [&references.mouse, &references.keyboard, &references.audio] {
        assert!(reference.name.is_none());
        assert_eq!(reference.state, ProfileReferenceState::NotConfigured);
    }
    // Absence never creates a directory or a document.
    assert!(!temp.path().join("config").exists());
    assert!(!temp.path().join("state").exists());
}

#[test]
fn valid_documents_are_loaded_with_classified_references() {
    let temp = tempdir().unwrap();
    write_global(&temp, "schema_version = 1\n");
    let minimal = load_configuration(&paths_in(&temp));
    assert!(matches!(minimal, StartupConfiguration::Loaded(_)));
    let status = minimal.status();
    assert_eq!(status.state, ConfigurationState::Loaded);
    let references = status.profile_references.expect("references are knowable");
    for reference in [&references.mouse, &references.keyboard, &references.audio] {
        assert_eq!(reference.state, ProfileReferenceState::NotConfigured);
    }

    let temp = tempdir().unwrap();
    write_global(
        &temp,
        "schema_version = 1\n[mouse]\ndefault_profile = 'gaming'\n[keyboard]\n\
         default_profile = 'typing'\n[audio]\ndefault_profile = 'music'\n",
    );
    write_mouse(
        &temp,
        "gaming",
        "schema_version = 1\ndpi = 800\npolling_rate = 1000\n",
    );
    let configuration = load_configuration(&paths_in(&temp));
    let StartupConfiguration::Loaded(config) = &configuration else {
        panic!("expected a loaded snapshot, got {configuration:?}")
    };
    assert_eq!(
        config.mouse.default_profile.as_ref().unwrap().as_str(),
        "gaming"
    );
    let status = configuration.status();
    assert_eq!(status.state, ConfigurationState::Loaded);
    let references = status.profile_references.unwrap();
    assert_eq!(references.mouse.name.as_deref(), Some("gaming"));
    assert_eq!(
        references.mouse.state,
        ProfileReferenceState::StructurallyValid
    );
    assert_eq!(references.keyboard.name.as_deref(), Some("typing"));
    assert_eq!(references.keyboard.state, ProfileReferenceState::Deferred);
    assert_eq!(references.audio.name.as_deref(), Some("music"));
    assert_eq!(references.audio.state, ProfileReferenceState::Deferred);
}

#[test]
fn failing_mouse_references_degrade_but_retain_the_global_snapshot() {
    for (document, expected) in [
        (None, "absent"),
        (Some("schema_version = 1"), "missing_field"),
        (Some("not a document"), "malformed_toml"),
    ] {
        let temp = tempdir().unwrap();
        write_global(&temp, &mouse_reference_source("gaming"));
        if let Some(document) = document {
            write_mouse(&temp, "gaming", document);
        }
        let configuration = load_configuration(&paths_in(&temp));
        let status = configuration.status();
        assert_eq!(status.state, ConfigurationState::Degraded);
        let references = status
            .profile_references
            .expect("the global document parsed");
        assert_eq!(references.mouse.name.as_deref(), Some("gaming"));
        assert_eq!(references.mouse.state, ProfileReferenceState::Invalid);
        let StartupConfiguration::Degraded { config, error } = configuration else {
            panic!("degraded status must come from the degraded variant")
        };
        // The valid global snapshot is retained; no other profile is substituted.
        assert!(config.is_some());
        reason(error, INVALID_PROFILE, expected);
    }
}

#[test]
fn unusable_global_documents_degrade_without_knowable_references() {
    for source in [
        "not a document",
        "schema_version = 2",
        "schema_version = 'one'",
        "schema_version = 1\nunknown = 3",
    ] {
        let temp = tempdir().unwrap();
        write_global(&temp, source);
        let configuration = load_configuration(&paths_in(&temp));
        let status = configuration.status();
        assert_eq!(status.state, ConfigurationState::Degraded, "{source:?}");
        // The configured names are unknowable, not absent.
        assert!(status.profile_references.is_none());
        let StartupConfiguration::Degraded { config, error } = configuration else {
            panic!("degraded status must come from the degraded variant")
        };
        assert!(config.is_none());
        assert_eq!(error.code, INVALID_VALUE);
        assert!(error.details.is_some());
    }
}

#[test]
fn invalid_utf8_documents_degrade_without_exposing_contents() {
    let temp = tempdir().unwrap();
    let path = write_global(&temp, "");
    fs::write(&path, [0xff, 0xfe, 0xfd]).unwrap();
    let configuration = load_configuration(&paths_in(&temp));
    let StartupConfiguration::Degraded { config, error } = configuration else {
        panic!("invalid UTF-8 must degrade")
    };
    assert!(config.is_none());
    reason(error, INVALID_VALUE, "invalid_utf8");
}

#[test]
fn unresolvable_bases_degrade_without_requiring_home() {
    // No XDG values and no HOME at all: the outcome stays honest.
    let paths = RigCtlPaths::from_env(|_| None);
    let configuration = load_configuration(&paths);
    let status = configuration.status();
    assert_eq!(status.state, ConfigurationState::Degraded);
    assert!(status.profile_references.is_none());
    let StartupConfiguration::Degraded { config, error } = configuration else {
        panic!("an unresolvable base must degrade")
    };
    assert!(config.is_none());
    assert_eq!(error.code, INTERNAL_ERROR);
    assert!(error.details.is_none());
}

#[test]
fn startup_reads_fail_exactly_one_byte_over_the_document_limit() {
    for (size, expected) in [
        (MAX_DOCUMENT_BYTES, "malformed_toml"),
        (MAX_DOCUMENT_BYTES + 1, "oversized_document"),
    ] {
        let temp = tempdir().unwrap();
        let path = write_global(&temp, "");
        fs::write(&path, vec![b'x'; size]).unwrap();
        let configuration = load_configuration(&paths_in(&temp));
        let StartupConfiguration::Degraded { config, error } = configuration else {
            panic!("expected a degraded snapshot at {size} bytes")
        };
        assert!(config.is_none());
        reason(error, INVALID_VALUE, expected);
    }
    // The same cap independently bounds the referenced mouse document.
    let temp = tempdir().unwrap();
    write_global(&temp, &mouse_reference_source("gaming"));
    let profile = write_mouse(&temp, "gaming", "");
    fs::write(&profile, vec![b'x'; MAX_DOCUMENT_BYTES + 1]).unwrap();
    let configuration = load_configuration(&paths_in(&temp));
    let StartupConfiguration::Degraded { config, error } = configuration else {
        panic!("expected a degraded snapshot from the oversized profile")
    };
    // The global document parsed; only the reference failed. Document failures
    // on a referenced profile are invalid profiles.
    assert!(config.is_some());
    reason(error, INVALID_PROFILE, "oversized_document");
}

#[test]
fn nonregular_entries_fail_controlled_and_cannot_hang_startup() {
    let temp = tempdir().unwrap();
    let directory = config_dir(&temp);
    fs::create_dir_all(directory.join("config.toml")).unwrap();
    let configuration = load_configuration(&paths_in(&temp));
    let StartupConfiguration::Degraded { config, error } = configuration else {
        panic!("a directory must degrade")
    };
    assert!(config.is_none());
    reason(error, INVALID_VALUE, "nonregular_file");

    // Completing this case at all proves a FIFO cannot block startup.
    let temp = tempdir().unwrap();
    let path = write_global(&temp, "");
    fs::remove_file(&path).unwrap();
    let name = CString::new(path.as_os_str().as_bytes()).unwrap();
    // SAFETY: name is a live NUL-terminated path and mkfifo takes no other pointers.
    assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
    let configuration = load_configuration(&paths_in(&temp));
    let StartupConfiguration::Degraded { error, .. } = configuration else {
        panic!("a FIFO must degrade")
    };
    reason(error, INVALID_VALUE, "nonregular_file");
}

#[test]
fn dangling_final_symlinks_degrade_rather_than_read_as_absent() {
    let temp = tempdir().unwrap();
    let directory = config_dir(&temp);
    fs::create_dir_all(&directory).unwrap();
    symlink("missing-referent", directory.join("config.toml")).unwrap();
    let configuration = load_configuration(&paths_in(&temp));
    let StartupConfiguration::Degraded { config, error } = configuration else {
        panic!("a dangling symlink must degrade")
    };
    assert!(config.is_none());
    reason(error, INVALID_VALUE, "dangling_entry");
}

#[test]
fn regular_symlinks_to_documents_load() {
    let temp = tempdir().unwrap();
    let real = temp.path().join("real-config.toml");
    fs::write(&real, "schema_version = 1").unwrap();
    let directory = config_dir(&temp);
    fs::create_dir_all(&directory).unwrap();
    symlink(&real, directory.join("config.toml")).unwrap();
    let configuration = load_configuration(&paths_in(&temp));
    assert!(matches!(configuration, StartupConfiguration::Loaded(_)));
}

#[test]
fn deferred_namespaces_are_never_read_even_when_malformed() {
    let temp = tempdir().unwrap();
    write_global(
        &temp,
        "schema_version = 1\n[mouse]\ndefault_profile = 'gaming'\n[keyboard]\n\
         default_profile = 'typing'\n[audio]\ndefault_profile = 'music'\n",
    );
    write_mouse(
        &temp,
        "gaming",
        "schema_version = 1\ndpi = 800\npolling_rate = 1000\n",
    );
    let keyboard = config_dir(&temp).join("profiles/keyboard");
    fs::create_dir_all(&keyboard).unwrap();
    fs::write(keyboard.join("typing.toml"), "not a document").unwrap();
    let audio = config_dir(&temp).join("profiles/audio");
    fs::create_dir_all(&audio).unwrap();
    fs::write(audio.join("music.toml"), "also not a document").unwrap();

    let configuration = load_configuration(&paths_in(&temp));
    let status = configuration.status();
    assert_eq!(status.state, ConfigurationState::Loaded);
    let references = status.profile_references.unwrap();
    assert_eq!(references.keyboard.state, ProfileReferenceState::Deferred);
    assert_eq!(references.audio.state, ProfileReferenceState::Deferred);
    // The deliberately malformed documents are still there, unread.
    assert_eq!(
        fs::read_to_string(keyboard.join("typing.toml")).unwrap(),
        "not a document"
    );
    assert_eq!(
        fs::read_to_string(audio.join("music.toml")).unwrap(),
        "also not a document"
    );
}

/// Deterministic open failure; the document never needs to exist on disk.
struct FailingOpen(io::ErrorKind);

impl DocumentIo for FailingOpen {
    fn open(&self, _: &Path) -> io::Result<File> {
        Err(io::Error::from(self.0))
    }

    fn entry(&self, _: &Path) -> io::Result<Metadata> {
        Err(io::Error::from(io::ErrorKind::NotFound))
    }

    fn read_bounded(&self, _: &mut File, _: u64) -> io::Result<Vec<u8>> {
        unreachable!("classification happens before any read")
    }
}

/// Deterministic mid-read failure against a real opened document.
struct FailingRead(io::ErrorKind);

impl DocumentIo for FailingRead {
    fn open(&self, path: &Path) -> io::Result<File> {
        OpenOptions::new().read(true).open(path)
    }

    fn entry(&self, path: &Path) -> io::Result<Metadata> {
        fs::symlink_metadata(path)
    }

    fn read_bounded(&self, _: &mut File, _: u64) -> io::Result<Vec<u8>> {
        Err(io::Error::from(self.0))
    }
}

#[test]
fn injected_failures_classify_without_filesystem_assumptions() {
    // A genuine `NotFound` open with no entry still means defaults.
    let temp = tempdir().unwrap();
    let configuration = load_with(&FailingOpen(io::ErrorKind::NotFound), &paths_in(&temp));
    assert_eq!(configuration, StartupConfiguration::Defaults);

    for (kind, code) in [
        (io::ErrorKind::PermissionDenied, PERMISSION_DENIED),
        (io::ErrorKind::TimedOut, TIMEOUT),
        (io::ErrorKind::ConnectionReset, INVALID_VALUE),
    ] {
        let temp = tempdir().unwrap();
        let configuration = load_with(&FailingOpen(kind), &paths_in(&temp));
        let StartupConfiguration::Degraded { config, error } = configuration else {
            panic!("an injected {kind:?} open must degrade")
        };
        assert!(config.is_none());
        assert_eq!(error.code, code);
    }

    let temp = tempdir().unwrap();
    write_global(&temp, "schema_version = 1\n");
    for (kind, code) in [
        (io::ErrorKind::PermissionDenied, PERMISSION_DENIED),
        (io::ErrorKind::TimedOut, TIMEOUT),
        (io::ErrorKind::InvalidInput, INVALID_VALUE),
    ] {
        let configuration = load_with(&FailingRead(kind), &paths_in(&temp));
        let StartupConfiguration::Degraded { config, error } = configuration else {
            panic!("an injected {kind:?} read failure must degrade")
        };
        assert!(config.is_none());
        reason(error, code, "read_failed");
    }
}

#[test]
fn runtime_only_snapshots_report_not_loaded_with_null_references() {
    let status = StartupConfiguration::NotLoaded.status();
    assert_eq!(status.state, ConfigurationState::NotLoaded);
    assert!(status.error.is_none());
    assert!(status.profile_references.is_none());
}
