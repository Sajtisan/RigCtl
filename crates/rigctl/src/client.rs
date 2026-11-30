use std::{
    collections::{HashMap, VecDeque},
    env,
    error::Error,
    fmt, io,
    path::{Path, PathBuf},
};

use rigctl_ipc::{Event, Request, RequestId, Response, RigCtlError, error_codes};
use serde_json::Value;
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    net::{
        UnixStream,
        unix::{OwnedReadHalf, OwnedWriteHalf},
    },
};

const MAX_MESSAGE_SIZE: usize = 1024 * 1024;
const SOCKET_FILE_NAME: &str = "rigctld.sock";

#[derive(Debug)]
pub enum IpcClientError {
    Io(io::Error),
    Json(serde_json::Error),
    DaemonUnavailable(io::Error),
    MessageTooLarge,
    UnexpectedEof,
    UnexpectedMessageType(String),
}

impl fmt::Display for IpcClientError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => {
                write!(f, "IPC I/O error: {error}")
            }
            Self::Json(error) => {
                write!(f, "invalid IPC JSON: {error}")
            }
            Self::DaemonUnavailable(error) => {
                write!(f, "RigCtl daemon unavailable: {error}")
            }
            Self::MessageTooLarge => {
                write!(f, "IPC message exceeds the 1 MiB limit")
            }
            Self::UnexpectedEof => {
                write!(f, "daemon disconnected unexpectedly")
            }
            Self::UnexpectedMessageType(kind) => {
                write!(f, "unexpected IPC message type: {kind}")
            }
        }
    }
}

impl Error for IpcClientError {}

impl From<io::Error> for IpcClientError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

impl From<serde_json::Error> for IpcClientError {
    fn from(error: serde_json::Error) -> Self {
        Self::Json(error)
    }
}

// Explicit boundary conversion: raw transport diagnostics remain local.
impl From<&IpcClientError> for RigCtlError {
    fn from(error: &IpcClientError) -> Self {
        use error_codes::*;
        let (code, message) = match error {
            IpcClientError::DaemonUnavailable(_) | IpcClientError::UnexpectedEof => {
                (DAEMON_UNAVAILABLE, "RigCtl daemon is unavailable")
            }
            IpcClientError::Io(error) => return public_io_error(error),
            IpcClientError::Json(_) | IpcClientError::UnexpectedMessageType(_) => {
                (INVALID_REQUEST, "Invalid IPC message")
            }
            IpcClientError::MessageTooLarge => {
                (INVALID_REQUEST, "IPC message exceeds the 1 MiB limit")
            }
        };
        Self::new(code, message)
    }
}

fn public_io_error(error: &io::Error) -> RigCtlError {
    use error_codes::*;

    let (code, message) = match error.kind() {
        io::ErrorKind::PermissionDenied => (
            PERMISSION_DENIED,
            "Permission denied communicating with the daemon",
        ),
        io::ErrorKind::TimedOut => (TIMEOUT, "Daemon communication timed out"),
        io::ErrorKind::BrokenPipe
        | io::ErrorKind::ConnectionReset
        | io::ErrorKind::ConnectionAborted
        | io::ErrorKind::NotConnected => (DAEMON_UNAVAILABLE, "RigCtl daemon disconnected"),
        _ => (TRANSPORT_ERROR, "Daemon communication failed"),
    };
    RigCtlError::new(code, message)
}

pub struct IpcClient {
    reader: BufReader<OwnedReadHalf>,
    writer: OwnedWriteHalf,
    pending_responses: HashMap<RequestId, Response>,
    pending_events: VecDeque<Event>,
}

impl IpcClient {
    pub async fn connect_default() -> Result<Self, IpcClientError> {
        let socket_path = default_socket_path()?;

        Self::connect(socket_path).await
    }

