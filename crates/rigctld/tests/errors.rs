use rigctl_ipc::{RigCtlError, error_codes::*};
use rigctld::{
    app::public_lifecycle_error,
    ipc::{RequestReadError, ResponseWriteError},
};
use std::io;

#[test]
fn lifecycle_failures_map_without_source_diagnostics() {
    for (kind, code) in [
        (io::ErrorKind::PermissionDenied, PERMISSION_DENIED),
        (io::ErrorKind::TimedOut, TIMEOUT),
        (io::ErrorKind::AddrInUse, CONFLICT),
        (io::ErrorKind::AlreadyExists, CONFLICT),
        (io::ErrorKind::NotFound, INTERNAL_ERROR),
        (io::ErrorKind::Other, INTERNAL_ERROR),
    ] {
        let error = public_lifecycle_error(
            "starting IPC server",
            &io::Error::new(kind, "SECRET Rust/backend context"),
        );
        assert_eq!(error.code, code);
        assert_eq!(error.message, "starting IPC server failed");
        assert!(error.details.is_none());
    }
}

#[test]
fn request_failures_map_without_raw_data() {
    let cases = [
        (
            RequestReadError::InvalidJson(
                serde_json::from_str::<serde_json::Value>("SECRET").unwrap_err(),
            ),
            INVALID_REQUEST,
        ),
        (RequestReadError::Frame("SECRET".into()), INVALID_REQUEST),
        (RequestReadError::MessageTooLarge, INVALID_REQUEST),
        (RequestReadError::UnexpectedEof, TRANSPORT_ERROR),
        (
            RequestReadError::Io(io::Error::new(io::ErrorKind::PermissionDenied, "SECRET")),
            PERMISSION_DENIED,
        ),
        (
            RequestReadError::Io(io::Error::new(io::ErrorKind::TimedOut, "SECRET")),
            TIMEOUT,
        ),
        (
            RequestReadError::Io(io::Error::other("SECRET")),
            TRANSPORT_ERROR,
        ),
    ];
    for (source, code) in cases {
        let error = RigCtlError::from(&source);
        assert_eq!(error.code, code);
        assert!(!serde_json::to_string(&error).unwrap().contains("SECRET"));
        assert!(error.details.is_none());
    }
}

#[test]
fn response_failures_map_without_raw_data() {
    let cases = [
        (
            ResponseWriteError::Serialize(
                serde_json::from_str::<serde_json::Value>("SECRET").unwrap_err(),
            ),
            INTERNAL_ERROR,
        ),
        (ResponseWriteError::MessageTooLarge, INTERNAL_ERROR),
        (
            ResponseWriteError::Io(io::Error::new(io::ErrorKind::PermissionDenied, "SECRET")),
            PERMISSION_DENIED,
        ),
        (
            ResponseWriteError::Io(io::Error::new(io::ErrorKind::TimedOut, "SECRET")),
            TIMEOUT,
        ),
        (
            ResponseWriteError::Io(io::Error::other("SECRET")),
            TRANSPORT_ERROR,
        ),
    ];
    for (source, code) in cases {
        let error = RigCtlError::from(&source);
        assert_eq!(error.code, code);
        assert!(!serde_json::to_string(&error).unwrap().contains("SECRET"));
        assert!(error.details.is_none());
    }
}
