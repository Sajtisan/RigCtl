use std::{error::Error, fmt, io};

use rigctl_ipc::{Request, Response, RigCtlError, error_codes};
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};

use super::framing::{FrameError, MAX_MESSAGE_SIZE, read_frame};

#[derive(Debug)]
pub enum RequestReadError {
    /// Caller-supplied legacy diagnostic; the reader now returns typed variants.
    Frame(String),
    Io(io::Error),
    MessageTooLarge,
    UnexpectedEof,
    InvalidJson(serde_json::Error),
}

impl fmt::Display for RequestReadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(f, "IPC read error: {error}"),
            Self::MessageTooLarge => write!(f, "IPC request exceeds the 1 MiB limit"),
            Self::UnexpectedEof => write!(f, "IPC request was incomplete"),
            Self::Frame(error) => {
                write!(f, "IPC framing error: {error}")
            }
            Self::InvalidJson(error) => {
                write!(f, "invalid IPC JSON: {error}")
            }
        }
    }
}

impl Error for RequestReadError {}

impl From<FrameError> for RequestReadError {
    fn from(error: FrameError) -> Self {
        match error {
            FrameError::Io(error) => Self::Io(error),
            FrameError::MessageTooLarge => Self::MessageTooLarge,
            FrameError::UnexpectedEof => Self::UnexpectedEof,
        }
    }
}

impl From<serde_json::Error> for RequestReadError {
    fn from(error: serde_json::Error) -> Self {
        Self::InvalidJson(error)
    }
}

#[derive(Debug)]
pub enum ResponseWriteError {
    Io(io::Error),
    Serialize(serde_json::Error),
    MessageTooLarge,
}

impl fmt::Display for ResponseWriteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => {
                write!(f, "IPC write error: {error}")
            }
            Self::Serialize(error) => {
                write!(f, "failed to serialize IPC response: {error}")
            }
            Self::MessageTooLarge => {
                write!(f, "IPC response exceeds the 1 MiB limit")
            }
        }
    }
}

impl Error for ResponseWriteError {}

impl From<io::Error> for ResponseWriteError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

impl From<serde_json::Error> for ResponseWriteError {
    fn from(error: serde_json::Error) -> Self {
        Self::Serialize(error)
    }
}

/// Converts local decoding diagnostics to safe public data. The caller must still
/// close malformed connections without a recoverable request ID; this conversion
/// does not authorize sending an uncorrelated response.
impl From<&RequestReadError> for RigCtlError {
    fn from(error: &RequestReadError) -> Self {
        match error {
            RequestReadError::Io(error) => public_io_error(error),
            RequestReadError::Frame(_) | RequestReadError::InvalidJson(_) => {
                Self::new(error_codes::INVALID_REQUEST, "Invalid IPC request")
            }
            RequestReadError::MessageTooLarge => Self::new(
                error_codes::INVALID_REQUEST,
                "IPC request exceeds the 1 MiB limit",
            ),
            RequestReadError::UnexpectedEof => Self::new(
                error_codes::TRANSPORT_ERROR,
                "IPC connection closed during a request",
            ),
        }
    }
}

impl From<&ResponseWriteError> for RigCtlError {
    fn from(error: &ResponseWriteError) -> Self {
        match error {
            ResponseWriteError::Io(error) => public_io_error(error),
            ResponseWriteError::Serialize(_) | ResponseWriteError::MessageTooLarge => {
                Self::new(error_codes::INTERNAL_ERROR, "Could not encode IPC response")
            }
        }
    }
}

fn public_io_error(error: &io::Error) -> RigCtlError {
    let (code, message) = match error.kind() {
        io::ErrorKind::PermissionDenied => (error_codes::PERMISSION_DENIED, "IPC access denied"),
        io::ErrorKind::TimedOut => (error_codes::TIMEOUT, "IPC communication timed out"),
        _ => (error_codes::TRANSPORT_ERROR, "IPC communication failed"),
    };
    RigCtlError::new(code, message)
}

pub(crate) async fn read_request<R>(
    reader: &mut BufReader<R>,
) -> Result<Option<Request>, RequestReadError>
where
    R: AsyncRead + Unpin,
{
    let Some(frame) = read_frame(reader).await? else {
        return Ok(None);
    };

    let request = serde_json::from_slice::<Request>(&frame)?;

    Ok(Some(request))
}

