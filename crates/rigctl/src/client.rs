use std::{
    collections::{HashMap, VecDeque},
    env,
    error::Error,
    fmt, io,
    path::{Path, PathBuf},
    time::Duration,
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

mod validation;
use validation::{PeerMessage, decode_peer_frame, ensure_supported_version};

const MAX_MESSAGE_SIZE: usize = 1024 * 1024;
// Private resource policy; tests can inject smaller caps without public tuning flags.
#[derive(Clone, Copy)]
struct ClientLimits {
    outstanding_requests: usize,
    event_count: usize,
    event_bytes: usize,
}
const CLIENT_LIMITS: ClientLimits = ClientLimits {
    outstanding_requests: 4,
    event_count: 16,
    event_bytes: 1024 * 1024,
};
const CONNECT_TIMEOUT: Duration = Duration::from_secs(2);
const TRANSACTION_TIMEOUT: Duration = Duration::from_secs(5);
const SOCKET_FILE_NAME: &str = "rigctld.sock";

#[derive(Debug)]
pub enum IpcClientError {
    Io(io::Error),
    Json(serde_json::Error),
    DaemonUnavailable(io::Error),
    MessageTooLarge,
    UnexpectedEof,
    Conflict,
    InvalidMessage,
    ProtocolMismatch,
    EventOverflow,
    Unusable,
    Timeout,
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
            Self::Conflict => f.write_str("IPC request is not admissible"),
            Self::InvalidMessage => f.write_str("Invalid IPC message"),
            Self::ProtocolMismatch => f.write_str("Unsupported IPC protocol version"),
            Self::EventOverflow => f.write_str("IPC event buffer limit exceeded"),
            Self::Unusable => f.write_str("IPC connection is unusable"),
            Self::Timeout => f.write_str("Daemon communication timed out"),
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
            IpcClientError::Conflict => (CONFLICT, "IPC request is not admissible"),
            IpcClientError::InvalidMessage => (INVALID_REQUEST, "Invalid IPC message"),
            IpcClientError::ProtocolMismatch => {
                (PROTOCOL_MISMATCH, "Unsupported IPC protocol version")
            }
            IpcClientError::EventOverflow => (TRANSPORT_ERROR, "IPC event buffer limit exceeded"),
            IpcClientError::Unusable => (DAEMON_UNAVAILABLE, "IPC connection is unusable"),
            IpcClientError::Timeout => (TIMEOUT, "Daemon communication timed out"),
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

struct Transport {
    reader: BufReader<OwnedReadHalf>,
    writer: OwnedWriteHalf,
}

pub struct IpcClient {
    // Each I/O future takes ownership. Cancellation drops both halves and leaves None.
    transport: Option<Transport>,
    limits: ClientLimits,
    outstanding: HashMap<RequestId, bool>, // true for system.status result validation
    pending_responses: HashMap<RequestId, Response>,
    pending_events: VecDeque<(Event, usize)>,
    event_bytes: usize,
}

impl IpcClient {
    pub async fn connect_default() -> Result<Self, IpcClientError> {
        Self::connect(default_socket_path()?).await
    }

    pub async fn connect(socket_path: impl AsRef<Path>) -> Result<Self, IpcClientError> {
        Self::connect_with_deadline(socket_path.as_ref(), CONNECT_TIMEOUT).await
    }

    async fn connect_with_deadline(
        path: &Path,
        deadline: Duration,
    ) -> Result<Self, IpcClientError> {
        let stream = bounded_connect(UnixStream::connect(path), deadline).await?;
        Ok(Self::from_stream(stream))
    }

    fn from_stream(stream: UnixStream) -> Self {
        let (reader, writer) = stream.into_split();
        Self {
            transport: Some(Transport {
                reader: BufReader::new(reader),
                writer,
            }),
            limits: CLIENT_LIMITS,
            outstanding: HashMap::new(),
            pending_responses: HashMap::new(),
            pending_events: VecDeque::new(),
            event_bytes: 0,
        }
    }

    /// Owned CLI transaction: the total deadline includes endpoint resolution,
    /// connection (also bounded to two seconds), send and receive. Never retries.
    pub async fn transact_default(request: &Request) -> Result<Response, IpcClientError> {
        Self::transact_with_connection(Self::connect_default(), request, TRANSACTION_TIMEOUT).await
    }

    async fn transact_with_connection(
        connect: impl std::future::Future<Output = Result<Self, IpcClientError>>,
        request: &Request,
        deadline: Duration,
    ) -> Result<Response, IpcClientError> {
        tokio::time::timeout(deadline, async {
            let mut client = connect.await?;
            client.send_request(request).await?;
            client.receive_response(request.id).await
        })
        .await
        .map_err(|_| IpcClientError::Timeout)?
    }

    pub async fn send_request(&mut self, request: &Request) -> Result<(), IpcClientError> {
        self.ensure_usable()?;
        if self.outstanding.len() >= self.limits.outstanding_requests
            || self.outstanding.contains_key(&request.id)
        {
            return Err(IpcClientError::Conflict);
        }
        // Nothing before take() may change the stream or admission state.
        let mut message = serde_json::to_vec(request)?;
        if message.len() > MAX_MESSAGE_SIZE {
            return Err(IpcClientError::MessageTooLarge);
        }
        message.push(b'\n');
        let mut transport = self.transport.take().ok_or(IpcClientError::Unusable)?;
        transport.writer.write_all(&message).await?;
        self.outstanding
            .insert(request.id, request.method == "system.status");
        self.transport = Some(transport);
        Ok(())
    }

    pub async fn receive_response(
        &mut self,
        request_id: RequestId,
    ) -> Result<Response, IpcClientError> {
        self.ensure_usable()?;
        if !self.outstanding.contains_key(&request_id) {
            return Err(IpcClientError::Conflict);
        }
        if let Some(response) = self.pending_responses.remove(&request_id) {
            self.outstanding.remove(&request_id);
            return Ok(response);
        }
        let mut transport = self.transport.take().ok_or(IpcClientError::Unusable)?;
        let result = self.read_response(&mut transport, request_id).await;
        if result.is_ok() {
            self.outstanding.remove(&request_id);
            self.transport = Some(transport);
        } else {
            self.outstanding.clear();
            self.pending_responses.clear();
            self.pending_events.clear();
            self.event_bytes = 0;
        }
        result
    }

    async fn read_response(
        &mut self,
        transport: &mut Transport,
        request_id: RequestId,
    ) -> Result<Response, IpcClientError> {
        loop {
            let frame = read_frame(&mut transport.reader)
                .await?
                .ok_or(IpcClientError::UnexpectedEof)?;
            match decode_peer_frame(&frame)? {
                PeerMessage::Response(response) => {
                    let id = match &response {
                        Response::Success(value) => value.id,
                        Response::Error(value) => value.id,
                    };
                    let Some(is_status) = self.outstanding.get(&id) else {
                        return Err(IpcClientError::InvalidMessage);
                    };
                    if self.pending_responses.contains_key(&id) {
                        return Err(IpcClientError::InvalidMessage);
                    }
                    if *is_status && let Response::Success(value) = &response {
                        let status: rigctl_ipc::SystemStatus =
                            serde_json::from_value(Value::Object(value.result.clone()))?;
                        ensure_supported_version(status.daemon.protocol_version)?;
                    }
                    if id == request_id {
                        return Ok(response);
                    }
                    // Buffered replies still occupy their admitted slots until consumed.
                    self.pending_responses.insert(id, response);
                }
                PeerMessage::Event(event) => {
                    if self.pending_events.len() >= self.limits.event_count
                        || frame.len() > self.limits.event_bytes - self.event_bytes
                    {
                        return Err(IpcClientError::EventOverflow);
                    }
                    self.event_bytes += frame.len();
                    self.pending_events.push_back((event, frame.len()));
                }
            }
        }
    }

    pub async fn request(&mut self, request: &Request) -> Result<Response, IpcClientError> {
        self.request_with_deadline(request, TRANSACTION_TIMEOUT)
            .await
    }

    async fn request_with_deadline(
        &mut self,
        request: &Request,
        deadline: Duration,
    ) -> Result<Response, IpcClientError> {
        match tokio::time::timeout(deadline, async {
            self.send_request(request).await?;
            self.receive_response(request.id).await
        })
        .await
        {
            Ok(result) => result,
            Err(_) => Err(IpcClientError::Timeout),
        }
    }

    fn ensure_usable(&self) -> Result<(), IpcClientError> {
        if self.transport.is_none() {
            return Err(IpcClientError::Unusable);
        }
        Ok(())
    }

    pub fn pop_event(&mut self) -> Option<Event> {
        self.transport.as_ref()?;
        let (event, bytes) = self.pending_events.pop_front()?;
        self.event_bytes -= bytes;
        Some(event)
    }
}

async fn bounded_connect(
    connect: impl std::future::Future<Output = io::Result<UnixStream>>,
    deadline: Duration,
) -> Result<UnixStream, IpcClientError> {
    match tokio::time::timeout(deadline, connect).await {
        Err(_) => Err(IpcClientError::Timeout),
        Ok(Ok(stream)) => Ok(stream),
        Ok(Err(error))
            if matches!(
                error.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused
            ) =>
        {
            Err(IpcClientError::DaemonUnavailable(error))
        }
        Ok(Err(error)) => Err(IpcClientError::Io(error)),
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
        let mut client = IpcClient::from_stream(stream);
        client
            .send_request(&Request::new(42, "fixture.echo", Default::default()))
            .await
            .unwrap();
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

#[cfg(test)]
mod reliability_tests;
