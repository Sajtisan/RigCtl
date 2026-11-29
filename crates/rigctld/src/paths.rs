//! Daemon-owned, lexical XDG path resolution. Resolving a path performs no I/O.

use std::{
    env,
    ffi::OsString,
    path::{Path, PathBuf},
};

use rigctl_ipc::{RigCtlError, error_codes};

use crate::profile_name::ProfileName;

/// A snapshot of the environment; each operation resolves only its required base.
/// Configuration, state, and runtime may be unavailable independently.
#[derive(Debug, Clone)]
pub struct RigCtlPaths {
    config_home: Option<OsString>,
    state_home: Option<OsString>,
    runtime_dir: Option<OsString>,
    home: Option<OsString>,
}

#[derive(Debug, Clone, Copy)]
pub enum ProfileKind {
    Mouse,
    Keyboard,
    Audio,
}

impl RigCtlPaths {
    pub fn from_environment() -> Self {
        Self::from_env(|name| env::var_os(name))
    }

    /// Inject environment values without changing the process environment.
    pub fn from_env(mut get: impl FnMut(&str) -> Option<OsString>) -> Self {
        Self {
            config_home: get("XDG_CONFIG_HOME"),
            state_home: get("XDG_STATE_HOME"),
            runtime_dir: get("XDG_RUNTIME_DIR"),
            home: get("HOME"),
        }
    }

    pub fn config_dir(&self) -> Result<PathBuf, RigCtlError> {
        self.user_dir(self.config_home.as_ref(), ".config")
    }

    pub fn config_file(&self) -> Result<PathBuf, RigCtlError> {
        Ok(self.config_dir()?.join("config.toml"))
    }

    pub fn profile_dir(&self, kind: ProfileKind) -> Result<PathBuf, RigCtlError> {
        let name = match kind {
            ProfileKind::Mouse => "mouse",
            ProfileKind::Keyboard => "keyboard",
            ProfileKind::Audio => "audio",
        };
        Ok(self.config_dir()?.join("profiles").join(name))
    }

    /// The validated name is a single filename stem, never a path fragment.
    pub fn profile_file(
        &self,
        kind: ProfileKind,
        name: &ProfileName,
    ) -> Result<PathBuf, RigCtlError> {
        Ok(self
            .profile_dir(kind)?
            .join(format!("{}.toml", name.as_str())))
    }

    pub fn state_dir(&self) -> Result<PathBuf, RigCtlError> {
        self.user_dir(self.state_home.as_ref(), ".local/state")
    }

    pub fn runtime_dir(&self) -> Result<PathBuf, RigCtlError> {
        absolute(self.runtime_dir.as_ref())
            .map(|base| base.join("rigctl"))
            .ok_or_else(|| missing_base("XDG_RUNTIME_DIR"))
    }

    pub fn socket_path(&self) -> Result<PathBuf, RigCtlError> {
        Ok(Self::socket_path_in(self.runtime_dir()?))
    }

    /// The explicit directory is RigCtl's runtime directory, not its XDG parent.
    /// This also supports existing listener tests with injected runtime paths.
    pub fn socket_path_in(runtime_dir: impl AsRef<Path>) -> PathBuf {
        runtime_dir.as_ref().join("rigctld.sock")
    }

    fn user_dir(
        &self,
        xdg_base: Option<&OsString>,
        fallback: &str,
    ) -> Result<PathBuf, RigCtlError> {
        if let Some(base) = absolute(xdg_base) {
            return Ok(base.join("rigctl"));
        }
        let home = absolute(self.home.as_ref()).ok_or_else(|| missing_base("HOME"))?;
        Ok(home.join(fallback).join("rigctl"))
    }
}

// Empty and relative XDG values are ignored, as required by the XDG spec.
// OsString preserves valid Unix paths that are not UTF-8.
fn absolute(value: Option<&OsString>) -> Option<&Path> {
    value.map(Path::new).filter(|path| path.is_absolute())
}

fn missing_base(variable: &str) -> RigCtlError {
    RigCtlError::new(
        error_codes::INTERNAL_ERROR,
        format!("{variable} must name an absolute directory to resolve RigCtl paths"),
    )
}
