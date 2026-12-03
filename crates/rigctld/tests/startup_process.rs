//! F04 process evidence: the real daemon loads one startup snapshot, serves it
//! without touching files again, and a clean restart observes edits. No
//! configuration or state file is ever created, replaced or rewritten.

#[path = "support/daemon.rs"]
mod daemon;
use daemon::TestChild;

use std::{
    ffi::CString,
    fs::{self, File},
    io::{BufRead, BufReader, Read, Write},
    os::fd::{AsRawFd, FromRawFd},
    os::unix::{ffi::OsStrExt, fs::MetadataExt, net::UnixStream},
    path::{Path, PathBuf},
    process::Output,
    time::{Duration, SystemTime},
};

use serde_json::{Value, json};
use tempfile::{TempDir, tempdir};

const DEADLINE: Duration = Duration::from_secs(5);
const CONFIG: &str = "schema_version = 1\n[mouse]\ndefault_profile = 'gaming'\n[keyboard]\n\
                       default_profile = 'typing'\n[audio]\ndefault_profile = 'music'\n";
const MOUSE: &str = "schema_version = 1\ndpi = 800\npolling_rate = 1000\n";

/// A daemon child bound to a test-owned environment, so files can be prepared
/// before startup and the same environment can be restarted in place.
struct Daemon {
    child: TestChild,
    socket: PathBuf,
}

impl Daemon {
    fn start(temp: &TempDir) -> Self {
        let mut command = daemon::command(temp.path());
        Self {
            child: TestChild::spawn(&mut command),
            socket: daemon::socket_path(temp.path()),
        }
    }

    fn wait_ready(&mut self) {
        daemon::wait_ready(&mut self.child, &self.socket);
    }

    /// The configuration object of a successful status reply. A degraded
    /// daemon still answers; degradation lives in the result, not an error.
    fn configuration(&mut self) -> Value {
        let stream = UnixStream::connect(&self.socket).unwrap();
        stream.set_read_timeout(Some(DEADLINE)).unwrap();
        stream.set_write_timeout(Some(DEADLINE)).unwrap();
        let mut client = BufReader::new(stream);
        let mut request = serde_json::to_vec(&json!({
            "version": 1, "type": "request", "id": 9,
            "method": "system.status", "params": {}
        }))
        .unwrap();
        request.push(b'\n');
        client.get_mut().write_all(&request).unwrap();
        let mut line = String::new();
        assert!(client.read_line(&mut line).unwrap() > 0, "missing response");
        let reply: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(reply["type"], "response", "{reply}");
        assert_eq!(reply["status"], "ok", "{reply}");
        reply["result"]["configuration"].clone()
    }

    fn stop(&mut self) -> Output {
        daemon::stop(&mut self.child, &self.socket)
    }
}

/// Writes a complete, valid environment: a global document with all three
/// references, one valid mouse profile, and deliberately malformed keyboard
/// and audio documents that must never be opened.
fn prepare(temp: &TempDir) -> Vec<PathBuf> {
    let config_dir = temp.path().join("config/rigctl");
    for kind in ["mouse", "keyboard", "audio"] {
        fs::create_dir_all(config_dir.join("profiles").join(kind)).unwrap();
    }
    let global = config_dir.join("config.toml");
    fs::write(&global, CONFIG).unwrap();
    let mouse = config_dir.join("profiles/mouse/gaming.toml");
    fs::write(&mouse, MOUSE).unwrap();
    let keyboard = config_dir.join("profiles/keyboard/typing.toml");
    fs::write(&keyboard, "deliberately not a document").unwrap();
    let audio = config_dir.join("profiles/audio/music.toml");
    fs::write(&audio, "deliberately not a document").unwrap();
    vec![global, mouse, keyboard, audio]
}

#[derive(Debug, PartialEq)]
struct FileState {
    contents: String,
    inode: u64,
    mode: u32,
    modified: SystemTime,
}

fn state_of(path: &Path) -> FileState {
    let metadata = fs::metadata(path).unwrap();
    FileState {
        contents: fs::read_to_string(path).unwrap(),
        inode: metadata.ino(),
        mode: metadata.mode(),
        modified: metadata.modified().unwrap(),
    }
}

fn tree(root: &Path) -> Vec<String> {
    fn walk(directory: &Path, prefix: &Path, entries: &mut Vec<String>) {
        for entry in fs::read_dir(directory).unwrap() {
            let entry = entry.unwrap();
            let name = entry.file_name().to_string_lossy().into_owned();
            let relative = prefix.join(&name);
            entries.push(relative.display().to_string());
            if entry.file_type().unwrap().is_dir() {
                walk(&entry.path(), &relative, entries);
            }
        }
    }
    let mut entries = Vec::new();
    walk(root, Path::new(""), &mut entries);
    entries.sort();
    entries
}