pub(crate) async fn write_response<W>(
    writer: &mut W,
    response: &Response,
) -> Result<(), ResponseWriteError>
where
    W: AsyncWrite + Unpin,
{
    let message = serde_json::to_vec(response)?;

    if message.len() > MAX_MESSAGE_SIZE {
        return Err(ResponseWriteError::MessageTooLarge);
    }

    writer.write_all(&message).await?;
    writer.write_all(b"\n").await?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn parses_valid_request() {
        let input =
            b"{\"version\":1,\"type\":\"request\",\"id\":42,\"method\":\"mouse.dpi.set\",\"params\":{\"dpi\":800}}\n";

        let mut reader = BufReader::new(&input[..]);

        let request = read_request(&mut reader)
            .await
            .expect("request read failed")
            .expect("expected a request");

        assert_eq!(request.version, 1);
        assert_eq!(request.id, 42);
        assert_eq!(request.method, "mouse.dpi.set");
        assert_eq!(request.params.get("dpi"), Some(&serde_json::json!(800)),);
    }

    #[tokio::test]
    async fn rejects_malformed_json() {
        let input = b"{\"version\":1,\"type\":\"request\",\n";

        let mut reader = BufReader::new(&input[..]);

        let error = read_request(&mut reader)
            .await
            .expect_err("malformed JSON should fail");

        assert!(matches!(error, RequestReadError::InvalidJson(_)));
    }

    #[tokio::test]
    async fn rejects_wrong_message_type() {
        let input =
            b"{\"version\":1,\"type\":\"event\",\"id\":42,\"method\":\"mouse.dpi.get\",\"params\":{}}\n";

        let mut reader = BufReader::new(&input[..]);

        let error = read_request(&mut reader)
            .await
            .expect_err("event must not deserialize as request");

        assert!(matches!(error, RequestReadError::InvalidJson(_)));
    }

    #[tokio::test]
    async fn clean_disconnect_returns_none() {
        let input = b"";

        let mut reader = BufReader::new(&input[..]);

        let request = read_request(&mut reader)
            .await
            .expect("clean disconnect should not fail");

        assert!(request.is_none());
    }
}

#[cfg(test)]
mod error_boundary_tests {
    use super::*;

    #[tokio::test]
    async fn framing_preserves_classification_for_public_mapping() {
        let mut too_large = vec![b'x'; MAX_MESSAGE_SIZE + 1];
        too_large.push(b'\n');
        for (input, expected) in [
            (too_large, error_codes::INVALID_REQUEST),
            (b"partial".to_vec(), error_codes::TRANSPORT_ERROR),
            (b"not json\n".to_vec(), error_codes::INVALID_REQUEST),
        ] {
            let error = read_request(&mut BufReader::new(input.as_slice()))
                .await
                .unwrap_err();
            assert_eq!(RigCtlError::from(&error).code, expected);
        }
    }

    #[tokio::test]
    async fn read_io_error_retains_kind_without_leaking_message() {
        struct Denied;
        impl AsyncRead for Denied {
            fn poll_read(
                self: std::pin::Pin<&mut Self>,
                _: &mut std::task::Context<'_>,
                _: &mut tokio::io::ReadBuf<'_>,
            ) -> std::task::Poll<io::Result<()>> {
                std::task::Poll::Ready(Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "SECRET",
                )))
            }
        }
        let error = read_request(&mut BufReader::new(Denied)).await.unwrap_err();
        let public = RigCtlError::from(&error);
        assert_eq!(public.code, error_codes::PERMISSION_DENIED);
        assert_eq!(public.message, "IPC access denied");
    }

    #[tokio::test]
    async fn mapped_error_crosses_jsonl_response_boundary() {
        let source = ResponseWriteError::Io(io::Error::new(io::ErrorKind::TimedOut, "SECRET"));
        let response = Response::Error(rigctl_ipc::ErrorResponse::new(
            7,
            RigCtlError::from(&source),
        ));
        let mut output = Vec::new();
        write_response(&mut output, &response).await.unwrap();
        assert_eq!(output.last(), Some(&b'\n'));
        assert_eq!(output.iter().filter(|byte| **byte == b'\n').count(), 1);
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&output).unwrap(),
            serde_json::json!({
                "version":1,"type":"response","id":7,"status":"error",
                "error":{"code":"timeout","message":"IPC communication timed out"}
            })
        );
    }
}