    pub async fn connect(socket_path: impl AsRef<Path>) -> Result<Self, IpcClientError> {
        let stream = match UnixStream::connect(socket_path).await {
            Ok(stream) => stream,

            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused
                ) =>
            {
                return Err(IpcClientError::DaemonUnavailable(error));
            }

            Err(error) => {
                return Err(IpcClientError::Io(error));
            }
        };

        let (read_half, write_half) = stream.into_split();

        Ok(Self {
            reader: BufReader::new(read_half),
            writer: write_half,
            pending_responses: HashMap::new(),
            pending_events: VecDeque::new(),
        })
    }

    pub async fn send_request(&mut self, request: &Request) -> Result<(), IpcClientError> {
        let message = serde_json::to_vec(request)?;

        if message.len() > MAX_MESSAGE_SIZE {
            return Err(IpcClientError::MessageTooLarge);
        }

        self.writer.write_all(&message).await?;
        self.writer.write_all(b"\n").await?;

        Ok(())
    }

    pub async fn receive_response(
        &mut self,
        request_id: RequestId,
    ) -> Result<Response, IpcClientError> {
        if let Some(response) = self.pending_responses.remove(&request_id) {
            return Ok(response);
        }

        loop {
            let frame = read_frame(&mut self.reader)
                .await?
                .ok_or(IpcClientError::UnexpectedEof)?;

            let value: Value = serde_json::from_slice(&frame)?;

            let message_type = value
                .get("type")
                .and_then(Value::as_str)
                .ok_or_else(|| IpcClientError::UnexpectedMessageType("<missing>".to_string()))?;

            match message_type {
                "response" => {
                    let response: Response = serde_json::from_value(value)?;

                    let response_id = response_id(&response);

                    if response_id == request_id {
                        return Ok(response);
                    }

                    self.pending_responses.insert(response_id, response);
                }

                "event" => {
                    let event: Event = serde_json::from_value(value)?;

                    self.pending_events.push_back(event);
                }

                other => {
                    return Err(IpcClientError::UnexpectedMessageType(other.to_string()));
                }
            }
        }
    }

    pub async fn request(&mut self, request: &Request) -> Result<Response, IpcClientError> {
        self.send_request(request).await?;
        self.receive_response(request.id).await
    }

    pub fn pop_event(&mut self) -> Option<Event> {
        self.pending_events.pop_front()
    }
}

fn response_id(response: &Response) -> RequestId {
    match response {
        Response::Success(response) => response.id,
        Response::Error(response) => response.id,
    }
}

fn default_socket_path() -> Result<PathBuf, IpcClientError> {
    socket_path_from_runtime(env::var_os("XDG_RUNTIME_DIR"))
}

// Only the connection endpoint belongs to the client; config/state stay daemon-owned.
fn socket_path_from_runtime(
    runtime: Option<std::ffi::OsString>,
) -> Result<PathBuf, IpcClientError> {
    let base = runtime
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .ok_or_else(|| {
            IpcClientError::DaemonUnavailable(io::Error::new(
                io::ErrorKind::NotFound,
                "XDG_RUNTIME_DIR must name an absolute directory",
            ))
        })?;
    Ok(base.join("rigctl").join(SOCKET_FILE_NAME))
}

async fn read_frame<R>(reader: &mut BufReader<R>) -> Result<Option<Vec<u8>>, IpcClientError>
where
    R: tokio::io::AsyncRead + Unpin,
{
    let mut frame = Vec::new();

    loop {
        let available = reader.fill_buf().await?;

        if available.is_empty() {
            if frame.is_empty() {
                return Ok(None);
            }

            return Err(IpcClientError::UnexpectedEof);
        }

        if let Some(newline_index) = available.iter().position(|byte| *byte == b'\n') {
            if frame.len() + newline_index > MAX_MESSAGE_SIZE {
                return Err(IpcClientError::MessageTooLarge);
            }

            frame.extend_from_slice(&available[..newline_index]);

            reader.consume(newline_index + 1);

            return Ok(Some(frame));
        }

        if frame.len() + available.len() > MAX_MESSAGE_SIZE {
            return Err(IpcClientError::MessageTooLarge);
        }

        let consumed = available.len();

        frame.extend_from_slice(available);
        reader.consume(consumed);
    }
}

