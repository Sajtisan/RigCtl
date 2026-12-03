//! Read-only startup configuration loading. One immutable snapshot is built
//! before the listener accepts requests; no query reopens a file. Hardware
//! application, semantic device validation and live reload are future work.

use std::{
    fs::{self, File, Metadata, OpenOptions},
    io::{self, Read},
    os::unix::fs::OpenOptionsExt,
    path::Path,
};

use rigctl_ipc::{
    ConfigurationState, ConfigurationStatus, ProfileReference, ProfileReferenceState,
    ProfileReferences, RigCtlError, error_codes,
};
use serde_json::Value;

use crate::{
    config::{self, Config},
    paths::{ProfileKind, RigCtlPaths},
    profile_name::ProfileName,
};

/// Startup documents are bounded independently of the equal-sized IPC frame
/// limit: this is a separate boundary with its own failure classification.
pub const MAX_DOCUMENT_BYTES: usize = 1024 * 1024;

/// The startup configuration snapshot. Variants mirror the public status
/// states; `status()` is an exhaustive translation, never a re-read.
#[derive(Debug, Clone, PartialEq)]
pub enum StartupConfiguration {
    /// This instance never read configuration (runtime-only construction).
    NotLoaded,
    /// The resolved global path was genuinely absent: documented in-memory
    /// defaults. No file was read or created.
    Defaults,
    /// The global document was read and parsed, and the configured mouse
    /// reference, if any, was structurally validated. Keyboard and audio
    /// references stay deferred names whose documents are never opened.
    Loaded(Config),
    /// Configuration is unusable. `config` is retained when the global
    /// document parsed but a referenced mouse profile failed; it is `None`
    /// when the global document itself failed.
    Degraded {
        config: Option<Config>,
        error: RigCtlError,
    },
}

impl StartupConfiguration {
    /// The public status view. References are knowable exactly when the
    /// global document parsed; an unusable document reports `null` because
    /// the configured names are unknowable, not `not_configured`.
    pub fn status(&self) -> ConfigurationStatus {
        match self {
            Self::NotLoaded => ConfigurationStatus {
                state: ConfigurationState::NotLoaded,
                error: None,
                profile_references: None,
            },
            Self::Defaults => ConfigurationStatus {
                state: ConfigurationState::Defaults,
                error: None,
                profile_references: Some(ProfileReferences {
                    mouse: unconfigured(),
                    keyboard: unconfigured(),
                    audio: unconfigured(),
                }),
            },
            Self::Loaded(config) => ConfigurationStatus {
                state: ConfigurationState::Loaded,
                error: None,
                profile_references: Some(references(
                    config,
                    ProfileReferenceState::StructurallyValid,
                )),
            },
            Self::Degraded { config, error } => ConfigurationStatus {
                state: ConfigurationState::Degraded,
                error: Some(error.clone()),
                profile_references: config
                    .as_ref()
                    .map(|config| references(config, ProfileReferenceState::Invalid)),
            },
        }
    }
}

/// Narrow seam for deterministic open, read and entry failures without
/// filesystem permission assumptions, following the D015 persistence pattern.
pub trait DocumentIo {
    /// Opens never block startup: production passes `O_NONBLOCK`, which a
    /// regular file ignores but a FIFO or special file cannot turn into an
    /// indefinite wait. Referent classification happens after open.
    fn open(&self, path: &Path) -> io::Result<File>;
    /// Post-failure entry inspection distinguishes a dangling final symlink
    /// from genuine absence. Production uses `symlink_metadata`.
    fn entry(&self, path: &Path) -> io::Result<Metadata>;
    /// Reads at most `limit` bytes. Production reads through a bounded
    /// `take`; the caller owns the limit check and decoding.
    fn read_bounded(&self, file: &mut File, limit: u64) -> io::Result<Vec<u8>>;
}

pub struct SystemDocumentIo;

impl DocumentIo for SystemDocumentIo {
    fn open(&self, path: &Path) -> io::Result<File> {
        OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NONBLOCK)
            .open(path)
    }

    fn entry(&self, path: &Path) -> io::Result<Metadata> {
        fs::symlink_metadata(path)
    }

    fn read_bounded(&self, file: &mut File, limit: u64) -> io::Result<Vec<u8>> {
        let mut bytes = Vec::new();
        (&mut *file).take(limit).read_to_end(&mut bytes)?;
        Ok(bytes)
    }
}

/// Production loader: system document IO against the injected paths.
pub fn load_configuration(paths: &RigCtlPaths) -> StartupConfiguration {
    load_with(&SystemDocumentIo, paths)
}

/// Injected loader for tests that need deterministic open and entry failures.
pub fn load_with(io: &impl DocumentIo, paths: &RigCtlPaths) -> StartupConfiguration {
    let path = match paths.config_file() {
        Ok(path) => path,
        Err(error) => {
            return StartupConfiguration::Degraded {
                config: None,
                error,
            };
        }
    };
    let source = match read_document(io, &path, "config") {
        Ok(ReadDocument::Absent) => return StartupConfiguration::Defaults,
        Ok(ReadDocument::Contents(source)) => source,
        Err(error) => {
            return StartupConfiguration::Degraded {
                config: None,
                error,
            };
        }
    };
    let config = match config::parse_config(&source) {
        Ok(config) => config,
        Err(error) => {
            return StartupConfiguration::Degraded {
                config: None,
                error,
            };
        }
    };
    match load_mouse_reference(io, paths, &config) {
        Ok(()) => StartupConfiguration::Loaded(config),
        Err(error) => StartupConfiguration::Degraded {
            config: Some(config),
            error,
        },
    }
}

