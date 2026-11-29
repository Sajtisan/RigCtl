use serde::{Deserialize, Serialize};

use crate::JsonObject;

/// Stable public error vocabulary. The wire field remains a string so clients
/// can preserve codes introduced by newer daemons.
pub mod error_codes {
    pub const DAEMON_UNAVAILABLE: &str = "daemon_unavailable";
    pub const DEVICE_NOT_FOUND: &str = "device_not_found";
    pub const BACKEND_UNAVAILABLE: &str = "backend_unavailable";
    pub const UNSUPPORTED_OPERATION: &str = "unsupported_operation";
    pub const UNSUPPORTED_VALUE: &str = "unsupported_value";
    pub const INVALID_VALUE: &str = "invalid_value";
    pub const INVALID_PROFILE: &str = "invalid_profile";
    pub const PERMISSION_DENIED: &str = "permission_denied";
    pub const TRANSPORT_ERROR: &str = "transport_error";
    pub const TIMEOUT: &str = "timeout";
    pub const VERIFICATION_FAILED: &str = "verification_failed";
    pub const CONFLICT: &str = "conflict";
    pub const PROTOCOL_MISMATCH: &str = "protocol_mismatch";
    pub const INVALID_REQUEST: &str = "invalid_request";
    pub const INTERNAL_ERROR: &str = "internal_error";
}

/// Public data only. Construct messages and details from safe application context,
/// never from a backend error's Display or Debug output.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RigCtlError {
    pub code: String,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub details: Option<JsonObject>,
}

impl RigCtlError {
    pub fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
            details: None,
        }
    }

    pub fn with_details(
        code: impl Into<String>,
        message: impl Into<String>,
        details: JsonObject,
    ) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
            details: Some(details),
        }
    }
}
