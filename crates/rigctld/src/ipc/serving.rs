//! Owned, bounded serving. Admission lasts through the final response byte, not
//! just handler completion. No client data or source error text is logged here.
use std::{
    collections::{HashMap, HashSet},
    future::Future,
    io,
    sync::Arc,
    time::Duration,
};

use rigctl_ipc::{
    ConfigurationState, ConfigurationStatus, DaemonStatus, ErrorResponse, PROTOCOL_VERSION,
    Request, Response, RigCtlError, SubsystemState, SubsystemStatus, SubsystemsStatus,
    SuccessResponse, SystemStatus, error_codes,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncRead, AsyncWrite, BufReader},
    sync::{mpsc, watch},
    task::JoinSet,
    time::{Instant, timeout},
};

use super::{
    IpcServer, RequestValidation,
    codec::write_response,
    framing::{FrameError, read_frame},
    validate_request,
};

#[derive(Clone, Copy)]
struct Limits {
    connections: usize,
    requests: usize,
    responses: usize,
    frame: Duration,
    idle: Duration,
    handler: Duration,
    write: Duration,
    drain: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            connections: 16,
            requests: 4,
            responses: 4,
            frame: Duration::from_secs(10),
            idle: Duration::from_secs(300),
            handler: Duration::from_secs(5),
            write: Duration::from_secs(5),
            drain: Duration::from_secs(1),
        }
    }
}

pub(crate) async fn serve<F>(server: &IpcServer, started: Instant, shutdown: F) -> io::Result<()>
where
    F: Future<Output = io::Result<()>>,
{
    serve_with(
        server,
        shutdown,
        Limits::default(),
        move |request| async move { dispatch(request, started) },
    )
    .await
}

async fn serve_with<F, H, HF>(
    server: &IpcServer,
    shutdown: F,
    limits: Limits,
    handler: H,
) -> io::Result<()>
where
    F: Future<Output = io::Result<()>>,
    H: Fn(Request) -> HF + Send + Sync + 'static,
    HF: Future<Output = Response> + Send + 'static,
{
    serve_accepting(|| server.accept(), shutdown, limits, handler).await
}

async fn serve_accepting<A, AF, F, H, HF>(
    mut accept: A,
    shutdown: F,
    limits: Limits,
    handler: H,
) -> io::Result<()>
where
    A: FnMut() -> AF,
    AF: Future<Output = io::Result<super::IpcConnection>>,
    F: Future<Output = io::Result<()>>,
    H: Fn(Request) -> HF + Send + Sync + 'static,
    HF: Future<Output = Response> + Send + 'static,
{
    serve_connections(
        || {
            let accepted = accept();
            async move { accepted.await.map(super::IpcConnection::into_parts) }
        },
        shutdown,
        limits,
        handler,
    )
    .await
}

async fn serve_connections<A, AF, R, W, F, H, HF>(
    mut accept: A,
    shutdown: F,
    limits: Limits,
    handler: H,
) -> io::Result<()>
where
    A: FnMut() -> AF,
    AF: Future<Output = io::Result<(BufReader<R>, W)>>,
    R: AsyncRead + Unpin + Send + 'static,
    W: AsyncWrite + Unpin + Send + 'static,
    F: Future<Output = io::Result<()>>,
    H: Fn(Request) -> HF + Send + Sync + 'static,
    HF: Future<Output = Response> + Send + 'static,
{
    let handler = Arc::new(handler);
    let (cancel, cancelled) = watch::channel(false);
    let mut clients = JoinSet::new();
    tokio::pin!(shutdown);
    let result = loop {
        tokio::select! {
            biased;
            result = &mut shutdown => break result,
            Some(_) = clients.join_next(), if !clients.is_empty() => {},
            accepted = accept() => match accepted {
                Ok((reader, writer)) if clients.len() < limits.connections => {
                    clients.spawn(connection_loop(reader, writer, cancelled.clone(), limits, handler.clone()));
                }
                Ok(connection) => {
                    drop(connection);
                    // No request identity exists, so an excess stream gets no reply.
                    tracing::debug!(operation = "connection_limit", subsystem = "ipc", "IPC connection rejected");
                }
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) => break Err(error),
            }
        }
    };
    // No further accept is polled after this point. Cancel clients before the
    // Application removes its owned socket; keep even aborted tasks joined.
    let _ = cancel.send(true);
    // Each connection owns its bounded drain. Do not abort the supervisors:
    // they must join their child tasks before socket cleanup is allowed.
    while clients.join_next().await.is_some() {}
    result
}

