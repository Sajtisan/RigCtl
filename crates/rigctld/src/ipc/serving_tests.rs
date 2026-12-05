use super::*;
use rigctl_ipc::{ConfigurationState, ProfileReference, ProfileReferenceState, ProfileReferences};
use std::{
    future::pending,
    sync::atomic::{AtomicUsize, Ordering},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt, DuplexStream, ReadHalf, WriteHalf},
    sync::{Notify, oneshot},
    task::JoinHandle,
    time::advance,
};

type ClientReader = BufReader<ReadHalf<DuplexStream>>;

struct OwnedTask<T>(JoinHandle<T>);

impl<T> Drop for OwnedTask<T> {
    fn drop(&mut self) {
        self.0.abort();
    }
}

struct Client {
    reader: ClientReader,
    writer: WriteHalf<DuplexStream>,
    cancel: watch::Sender<bool>,
    task: OwnedTask<()>,
}

impl Client {
    fn new<H, HF>(capacity: usize, handler: H) -> Self
    where
        H: Fn(Request) -> HF + Send + Sync + 'static,
        HF: Future<Output = Response> + Send + 'static,
    {
        let (client, server) = tokio::io::duplex(capacity);
        let (reader, writer) = tokio::io::split(server);
        let (cancel, cancellation) = watch::channel(false);
        let task = OwnedTask(tokio::spawn(connection_loop(
            BufReader::new(reader),
            writer,
            cancellation,
            Limits::default(),
            Arc::new(handler),
        )));
        let (reader, writer) = tokio::io::split(client);
        Self {
            reader: BufReader::new(reader),
            writer,
            cancel,
            task,
        }
    }

    async fn send(&mut self, id: u64) {
        self.writer.write_all(&frame(id)).await.unwrap();
    }

    async fn response(&mut self) -> Response {
        let frame = timeout(Duration::from_secs(5), read_frame(&mut self.reader))
            .await
            .unwrap()
            .unwrap()
            .expect("response");
        serde_json::from_slice(&frame).unwrap()
    }

    async fn closed(mut self) {
        timeout(Duration::from_secs(5), &mut self.task.0)
            .await
            .unwrap()
            .unwrap();
        let mut rest = Vec::new();
        timeout(Duration::from_secs(5), self.reader.read_to_end(&mut rest))
            .await
            .unwrap()
            .unwrap();
    }

    async fn stop(mut self) {
        self.cancel.send(true).unwrap();
        timeout(Duration::from_secs(5), &mut self.task.0)
            .await
            .unwrap()
            .unwrap();
    }
}

