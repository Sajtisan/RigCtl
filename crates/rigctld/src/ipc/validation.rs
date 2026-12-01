//! Request envelope policy, independent of dispatch and socket ownership.
use super::framing::MAX_MESSAGE_SIZE;
use rigctl_ipc::{
    ErrorResponse, PROTOCOL_VERSION, Request, Response, RigCtlError, error_codes, wire::Envelope,
};

#[derive(Debug)]
pub enum RequestValidation {
    Request(Request),
    Reply(Response),
    Close,
}

/// Validate one bounded payload. No identity is recovered from broken JSON.
/// Method installation belongs to the future dispatcher. Only the selected
/// system.status parameter contract is checked here; no handler is installed.
pub fn validate_request(frame: &[u8]) -> RequestValidation {
    if frame.len() > MAX_MESSAGE_SIZE {
        return RequestValidation::Close;
    }
    let Ok(envelope) = serde_json::from_slice::<Envelope>(frame) else {
        return RequestValidation::Close;
    };
    if envelope.count("type") != 1
        || envelope.count("id") != 1
        || envelope.get("type").and_then(|v| v.as_str()) != Some("request")
    {
        return RequestValidation::Close;
    }
    let Some(id) = envelope.get("id").and_then(|v| v.as_u64()) else {
        return RequestValidation::Close;
    };
    let invalid = || {
        RequestValidation::Reply(Response::Error(ErrorResponse::new(
            id,
            RigCtlError::new(error_codes::INVALID_REQUEST, "Invalid IPC request"),
        )))
    };
    if !envelope.has_only(&["version", "type", "id", "method", "params"]) {
        return invalid();
    }
    let Ok(request) = serde_json::from_slice::<Request>(frame) else {
        return invalid();
    };
    if request.method.is_empty() {
        return invalid();
    }
    if request.version != PROTOCOL_VERSION {
        return RequestValidation::Reply(Response::Error(ErrorResponse::new(
            id,
            RigCtlError::with_details(
                error_codes::PROTOCOL_MISMATCH,
                "Unsupported IPC protocol version",
                serde_json::json!({"supported_versions":[PROTOCOL_VERSION]})
                    .as_object()
                    .unwrap()
                    .clone(),
            ),
        )));
    }
    if request.method == "system.status" && !request.params.is_empty() {
        return invalid();
    }
    RequestValidation::Request(request)
}