#[cfg(test)]
#[path = "serving_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "cancellation_tests.rs"]
mod cancellation_tests;

async fn drain<T: 'static>(tasks: &mut JoinSet<T>, deadline: Duration) {
    if timeout(deadline, async {
        while tasks.join_next().await.is_some() {}
    })
    .await
    .is_err()
    {
        tasks.abort_all();
        while tasks.join_next().await.is_some() {}
    }
}

async fn cancelled(receiver: &mut watch::Receiver<bool>) {
    if !*receiver.borrow_and_update() {
        let _ = receiver.changed().await;
    }
}

async fn connection_loop<R, W, H, HF>(
    mut reader: BufReader<R>,
    mut writer: W,
    mut shutdown: watch::Receiver<bool>,
    limits: Limits,
    handler: Arc<H>,
) where
    R: AsyncRead + Unpin + Send + 'static,
    W: AsyncWrite + Unpin + Send + 'static,
    H: Fn(Request) -> HF + Send + Sync + 'static,
    HF: Future<Output = Response> + Send + 'static,
{
    let (cancel, cancellation) = watch::channel(false);
    let (responses, mut output) = mpsc::channel::<Response>(limits.responses);
    let (written, mut acknowledgements) = mpsc::channel(limits.requests);
    let mut writers = JoinSet::new();
    let mut writer_cancel = cancellation.clone();
    writers.spawn(async move {
        loop {
            let response = tokio::select! {
                biased;
                () = cancelled(&mut writer_cancel) => return,
                response = output.recv() => match response {
                    Some(response) => response,
                    None => return,
                },
            };
            let id = response_id(&response);
            let result = tokio::select! {
                biased;
                () = cancelled(&mut writer_cancel) => return,
                result = timeout(limits.write, write_response(&mut writer, &response)) => result,
            };
            if !matches!(result, Ok(Ok(()))) {
                tracing::debug!(
                    operation = "write_failed",
                    subsystem = "ipc",
                    "IPC connection closed"
                );
                return;
            }
            // Capacity equals admission: at most one acknowledgement per ID.
            if written.send(id).await.is_err() {
                return;
            }
        }
    });
    let mut requests = JoinSet::new();
    let mut request_ids = HashMap::with_capacity(limits.requests);
    let mut outstanding = HashSet::with_capacity(limits.requests);
    'connection: loop {
        // Retain this future across handler completions and write acknowledgements.
        // Cancelling/restarting read_frame there would discard a partial payload.
        let next = read_timed_frame(&mut reader, limits);
        tokio::pin!(next);
        let validation = loop {
            tokio::select! {
                biased;
                () = cancelled(&mut shutdown) => break 'connection,
                Some(_) = writers.join_next() => break 'connection,
                Some(id) = acknowledgements.recv() => { outstanding.remove(&id); }
                Some(result) = requests.join_next_with_id(), if !requests.is_empty() => {
                    let response = match result {
                        Ok((task, Some(response))) => {
                            request_ids.remove(&task);
                            response
                        }
                        Ok((_, None)) => break 'connection,
                        Err(error) => {
                            let Some(id) = request_ids.remove(&error.id()) else {
                                break 'connection;
                            };
                            error_response(id, error_codes::INTERNAL_ERROR, "IPC handler failed")
                        }
                    };
                    // Every queued/writing response owns one admitted ID.
                    // Therefore this bounded queue cannot overflow.
                    if responses.try_send(response).is_err() {
                        break 'connection;
                    }
                }
                result = &mut next => match result {
                    Ok(Some(frame)) => break validate_request(&frame),
                    Ok(None) => break 'connection,
                    Err(error) => {
                        error.log();
                        break 'connection;
                    }
                },
            }
        };
        let id = match &validation {
            RequestValidation::Request(request) => request.id,
            RequestValidation::Reply(response) => response_id(response),
            RequestValidation::Close => {
                tracing::debug!(
                    operation = "invalid_frame",
                    subsystem = "ipc",
                    "IPC connection closed"
                );
                break;
            }
        };
        if outstanding.len() >= limits.requests || !outstanding.insert(id) {
            tracing::debug!(
                operation = "request_limit_or_duplicate",
                subsystem = "ipc",
                "IPC connection closed"
            );
            break;
        }
        match validation {
            RequestValidation::Request(request) => {
                let handler = handler.clone();
                let mut cancellation = cancellation.clone();
                let task = requests.spawn(async move {
                    tokio::select! {
                        biased;
                        () = cancelled(&mut cancellation) => None,
                        result = timeout(limits.handler, handler(request)) => Some(match result {
                            Ok(response) => response,
                            Err(_) => error_response(id, error_codes::TIMEOUT, "IPC handler timed out"),
                        }),
                    }
                });
                request_ids.insert(task.id(), id);
            }
            RequestValidation::Reply(response) => {
                if responses.try_send(response).is_err() {
                    break;
                }
            }
            RequestValidation::Close => unreachable!("closed before admission"),
        }
    }
    let _ = cancel.send(true);
    // Reader future has been dropped; cancel handlers and the single writer.
    // Both sets are owned and joined, including on disconnect or protocol failure.
    tokio::join!(
        drain(&mut requests, limits.drain),
        drain(&mut writers, limits.drain)
    );
}

