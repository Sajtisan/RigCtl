//! Intentional whole-document replacement, independent of startup and read paths.
//!
//! Linux rename provides atomic visibility, not a power-loss durability promise.
//! Parents must exist and be controlled by the user; concurrent writers are not locked.

use std::{
    fs::{self, File},
    io::{self, Write},
    os::fd::IntoRawFd,
    path::Path,
};

use rigctl_ipc::{RigCtlError, error_codes};
use serde_json::Value;
use tempfile::NamedTempFile;

use crate::{
    config::{parse_config, parse_mouse_profile},
    paths::{ProfileKind, RigCtlPaths},
    profile_name::ProfileName,
};

/// Validate and intentionally replace the complete global TOML document.
/// No directories are created; the new inode has private `0600` permissions.
pub fn replace_config(paths: &RigCtlPaths, source: &str) -> Result<(), RigCtlError> {
    parse_config(source)?;
    replace(&paths.config_file()?, source, "config", &SystemIo)
}

/// Filename identity comes exclusively from the validated name, never the document.
pub fn replace_mouse_profile(
    paths: &RigCtlPaths,
    name: &ProfileName,
    source: &str,
) -> Result<(), RigCtlError> {
    parse_mouse_profile(&format!("{}.toml", name.as_str()), source)?;
    replace(
        &paths.profile_file(ProfileKind::Mouse, name)?,
        source,
        "mouse_profile",
        &SystemIo,
    )
}

// Schema owners validate before calling this reusable storage sequence. Keep it
// private so callers cannot bypass the public schema boundaries with arbitrary paths.
fn replace(
    target: &Path,
    source: &str,
    document: &'static str,
    operations: &impl ReplacementIo,
) -> Result<(), RigCtlError> {
    // Prepare the complete owned replacement before touching the filesystem.
    let contents = source.as_bytes().to_vec();
    let failure = |operation, error| persistence_error(document, operation, error);
    let directory = target
        .parent()
        .ok_or_else(|| failure("create_temporary", io::Error::other("target has no parent")))?;
    let temporary = operations
        .create(directory)
        .map_err(|error| failure("create_temporary", error))?;
    // TempPath owns best-effort unlink on every early return, including after
    // ownership of the File is transferred into the checked close operation.
    let (mut file, mut temporary_path) = temporary.into_parts();
    operations
        .write(&mut file, &contents)
        .map_err(|error| failure("write", error))?;
    operations
        .flush(&mut file)
        .map_err(|error| failure("flush", error))?;
    operations
        .close(file)
        .map_err(|error| failure("close", error))?;
    operations
        .rename(&temporary_path, target)
        .map_err(|error| failure("rename", error))?;
    // Rename consumed the entry; do not unlink a later occupant of that name.
    temporary_path.disable_cleanup(true);
    Ok(())
}

fn persistence_error(
    document: &'static str,
    operation: &'static str,
    error: io::Error,
) -> RigCtlError {
    let code = match error.kind() {
        io::ErrorKind::PermissionDenied => error_codes::PERMISSION_DENIED,
        io::ErrorKind::TimedOut => error_codes::TIMEOUT,
        _ => error_codes::INTERNAL_ERROR,
    };
    RigCtlError::with_details(
        code,
        format!("{document}: replacement failed ({operation})"),
        [
            ("document".to_owned(), Value::from(document)),
            ("operation".to_owned(), Value::from(operation)),
        ]
        .into_iter()
        .collect(),
    )
}

// Narrow private seam for deterministic failures without filesystem permission assumptions.
trait ReplacementIo {
    fn create(&self, directory: &Path) -> io::Result<NamedTempFile>;
    fn write(&self, file: &mut File, contents: &[u8]) -> io::Result<()>;
    fn flush(&self, file: &mut File) -> io::Result<()>;
    fn close(&self, file: File) -> io::Result<()>;
    fn rename(&self, temporary: &Path, target: &Path) -> io::Result<()>;
}

struct SystemIo;

impl ReplacementIo for SystemIo {
    fn create(&self, directory: &Path) -> io::Result<NamedTempFile> {
        // tempfile uses exclusive creation and mode 0600 on Unix. Neither the
        // leading dot nor the .tmp suffix can pass normal profile validation.
        tempfile::Builder::new()
            .prefix(".rigctl-")
            .suffix(".tmp")
            .tempfile_in(directory)
    }

    fn write(&self, file: &mut File, contents: &[u8]) -> io::Result<()> {
        file.write_all(contents)
    }

    fn flush(&self, file: &mut File) -> io::Result<()> {
        file.flush()?;
        file.sync_all()
    }

