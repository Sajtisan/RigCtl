//! Validated profile identities shared by document parsing and file lookup.

use rigctl_ipc::{RigCtlError, error_codes};

/// A filename stem, never a path. Different subsystems may reuse the same name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfileName(String);

impl ProfileName {
    pub fn parse(name: &str) -> Result<Self, RigCtlError> {
        let alphanumeric = |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit();
        let bytes = name.as_bytes();
        if !bytes.first().is_some_and(|byte| alphanumeric(*byte))
            || !bytes.last().is_some_and(|byte| alphanumeric(*byte))
            || !bytes
                .iter()
                .all(|byte| alphanumeric(*byte) || *byte == b'-')
        {
            return Err(RigCtlError::new(
                error_codes::INVALID_PROFILE,
                "profile name must contain only a-z, 0-9 and hyphens, with alphanumeric ends",
            ));
        }
        Ok(Self(name.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}