enum FrameReadFailure {
    IdleTimeout,
    FrameTimeout,
    Frame(FrameError),
}

impl FrameReadFailure {
    fn log(self) {
        let operation = match self {
            Self::IdleTimeout => return,
            Self::FrameTimeout => "incomplete_frame_timeout",
            Self::Frame(FrameError::MessageTooLarge) => "oversized_frame",
            Self::Frame(FrameError::UnexpectedEof) => "incomplete_frame",
            Self::Frame(FrameError::Io(error)) => {
                tracing::debug!(
                    operation = "read_failed",
                    subsystem = "ipc",
                    error_kind = ?error.kind(),
                    "IPC connection closed"
                );
                return;
            }
        };
        tracing::debug!(operation, subsystem = "ipc", "IPC connection closed");
    }
}

async fn read_timed_frame<R: AsyncRead + Unpin>(
    reader: &mut BufReader<R>,
    limits: Limits,
) -> Result<Option<Vec<u8>>, FrameReadFailure> {
    // fill_buf is cancellation safe and consumes nothing. Only the first byte
    // starts the non-resetting frame deadline; quiet connections get idle time.
    let available = timeout(limits.idle, reader.fill_buf())
        .await
        .map_err(|_| FrameReadFailure::IdleTimeout)?
        .map_err(|error| FrameReadFailure::Frame(FrameError::Io(error)))?;
    if available.is_empty() {
        return Ok(None);
    }
    timeout(limits.frame, read_frame(reader))
        .await
        .map_err(|_| FrameReadFailure::FrameTimeout)?
        .map_err(FrameReadFailure::Frame)
}

fn response_id(response: &Response) -> u64 {
    match response {
        Response::Success(response) => response.id,
        Response::Error(response) => response.id,
    }
}

fn error_response(id: u64, code: &'static str, message: &'static str) -> Response {
    Response::Error(ErrorResponse::new(id, RigCtlError::new(code, message)))
}

fn dispatch(request: Request, started: Instant) -> Response {
    if request.method != "system.status" {
        return error_response(
            request.id,
            error_codes::INVALID_REQUEST,
            "Unknown IPC method",
        );
    }
    let status = SystemStatus {
        daemon: DaemonStatus {
            version: env!("CARGO_PKG_VERSION").into(),
            protocol_version: PROTOCOL_VERSION,
            uptime_ms: u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
        },
        configuration: ConfigurationStatus {
            state: ConfigurationState::NotLoaded,
            error: None,
            profile_references: None,
        },
        subsystems: SubsystemsStatus {
            mouse: SubsystemStatus {
                state: SubsystemState::NotImplemented,
            },
            keyboard: SubsystemStatus {
                state: SubsystemState::DisabledPendingResearch,
            },
            audio_eq: SubsystemStatus {
                state: SubsystemState::NotImplemented,
            },
            crusher_anc2: SubsystemStatus {
                state: SubsystemState::DisabledPendingResearch,
            },
        },
    };
    match serde_json::to_value(status) {
        Ok(serde_json::Value::Object(result)) => {
            Response::Success(SuccessResponse::new(request.id, result))
        }
        Ok(_) | Err(_) => error_response(
            request.id,
            error_codes::INTERNAL_ERROR,
            "Could not encode IPC status",
        ),
    }
}