#[cfg(test)]
mod error_boundary_tests {
    use super::*;

    #[test]
    fn runtime_endpoint_requires_an_absolute_base() {
        assert_eq!(
            socket_path_from_runtime(Some("/run/user/1000".into())).unwrap(),
            Path::new("/run/user/1000/rigctl/rigctld.sock")
        );
        for value in [None, Some("".into()), Some("relative/runtime".into())] {
            let error = socket_path_from_runtime(value).unwrap_err();
            assert_eq!(
                RigCtlError::from(&error).code,
                error_codes::DAEMON_UNAVAILABLE
            );
        }
    }

    #[tokio::test]
    async fn invalid_socket_path_maps_to_transport_error() {
        let directory = tempfile::tempdir().expect("create isolated invalid endpoint");
        let blocker = directory.path().join("regular-file");
        std::fs::write(&blocker, "keep me").unwrap();
        let error = match IpcClient::connect(blocker.join("rigctld.sock")).await {
            Ok(_) => panic!("a regular file cannot contain a socket"),
            Err(error) => error,
        };
        assert_eq!(RigCtlError::from(&error).code, error_codes::TRANSPORT_ERROR);
        assert_eq!(std::fs::read_to_string(blocker).unwrap(), "keep me");
    }

    #[tokio::test]
    async fn client_framing_enforces_exact_payload_limit_across_buffer_boundaries() {
        for capacity in [8192, MAX_MESSAGE_SIZE + 2] {
            for length in [MAX_MESSAGE_SIZE, MAX_MESSAGE_SIZE + 1] {
                let mut input = vec![b'x'; length];
                input.push(b'\n');
                let mut reader = BufReader::with_capacity(capacity, input.as_slice());
                let result = read_frame(&mut reader).await;
                if length == MAX_MESSAGE_SIZE {
                    assert_eq!(
                        result.unwrap().unwrap(),
                        input[..length],
                        "capacity={capacity}"
                    );
                    assert!(read_frame(&mut reader).await.unwrap().is_none());
                } else {
                    assert!(
                        matches!(result, Err(IpcClientError::MessageTooLarge)),
                        "capacity={capacity}: {result:?}"
                    );
                }
            }
        }
    }

    #[tokio::test]
    async fn daemon_error_survives_client_and_json_rendering() {
        let (stream, mut peer) = UnixStream::pair().unwrap();
        let (reader, writer) = stream.into_split();
        let mut client = IpcClient {
            reader: BufReader::new(reader),
            writer,
            pending_responses: HashMap::new(),
            pending_events: VecDeque::new(),
        };
        let error = RigCtlError::with_details(
            error_codes::VERIFICATION_FAILED,
            "Read-back did not match",
            serde_json::json!({"applied":true,"rollback":"unavailable"})
                .as_object()
                .unwrap()
                .clone(),
        );
        let response = rigctl_ipc::ErrorResponse::new(42, error.clone());
        let mut wire = serde_json::to_vec(&response).unwrap();
        wire.push(b'\n');
        peer.write_all(&wire).await.unwrap();
        drop(peer); // A regression must fail on EOF rather than wait forever.
        let received = client.receive_response(42).await.unwrap();
        let Response::Error(received) = received else {
            panic!("partial application must remain failure")
        };
        let (mut stdout, mut stderr) = (Vec::new(), Vec::new());
        assert_eq!(
            crate::output::Output::new(&mut stdout, &mut stderr, true)
                .finish(Err(received.error.into()), "unused")
                .unwrap(),
            1
        );
        assert!(stdout.is_empty());
        assert_eq!(
            serde_json::from_slice::<Value>(&stderr).unwrap(),
            serde_json::json!({"error":error})
        );
    }
}