#[test]
fn repeated_status_and_clean_restart_preserve_existing_files() {
    let temp = tempdir().unwrap();
    let files = prepare(&temp);
    let before: Vec<_> = files.iter().map(|path| state_of(path)).collect();
    let initial_tree = tree(temp.path());

    let mut daemon = Daemon::start(&temp);
    daemon.wait_ready();
    let first = daemon.configuration();
    assert_eq!(first["state"], "loaded");
    assert_eq!(first["error"], Value::Null);
    assert_eq!(
        first["profile_references"]["mouse"]["state"],
        "structurally_valid"
    );
    assert_eq!(first["profile_references"]["keyboard"]["state"], "deferred");
    assert_eq!(first["profile_references"]["audio"]["state"], "deferred");
    // Repeated queries are served from the snapshot without reopening files.
    assert_eq!(daemon.configuration(), first);

    daemon.stop();
    let mut daemon = Daemon::start(&temp);
    daemon.wait_ready();
    let restarted = daemon.configuration();
    assert_eq!(restarted["state"], "loaded");
    assert_eq!(daemon.configuration(), restarted);
    daemon.stop();

    for (path, before) in files.iter().zip(&before) {
        assert_eq!(&state_of(path), before, "{}", path.display());
    }
    // Nothing appeared or vanished except the daemon's own runtime directory.
    let mut expected = initial_tree;
    expected.extend(["runtime", "runtime/rigctl"].map(str::to_owned));
    expected.sort();
    assert_eq!(tree(temp.path()), expected);
}

#[test]
fn startup_snapshot_survives_edits_and_restart_observes_them() {
    let temp = tempdir().unwrap();
    prepare(&temp);
    let config = temp.path().join("config/rigctl/config.toml");

    let mut daemon = Daemon::start(&temp);
    daemon.wait_ready();
    let before = daemon.configuration();
    assert_eq!(before["state"], "loaded");
    assert_eq!(before["profile_references"]["mouse"]["name"], "gaming");

    // An edit after startup cannot mutate the published snapshot.
    fs::write(
        &config,
        "schema_version = 1\n[mouse]\ndefault_profile = 'silent'\n",
    )
    .unwrap();
    assert_eq!(daemon.configuration(), before);
    daemon.stop();

    let mut daemon = Daemon::start(&temp);
    daemon.wait_ready();
    let after = daemon.configuration();
    assert_eq!(after["state"], "degraded");
    assert_eq!(after["error"]["code"], "invalid_profile");
    assert_eq!(after["profile_references"]["mouse"]["name"], "silent");
    assert_eq!(after["profile_references"]["mouse"]["state"], "invalid");
    // The degraded daemon remains fully queryable.
    assert_eq!(daemon.configuration(), after);
    daemon.stop();
}

#[test]
fn deferred_namespaces_are_never_opened_by_the_daemon() {
    let temp = tempdir().unwrap();
    prepare(&temp);
    let keyboard = temp.path().join("config/rigctl/profiles/keyboard");
    let audio = temp.path().join("config/rigctl/profiles/audio");

    // SAFETY: inotify_init1 has no pointer arguments; a successful descriptor
    // is uniquely owned below.
    let descriptor = unsafe { libc::inotify_init1(libc::IN_NONBLOCK | libc::IN_CLOEXEC) };
    assert!(
        descriptor >= 0,
        "inotify_init1: {}",
        std::io::Error::last_os_error()
    );
    // SAFETY: the descriptor is valid and each name is a live NUL-terminated path.
    let mut watcher = unsafe { File::from_raw_fd(descriptor) };
    for path in [&keyboard, &audio] {
        let name = CString::new(path.as_os_str().as_bytes()).unwrap();
        // SAFETY: name is live for the call and watcher owns a valid descriptor.
        let result = unsafe {
            libc::inotify_add_watch(
                watcher.as_raw_fd(),
                name.as_ptr(),
                libc::IN_ACCESS | libc::IN_OPEN,
            )
        };
        assert!(
            result >= 0,
            "watch {path:?}: {}",
            std::io::Error::last_os_error()
        );
    }

    let mut daemon = Daemon::start(&temp);
    daemon.wait_ready();
    let configuration = daemon.configuration();
    assert_eq!(configuration["state"], "loaded");
    assert_eq!(
        configuration["profile_references"]["keyboard"]["state"],
        "deferred"
    );
    daemon.stop();
    let mut daemon = Daemon::start(&temp);
    daemon.wait_ready();
    assert_eq!(daemon.configuration(), configuration);
    daemon.stop();

    let mut events = [0; 4096];
    match watcher.read(&mut events) {
        Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {}
        Ok(0) => {}
        Ok(count) => panic!("daemon opened a deferred namespace ({count} event bytes)"),
        Err(error) => panic!("read inotify events: {error}"),
    }
    // Watching never replaced the malformed deferred entries.
    assert!(keyboard.join("typing.toml").is_file());
    assert!(audio.join("music.toml").is_file());
}
