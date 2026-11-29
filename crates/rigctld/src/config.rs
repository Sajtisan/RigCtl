//! Read-only structural validation. Successful parsing does not authorize hardware writes.
//!
//! Keyboard profile parsing is disabled pending device mapping. Audio references
//! belong to PipeWire EQ, whose profile schema is still undefined. Neither kind
//! has a parser/loader here, and global references never load profile contents.
//! Crusher ANC 2 control is separate from EQ profiles and remains disabled.

use std::{fs, io, path::Path};

use rigctl_ipc::{RigCtlError, error_codes};
use serde_json::Value;
use toml::Table;

use crate::{
    paths::{ProfileKind, RigCtlPaths},
    profile_name::ProfileName,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    pub mouse: SubsystemConfig,
    pub keyboard: SubsystemConfig,
    pub audio: SubsystemConfig,
}

/// Missing tables and references mean no configured default, never automatic selection.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SubsystemConfig {
    pub default_profile: Option<ProfileName>,
}

/// Integer structure only; ranges and supported values require later capability checks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MouseProfile {
    pub name: ProfileName,
    pub dpi: i64,
    pub polling_rate: i64,
}

pub fn parse_config(source: &str) -> Result<Config, RigCtlError> {
    let document = Document::Config;
    let table = document.parse(source)?;
    document.check_fields(
        &table,
        &["schema_version", "mouse", "keyboard", "audio"],
        "root",
    )?;
    Ok(Config {
        mouse: subsystem(&table, "mouse")?,
        keyboard: subsystem(&table, "keyboard")?,
        audio: subsystem(&table, "audio")?,
    })
}

/// `filename` must be a single filename with the exact `.toml` suffix, not a path.
pub fn parse_mouse_profile(filename: &str, source: &str) -> Result<MouseProfile, RigCtlError> {
    let name = profile_name(filename)?;
    let document = Document::Mouse;
    let table = document.parse(source)?;
    document.check_fields(&table, &["schema_version", "dpi", "polling_rate"], "root")?;
    Ok(MouseProfile {
        name,
        dpi: document.integer(&table, "dpi")?,
        polling_rate: document.integer(&table, "polling_rate")?,
    })
}

pub fn read_config(paths: &RigCtlPaths) -> Result<Config, RigCtlError> {
    parse_config(&Document::Config.read(&paths.config_file()?)?)
}

pub fn read_mouse_profile(
    paths: &RigCtlPaths,
    name: &ProfileName,
) -> Result<MouseProfile, RigCtlError> {
    let path = paths.profile_file(ProfileKind::Mouse, name)?;
    let source = Document::Mouse.read(&path)?;
    parse_mouse_profile(&format!("{}.toml", name.as_str()), &source)
}

fn profile_name(filename: &str) -> Result<ProfileName, RigCtlError> {
    let stem = filename.strip_suffix(".toml").ok_or_else(|| {
        RigCtlError::new(
            error_codes::INVALID_PROFILE,
            "profile filename must end in .toml",
        )
    })?;
    ProfileName::parse(stem)
}

fn subsystem(root: &Table, field: &'static str) -> Result<SubsystemConfig, RigCtlError> {
    let document = Document::Config;
    let Some(value) = root.get(field) else {
        return Ok(SubsystemConfig::default());
    };
    let table = value
        .as_table()
        .ok_or_else(|| document.error("invalid_type", field))?;
    document.check_fields(table, &["default_profile"], field)?;
    let Some(value) = table.get("default_profile") else {
        return Ok(SubsystemConfig::default());
    };
    let name = value
        .as_str()
        .ok_or_else(|| document.error("invalid_type", field))?;
    let name =
        ProfileName::parse(name).map_err(|_| document.error("invalid_profile_name", field))?;
    Ok(SubsystemConfig {
        default_profile: Some(name),
    })
}

#[derive(Clone, Copy)]
enum Document {
    Config,
    Mouse,
}

impl Document {
    fn error(self, reason: &'static str, field: &'static str) -> RigCtlError {
        let (code, document) = match self {
            Self::Config => (error_codes::INVALID_VALUE, "config"),
            Self::Mouse => (error_codes::INVALID_PROFILE, "mouse_profile"),
        };
        RigCtlError::with_details(
            code,
            format!("{document}: {reason} ({field})"),
            [
                ("document".to_owned(), Value::from(document)),
                ("reason".to_owned(), Value::from(reason)),
                ("field".to_owned(), Value::from(field)),
            ]
            .into_iter()
            .collect(),
        )
    }

    fn parse(self, source: &str) -> Result<Table, RigCtlError> {
        // Never expose TOML diagnostics: they can quote arbitrary document contents.
        let table: Table =
            toml::from_str(source).map_err(|_| self.error("malformed_toml", "root"))?;
        let version = self.integer(&table, "schema_version")?;
        if version != 1 {
            return Err(self.error("unsupported_schema_version", "schema_version"));
        }
        Ok(table)
    }

    fn integer(self, table: &Table, field: &'static str) -> Result<i64, RigCtlError> {
        table
            .get(field)
            .ok_or_else(|| self.error("missing_field", field))?
            .as_integer()
            .ok_or_else(|| self.error("invalid_type", field))
    }

    fn check_fields(
        self,
        table: &Table,
        allowed: &[&str],
        field: &'static str,
    ) -> Result<(), RigCtlError> {
        if table.keys().any(|key| !allowed.contains(&key.as_str())) {
            // Identify the containing table, without echoing an attacker-controlled key.
            return Err(self.error("unknown_field", field));
        }
        Ok(())
    }

    fn read(self, path: &Path) -> Result<String, RigCtlError> {
        fs::read_to_string(path).map_err(|error| {
            let mut public = self.error("read_failed", "root");
            public.code = match error.kind() {
                io::ErrorKind::PermissionDenied => error_codes::PERMISSION_DENIED,
                io::ErrorKind::TimedOut => error_codes::TIMEOUT,
                io::ErrorKind::InvalidData => return self.error("invalid_utf8", "root"),
                _ => public.code.as_str(),
            }
            .to_owned();
            public
        })
    }
}