fn frame(id: u64) -> Vec<u8> {
    format!(r#"{{"version":1,"type":"request","id":{id},"method":"system.status","params":{{}}}}"#)
        .bytes()
        .chain([b'\n'])
        .collect()
}

fn request(id: u64) -> Request {
    serde_json::from_slice(&frame(id)).unwrap()
}

/// A populated snapshot proving dispatch publishes it verbatim.
fn configuration() -> ConfigurationStatus {
    ConfigurationStatus {
        state: ConfigurationState::Loaded,
        error: None,
        profile_references: Some(ProfileReferences {
            mouse: ProfileReference {
                name: Some("gaming".to_owned()),
                state: ProfileReferenceState::StructurallyValid,
            },
            keyboard: ProfileReference {
                name: None,
                state: ProfileReferenceState::NotConfigured,
            },
            audio: ProfileReference {
                name: Some("music".to_owned()),
                state: ProfileReferenceState::Deferred,
            },
        }),
    }
}

#[tokio::test(start_paused = true)]
async fn owned_task_aborts_after_timeout() {
    let (started, ready) = oneshot::channel();
    let (held, released) = oneshot::channel::<()>();
    let mut task = OwnedTask(tokio::spawn(async move {
        let _held = held;
        started.send(()).unwrap();
        pending::<()>().await;
    }));
    ready.await.unwrap();
    assert!(timeout(Duration::from_secs(5), &mut task.0).await.is_err());
    drop(task);
    assert!(
        timeout(Duration::from_secs(5), released)
            .await
            .unwrap()
            .is_err()
    );
}

#[tokio::test(start_paused = true)]
async fn status_is_exact_read_only_snapshot_with_monotonic_uptime() {
    let started = Instant::now();
    advance(Duration::from_millis(123)).await;
    let response = dispatch(request(0), started, configuration());
    let Response::Success(response) = response else {
        panic!("expected success")
    };
    assert_eq!(
        response.result,
        serde_json::json!({
            "daemon": {"version":env!("CARGO_PKG_VERSION"), "protocol_version":1, "uptime_ms":123},
            "configuration":{
                "state":"loaded","error":null,
                "profile_references":{
                    "mouse":{"name":"gaming","state":"structurally_valid"},
                    "keyboard":{"name":null,"state":"not_configured"},
                    "audio":{"name":"music","state":"deferred"}
                }
            },
            "subsystems":{
                "mouse":{"state":"not_implemented"},
                "keyboard":{"state":"disabled_pending_research"},
                "audio_eq":{"state":"not_implemented"},
                "crusher_anc2":{"state":"disabled_pending_research"}
            }
        })
        .as_object()
        .unwrap()
        .clone()
    );
}

#[tokio::test(start_paused = true)]
async fn pipeline_completes_out_of_order_and_id_can_be_reused_after_write() {
    let gate = Arc::new(Notify::new());
    let (admitted, mut seen) = mpsc::unbounded_channel();
    let started = Instant::now();
    let mut client = Client::new(4096, {
        let gate = gate.clone();
        move |request: Request| {
            let gate = gate.clone();
            let admitted = admitted.clone();
            async move {
                admitted.send(request.id).unwrap();
                if request.id == 1 {
                    gate.notified().await;
                }
                dispatch(request, started, configuration())
            }
        }
    });
    client.send(1).await;
    assert_eq!(seen.recv().await, Some(1));
    client.send(2).await;
    assert_eq!(seen.recv().await, Some(2));
    assert_eq!(response_id(&client.response().await), 2);
    client.send(2).await;
    assert_eq!(response_id(&client.response().await), 2);
    gate.notify_one();
    assert_eq!(response_id(&client.response().await), 1);
    client.stop().await;
}

#[tokio::test(start_paused = true)]
async fn fifth_request_and_duplicate_close_without_extra_handler_or_response() {
    for ids in [vec![1, 2, 3, 4, 5], vec![1, 1]] {
        let (admitted, mut seen) = mpsc::unbounded_channel();
        let mut client = Client::new(4096, move |request: Request| {
            let admitted = admitted.clone();
            async move {
                admitted.send(request.id).unwrap();
                pending::<Response>().await
            }
        });
        for id in &ids[..ids.len() - 1] {
            client.send(*id).await;
            assert_eq!(seen.recv().await, Some(*id));
        }
        client.send(*ids.last().unwrap()).await;
        client.closed().await;
        assert!(seen.recv().await.is_none(), "excess work was dispatched");
    }
}

#[tokio::test(start_paused = true)]
async fn frame_progress_never_restarts_deadline_and_idle_expires() {
    let started = Instant::now();
    let mut client = Client::new(4096, move |request| async move {
        dispatch(request, started, configuration())
    });
    client.writer.write_all(b"{").await.unwrap();
    tokio::task::yield_now().await;
    advance(Duration::from_secs(9)).await;
    assert!(!client.task.0.is_finished());
    client.writer.write_all(b" ").await.unwrap();
    tokio::task::yield_now().await;
    advance(Duration::from_secs(1)).await;
    client.closed().await;

    let client = Client::new(4096, move |request| async move {
        dispatch(request, started, configuration())
    });
    tokio::task::yield_now().await;
    advance(Duration::from_secs(299)).await;
    assert!(!client.task.0.is_finished());
    advance(Duration::from_secs(1)).await;
    client.closed().await;
}

#[tokio::test(start_paused = true)]
async fn handler_timeout_is_correlated_and_connection_remains_usable() {
    let (admitted, mut seen) = mpsc::unbounded_channel();
    let started = Instant::now();
    let mut client = Client::new(4096, move |request: Request| {
        let admitted = admitted.clone();
        async move {
            if request.id == 1 {
                admitted.send(()).unwrap();
                pending::<()>().await;
            }
            dispatch(request, started, configuration())
        }
    });
    client.send(1).await;
    seen.recv().await.unwrap();
    advance(Duration::from_secs(5)).await;
    let Response::Error(response) = client.response().await else {
        panic!("timeout expected")
    };
    assert_eq!(response.id, 1);
    assert_eq!(response.error.code, error_codes::TIMEOUT);
    client.send(2).await;
    assert_eq!(response_id(&client.response().await), 2);
    client.stop().await;
}

fn large_response(id: u64) -> Response {
    Response::Success(SuccessResponse::new(
        id,
        serde_json::json!({
            "padding": "x".repeat(512 * 1024)
        })
        .as_object()
        .unwrap()
        .clone(),
    ))
}

#[tokio::test(start_paused = true)]
async fn stalled_writer_expires_without_hiding_fifth_request() {
    for followup in [vec![], vec![1], vec![2, 3, 4, 5]] {
        let mut client = Client::new(
            64,
            |request: Request| async move { large_response(request.id) },
        );
        client.send(1).await;
        let mut first_byte = [0];
        client.reader.read_exact(&mut first_byte).await.unwrap();
        assert_eq!(first_byte[0], b'{'); // writer is now demonstrably active
        if !followup.is_empty() {
            // Handlers have completed but writing has not. IDs still count.
            for id in followup {
                client.send(id).await;
            }
        } else {
            advance(Duration::from_secs(4)).await;
            assert!(!client.task.0.is_finished());
            advance(Duration::from_secs(1)).await;
        }
        client.closed().await;
    }
}

struct Dropped(Arc<AtomicUsize>);
impl Drop for Dropped {
    fn drop(&mut self) {
        // Only a test counter, with no ordering dependency on other memory.
        self.0.fetch_add(1, Ordering::Relaxed);
    }
}

#[tokio::test(start_paused = true)]
async fn shutdown_joins_idle_partial_handler_and_blocked_writer_work() {
    let dropped = Arc::new(AtomicUsize::new(0));
    let (admitted, mut seen) = mpsc::unbounded_channel();
    let mut handler_client = Client::new(4096, {
        let dropped = dropped.clone();
        move |_| {
            let guard = Dropped(dropped.clone());
            let admitted = admitted.clone();
            async move {
                let _guard = guard;
                admitted.send(()).unwrap();
                pending::<Response>().await
            }
        }
    });
    handler_client.send(1).await;
    seen.recv().await.unwrap();
    handler_client.stop().await;
    assert_eq!(dropped.load(Ordering::Relaxed), 1);

    let mut blocked = Client::new(
        64,
        |request: Request| async move { large_response(request.id) },
    );
    blocked.send(1).await;
    blocked.reader.read_exact(&mut [0]).await.unwrap();
    blocked.stop().await;
    let mut partial = Client::new(64, |_| pending::<Response>());
    partial.writer.write_all(b"{").await.unwrap();
    partial.stop().await;
    Client::new(64, |_| pending::<Response>()).stop().await;
}

#[tokio::test]
async fn connection_limit_rejects_excess_and_recovers_after_release() {
    let directory = tempfile::tempdir().unwrap();
    let server = IpcServer::bind(directory.path()).unwrap();
    let path = server.socket_path().to_owned();
    let (stop, stopped) = oneshot::channel();
    let started = Instant::now();
    let mut serving = OwnedTask(tokio::spawn(async move {
        let result = serve_with(
            &server,
            async {
                stopped.await.unwrap();
                Ok(())
            },
            Limits {
                connections: 1,
                ..Limits::default()
            },
            move |request| async move { dispatch(request, started, configuration()) },
        )
        .await;
        server.shutdown().unwrap();
        result
    }));
    let mut first = tokio::net::UnixStream::connect(&path).await.unwrap();
    first.write_all(&frame(1)).await.unwrap();
    let mut first = BufReader::new(first);
    timeout(Duration::from_secs(5), read_frame(&mut first))
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    let mut excess = tokio::net::UnixStream::connect(&path).await.unwrap();
    assert_eq!(
        timeout(Duration::from_secs(5), excess.read(&mut [0]))
            .await
            .unwrap()
            .unwrap(),
        0
    );
    // A half-close lets us observe server EOF before attempting admission again.
    first.get_mut().shutdown().await.unwrap();
    assert!(
        timeout(Duration::from_secs(5), read_frame(&mut first))
            .await
            .unwrap()
            .unwrap()
            .is_none()
    );
    drop(first);
    let mut later = tokio::net::UnixStream::connect(&path).await.unwrap();
    later.write_all(&frame(2)).await.unwrap();
    let reply = timeout(
        Duration::from_secs(5),
        read_frame(&mut BufReader::new(later)),
    )
    .await
    .unwrap()
    .unwrap()
    .unwrap();
    assert_eq!(response_id(&serde_json::from_slice(&reply).unwrap()), 2);
    stop.send(()).unwrap();
    assert!(
        timeout(Duration::from_secs(5), &mut serving.0)
            .await
            .unwrap()
            .unwrap()
            .is_ok()
    );
    assert!(!path.exists());
}

#[tokio::test]
async fn duplicate_and_excess_requests_close_real_socket_and_preserve_listener() {
    let directory = tempfile::tempdir().unwrap();
    let server = IpcServer::bind(directory.path()).unwrap();
    let path = server.socket_path().to_owned();
    let (stop, stopped) = oneshot::channel();
    let (admitted, mut seen) = mpsc::unbounded_channel();
    let released = Arc::new(Notify::new());
    let handler_released = released.clone();
    let started = Instant::now();
    let mut serving = OwnedTask(tokio::spawn(async move {
        let result = serve_with(
            &server,
            async {
                stopped.await.unwrap();
                Ok(())
            },
            Limits::default(),
            move |request: Request| {
                let admitted = admitted.clone();
                let released = handler_released.clone();
                async move {
                    admitted.send(request.id).unwrap();
                    // Hold every admitted ID outstanding until the test releases it.
                    released.notified().await;
                    dispatch(request, started, configuration())
                }
            },
        )
        .await;
        server.shutdown().unwrap();
        result
    }));

    // A duplicate outstanding ID closes only the offending stream, with no reply.
    let mut duplicate = tokio::net::UnixStream::connect(&path).await.unwrap();
    duplicate.write_all(&frame(1)).await.unwrap();
    assert_eq!(seen.recv().await, Some(1));
    duplicate.write_all(&frame(1)).await.unwrap();
    assert_eq!(
        timeout(Duration::from_secs(5), duplicate.read(&mut [0]))
            .await
            .unwrap()
            .unwrap(),
        0
    );
    assert!(seen.try_recv().is_err(), "duplicate work was dispatched");

    // The fifth admission over the real socket is rejected without a handler.
    let mut excess = tokio::net::UnixStream::connect(&path).await.unwrap();
    for id in 1..=4 {
        excess.write_all(&frame(id)).await.unwrap();
        assert_eq!(seen.recv().await, Some(id));
    }
    excess.write_all(&frame(5)).await.unwrap();
    assert_eq!(
        timeout(Duration::from_secs(5), excess.read(&mut [0]))
            .await
            .unwrap()
            .unwrap(),
        0
    );
    assert!(seen.try_recv().is_err(), "excess work was dispatched");

    // The listener still admits an independent client after both rejections.
    let mut later = tokio::net::UnixStream::connect(&path).await.unwrap();
    later.write_all(&frame(9)).await.unwrap();
    assert_eq!(seen.recv().await, Some(9));
    released.notify_one();
    let reply = timeout(
        Duration::from_secs(5),
        read_frame(&mut BufReader::new(later)),
    )
    .await
    .unwrap()
    .unwrap()
    .unwrap();
    assert_eq!(response_id(&serde_json::from_slice(&reply).unwrap()), 9);

    stop.send(()).unwrap();
    assert!(
        timeout(Duration::from_secs(5), &mut serving.0)
            .await
            .unwrap()
            .unwrap()
            .is_ok()
    );
    assert!(!path.exists());
}

#[tokio::test]
async fn interrupted_accept_retries_but_fatal_accept_returns_original_error_without_spin() {
    let mut calls = 0;
    let error = serve_accepting(
        || {
            calls += 1;
            std::future::ready(Err(io::Error::new(
                if calls == 1 {
                    io::ErrorKind::Interrupted
                } else {
                    io::ErrorKind::PermissionDenied
                },
                "PRIVATE ORIGINAL",
            )))
        },
        pending(),
        Limits::default(),
        |_| pending::<Response>(),
    )
    .await
    .unwrap_err();
    assert_eq!(calls, 2);
    assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
    assert_eq!(error.to_string(), "PRIVATE ORIGINAL");
}

#[tokio::test(start_paused = true)]
async fn forced_drain_aborts_and_joins_remaining_read_only_tasks() {
    let dropped = Arc::new(AtomicUsize::new(0));
    let mut tasks = JoinSet::new();
    let guard = Dropped(dropped.clone());
    tasks.spawn(async move {
        let _guard = guard;
        pending::<()>().await;
    });
    tokio::task::yield_now().await;
    let started = Instant::now();
    drain(&mut tasks, Limits::default().drain).await;
    assert_eq!(started.elapsed(), Duration::from_secs(1));
    assert!(tasks.is_empty());
    assert_eq!(dropped.load(Ordering::Relaxed), 1);
}

#[tokio::test]
async fn fatal_accept_joins_existing_clients_and_preserves_replacement_object() {
    let directory = tempfile::tempdir().unwrap();
    let server = IpcServer::bind(directory.path()).unwrap();
    let path = server.socket_path().to_owned();
    let (incoming, receiver) = mpsc::channel(1);
    let receiver = Arc::new(tokio::sync::Mutex::new(receiver));
    let dropped = Arc::new(AtomicUsize::new(0));
    let (admitted, mut seen) = mpsc::unbounded_channel();
    let mut serving = OwnedTask(tokio::spawn({
        let dropped = dropped.clone();
        async move {
            let handler_dropped = dropped.clone();
            let result = serve_accepting(
                move || {
                    let receiver = receiver.clone();
                    async move { receiver.lock().await.recv().await.unwrap() }
                },
                pending(),
                Limits::default(),
                move |_| {
                    let guard = Dropped(handler_dropped.clone());
                    let admitted = admitted.clone();
                    async move {
                        let _guard = guard;
                        admitted.send(()).unwrap();
                        pending::<Response>().await
                    }
                },
            )
            .await;
            // Serving has already joined every client before socket cleanup.
            assert_eq!(dropped.load(Ordering::Relaxed), 1);
            server.shutdown().unwrap();
            result
        }
    }));
    let (mut client, connection) = tokio::net::UnixStream::pair().unwrap();
    incoming
        .send(Ok(super::super::IpcConnection::new(connection)))
        .await
        .unwrap();
    client.write_all(&frame(1)).await.unwrap();
    timeout(Duration::from_secs(5), seen.recv())
        .await
        .unwrap()
        .unwrap();
    std::fs::remove_file(&path).unwrap();
    std::fs::write(&path, "replacement").unwrap();
    incoming
        .send(Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "original listener error",
        )))
        .await
        .unwrap();
    let error = timeout(Duration::from_secs(5), &mut serving.0)
        .await
        .unwrap()
        .unwrap()
        .unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
    assert_eq!(error.to_string(), "original listener error");
    assert_eq!(std::fs::read_to_string(path).unwrap(), "replacement");
    assert_eq!(client.read(&mut [0]).await.unwrap(), 0);
}

#[tokio::test(start_paused = true)]
async fn handler_failure_preserves_identity_and_later_requests() {
    let started = Instant::now();
    let mut client = Client::new(4096, move |request: Request| async move {
        assert_ne!(request.id, 1, "test-only handler failure");
        dispatch(request, started, configuration())
    });
    client.send(1).await;
    let Response::Error(response) = client.response().await else {
        panic!("internal error expected")
    };
    assert_eq!(response.id, 1);
    assert_eq!(response.error.code, error_codes::INTERNAL_ERROR);
    client.send(2).await;
    assert_eq!(response_id(&client.response().await), 2);
    client.stop().await;
}