/// A startup read either found a usable regular file or proved genuine
/// absence of the entry itself.
enum ReadDocument {
    Absent,
    Contents(String),
}

/// Reads one bounded startup document. Exactly at the limit the document
/// continues to parsing; one byte over is a controlled document failure.
fn read_document(
    io: &impl DocumentIo,
    path: &Path,
    document: &'static str,
) -> Result<ReadDocument, RigCtlError> {
    let mut file = match io.open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            // Only a `NotFound` open may mean absence; entry inspection
            // separates a dangling final symlink from a missing entry.
            return match io.entry(path) {
                Err(entry) if entry.kind() == io::ErrorKind::NotFound => Ok(ReadDocument::Absent),
                Err(_) => Err(failed(
                    document,
                    "entry_inspection_failed",
                    error_codes::INTERNAL_ERROR,
                )),
                Ok(_) => Err(failed(
                    document,
                    "dangling_entry",
                    error_codes::INVALID_VALUE,
                )),
            };
        }
        Err(error) => {
            let code = match error.kind() {
                io::ErrorKind::PermissionDenied => error_codes::PERMISSION_DENIED,
                io::ErrorKind::TimedOut => error_codes::TIMEOUT,
                _ => error_codes::INVALID_VALUE,
            };
            return Err(failed(document, "open_failed", code));
        }
    };
    // The opened referent must be a regular file. The check happens after
    // open so symlinks to regular files work and FIFOs cannot block.
    let is_regular = file
        .metadata()
        .map(|metadata| metadata.file_type().is_file())
        .map_err(|_| {
            failed(
                document,
                "referent_inspection_failed",
                error_codes::INTERNAL_ERROR,
            )
        })?;
    if !is_regular {
        return Err(failed(
            document,
            "nonregular_file",
            error_codes::INVALID_VALUE,
        ));
    }
    let bytes = io
        .read_bounded(&mut file, MAX_DOCUMENT_BYTES as u64 + 1)
        .map_err(|error| {
            let code = match error.kind() {
                io::ErrorKind::PermissionDenied => error_codes::PERMISSION_DENIED,
                io::ErrorKind::TimedOut => error_codes::TIMEOUT,
                _ => error_codes::INVALID_VALUE,
            };
            failed(document, "read_failed", code)
        })?;
    if bytes.len() > MAX_DOCUMENT_BYTES {
        return Err(failed(
            document,
            "oversized_document",
            error_codes::INVALID_VALUE,
        ));
    }
    let source = String::from_utf8(bytes)
        .map_err(|_| failed(document, "invalid_utf8", error_codes::INVALID_VALUE))?;
    Ok(ReadDocument::Contents(source))
}

/// Reads and structurally validates the configured mouse profile, if any.
/// A missing, unreadable or invalid reference degrades configuration while
/// the parsed global snapshot is retained; no other profile is substituted.
fn load_mouse_reference(
    io: &impl DocumentIo,
    paths: &RigCtlPaths,
    config: &Config,
) -> Result<(), RigCtlError> {
    let Some(name) = config.mouse.default_profile.as_ref() else {
        return Ok(());
    };
    let path = paths.profile_file(ProfileKind::Mouse, name)?;
    match read_document(io, &path, "mouse_profile").map_err(as_profile_failure)? {
        ReadDocument::Absent => Err(failed(
            "mouse_profile",
            "absent",
            error_codes::INVALID_PROFILE,
        )),
        ReadDocument::Contents(source) => {
            let filename = format!("{}.toml", name.as_str());
            config::parse_mouse_profile(&filename, &source).map(|_| ())
        }
    }
}

/// A referenced document that is unusable is an invalid profile. The
/// permission and timeout kinds keep their existing codes; the controlled
/// reason details are preserved.
fn as_profile_failure(mut error: RigCtlError) -> RigCtlError {
    if error.code.as_str() != error_codes::PERMISSION_DENIED
        && error.code.as_str() != error_codes::TIMEOUT
    {
        error.code = error_codes::INVALID_PROFILE.to_owned();
    }
    error
}

fn unconfigured() -> ProfileReference {
    ProfileReference {
        name: None,
        state: ProfileReferenceState::NotConfigured,
    }
}

fn references(config: &Config, mouse: ProfileReferenceState) -> ProfileReferences {
    ProfileReferences {
        mouse: reference(config.mouse.default_profile.as_ref(), mouse),
        keyboard: reference(
            config.keyboard.default_profile.as_ref(),
            ProfileReferenceState::Deferred,
        ),
        audio: reference(
            config.audio.default_profile.as_ref(),
            ProfileReferenceState::Deferred,
        ),
    }
}

fn reference(name: Option<&ProfileName>, configured: ProfileReferenceState) -> ProfileReference {
    match name {
        Some(name) => ProfileReference {
            name: Some(name.as_str().to_owned()),
            state: configured,
        },
        None => unconfigured(),
    }
}

/// Controlled startup failure: stable code and vocabulary, never document
/// contents, source error text or private paths.
fn failed(document: &'static str, reason: &'static str, code: &'static str) -> RigCtlError {
    RigCtlError::with_details(
        code,
        format!("{document}: startup load failed ({reason})"),
        [
            ("document".to_owned(), Value::from(document)),
            ("reason".to_owned(), Value::from(reason)),
        ]
        .into_iter()
        .collect(),
    )
}
