//! Strict peer wire validation, before any correlation or buffering.
use super::{Event, IpcClientError, Response, Value};

pub(super) enum PeerMessage {
    Response(Response),
    Event(Event),
}

pub(super) fn decode_peer_frame(frame: &[u8]) -> Result<PeerMessage, IpcClientError> {
    let envelope: rigctl_ipc::wire::Envelope = serde_json::from_slice(frame)?;
    match envelope.get("type").and_then(Value::as_str) {
        Some("response") => {
            let payload = match envelope.get("status").and_then(Value::as_str) {
                Some("ok") => "result",
                Some("error") => "error",
                _ => return Err(IpcClientError::InvalidMessage),
            };
            if !envelope.has_only(&["version", "type", "id", "status", payload]) {
                return Err(IpcClientError::InvalidMessage);
            }
            // Decode original bytes so duplicate fields inside the error are not lost.
            let response: Response = serde_json::from_slice(frame)?;
            let version = match &response {
                Response::Success(value) => value.version,
                Response::Error(value) => value.version,
            };
            ensure_supported_version(version)?;
            Ok(PeerMessage::Response(response))
        }
        Some("event") => {
            if !envelope.has_only(&["version", "type", "event", "data"]) {
                return Err(IpcClientError::InvalidMessage);
            }
            let event: Event = serde_json::from_slice(frame)?;
            ensure_supported_version(event.version)?;
            if event.event.is_empty() {
                return Err(IpcClientError::InvalidMessage);
            }
            Ok(PeerMessage::Event(event))
        }
        _ => Err(IpcClientError::UnexpectedMessageType("invalid".into())),
    }
}

pub(super) fn ensure_supported_version(version: u32) -> Result<(), IpcClientError> {
    if version != rigctl_ipc::PROTOCOL_VERSION {
        return Err(IpcClientError::ProtocolMismatch);
    }
    Ok(())
}