    fn close(&self, file: File) -> io::Result<()> {
        let descriptor = file.into_raw_fd();
        // SAFETY: into_raw_fd transfers sole ownership. On Linux close releases
        // the descriptor even on error (apart from EBADF); never retry EINTR,
        // which could close a descriptor reused by another thread.
        if unsafe { libc::close(descriptor) } == -1 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    fn rename(&self, temporary: &Path, target: &Path) -> io::Result<()> {
        fs::rename(temporary, target)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::RefCell, os::unix::fs::PermissionsExt, path::PathBuf};

    const OLD: &[u8] = b"schema_version=1\n# old";
    const NEW: &str = "schema_version=1\n# new";
    const STAGES: [&str; 5] = ["create_temporary", "write", "flush", "close", "rename"];

    struct ControlledIo {
        target: PathBuf,
        fail_at: Option<&'static str>,
        visited: RefCell<Vec<&'static str>>,
    }

    impl ControlledIo {
        fn visit(&self, stage: &'static str) -> io::Result<()> {
            assert_eq!(fs::read(&self.target).unwrap(), OLD);
            self.visited.borrow_mut().push(stage);
            if self.fail_at == Some(stage) {
                return Err(io::Error::other("SECRET injected failure"));
            }
            Ok(())
        }
    }

    impl ReplacementIo for ControlledIo {
        fn create(&self, directory: &Path) -> io::Result<NamedTempFile> {
            self.visit("create_temporary")?;
            let temporary = SystemIo.create(directory)?;
            assert_eq!(temporary.path().parent(), self.target.parent());
            assert_eq!(
                temporary.as_file().metadata()?.permissions().mode() & 0o777,
                0o600
            );
            assert!(
                parse_mouse_profile(
                    temporary.path().file_name().unwrap().to_str().unwrap(),
                    "schema_version=1\ndpi=800\npolling_rate=1000"
                )
                .is_err()
            );
            Ok(temporary)
        }

        fn write(&self, file: &mut File, contents: &[u8]) -> io::Result<()> {
            // A real partial write precedes the injected failure.
            file.write_all(&contents[..contents.len() / 2])?;
            self.visit("write")?;
            file.write_all(&contents[contents.len() / 2..])
        }

        fn flush(&self, file: &mut File) -> io::Result<()> {
            SystemIo.flush(file)?;
            self.visit("flush")
        }

        fn close(&self, file: File) -> io::Result<()> {
            // Consume and actually close the descriptor even for injected errors.
            SystemIo.close(file)?;
            self.visit("close")
        }

        fn rename(&self, temporary: &Path, target: &Path) -> io::Result<()> {
            assert_eq!(fs::read(temporary)?, NEW.as_bytes());
            self.visit("rename")?;
            SystemIo.rename(temporary, target)
        }
    }

    #[test]
    fn replacement_orders_all_stages_before_changing_target() {
        let directory = tempfile::tempdir().unwrap();
        let target = directory.path().join("config.toml");
        fs::write(&target, OLD).unwrap();
        let operations = ControlledIo {
            target: target.clone(),
            fail_at: None,
            visited: RefCell::default(),
        };
        replace(&target, NEW, "config", &operations).unwrap();
        assert_eq!(*operations.visited.borrow(), STAGES);
        assert_eq!(fs::read(&target).unwrap(), NEW.as_bytes());
        assert_eq!(fs::read_dir(directory.path()).unwrap().count(), 1);
    }

    #[test]
    fn each_failed_stage_preserves_target_and_cleans_temporary_files() {
        for (index, stage) in STAGES.iter().enumerate() {
            let directory = tempfile::tempdir().unwrap();
            let target = directory.path().join("config.toml");
            fs::write(&target, OLD).unwrap();
            let before = fs::metadata(&target).unwrap();
            let operations = ControlledIo {
                target: target.clone(),
                fail_at: Some(stage),
                visited: RefCell::default(),
            };
            let error = replace(&target, NEW, "config", &operations).unwrap_err();
            assert_eq!(error.code, error_codes::INTERNAL_ERROR);
            assert_eq!(error.details.as_ref().unwrap()["operation"], *stage);
            assert!(!serde_json::to_string(&error).unwrap().contains("SECRET"));
            assert_eq!(*operations.visited.borrow(), STAGES[..=index]);
            assert_eq!(fs::read(&target).unwrap(), OLD);
            use std::os::unix::fs::MetadataExt;
            let after = fs::metadata(&target).unwrap();
            assert_eq!(
                (
                    before.ino(),
                    before.mode(),
                    before.mtime(),
                    before.mtime_nsec()
                ),
                (after.ino(), after.mode(), after.mtime(), after.mtime_nsec())
            );
            assert_eq!(
                fs::read_dir(directory.path()).unwrap().count(),
                1,
                "{stage}"
            );
        }
    }

    #[test]
    fn temporary_creation_is_exclusive_and_names_are_not_profiles() {
        let directory = tempfile::tempdir().unwrap();
        let first = SystemIo.create(directory.path()).unwrap();
        let second = SystemIo.create(directory.path()).unwrap();
        assert_ne!(first.path(), second.path());
        for temporary in [&first, &second] {
            let filename = temporary.path().file_name().unwrap().to_str().unwrap();
            assert!(filename.starts_with(".rigctl-"));
            assert!(filename.ends_with(".tmp"));
            assert!(!filename.ends_with(".toml"));
            assert!(ProfileName::parse(filename).is_err());
        }
        drop((first, second));
        assert_eq!(fs::read_dir(directory.path()).unwrap().count(), 0);
    }

    #[test]
    fn persistence_errors_keep_shared_codes_and_safe_context() {
        for (kind, code) in [
            (
                io::ErrorKind::PermissionDenied,
                error_codes::PERMISSION_DENIED,
            ),
            (io::ErrorKind::TimedOut, error_codes::TIMEOUT),
            (io::ErrorKind::Other, error_codes::INTERNAL_ERROR),
        ] {
            let error = persistence_error(
                "mouse_profile",
                "close",
                io::Error::new(kind, "SECRET/path"),
            );
            assert_eq!(error.code, code);
            assert_eq!(error.details.as_ref().unwrap()["document"], "mouse_profile");
            let encoded = serde_json::to_string(&error).unwrap();
            assert!(!encoded.contains("SECRET"));
            assert_eq!(
                serde_json::from_str::<RigCtlError>(&encoded).unwrap(),
                error
            );
        }
    }
}
