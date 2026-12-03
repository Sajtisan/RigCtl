//! Cancellation tests use the production lifecycle owner and serving loop with
//! controlled transport halves. Every resource destructor checks socket order.
use super::*;
use rigctl_ipc::ConfigurationState;
use std::{
    future::pending,
    path::PathBuf,
    pin::Pin,
    sync::atomic::{AtomicUsize, Ordering},
    task::{Context, Poll},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt, ReadBuf},
    sync::Notify,
};

use crate::app::supervise_until;

/// These tests exercise teardown and cancellation, not status content.
fn configuration() -> ConfigurationStatus {
    ConfigurationStatus {
        state: ConfigurationState::NotLoaded,
        error: None,
        profile_references: None,
    }
}

struct Termination {
    socket: PathBuf,
    count: Arc<AtomicUsize>,
}

impl Drop for Termination {
    fn drop(&mut self) {
        assert!(self.socket.exists(), "resource outlived owned socket");
        self.count.fetch_add(1, Ordering::SeqCst);
    }
}

struct Tracked<T> {
    inner: T,
    _termination: Termination,
    stalled: Arc<Notify>,
    read: Arc<Notify>,
}

impl<T: AsyncRead + Unpin> AsyncRead for Tracked<T> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let before = buffer.filled().len();
        let result = Pin::new(&mut self.inner).poll_read(cx, buffer);
        if buffer.filled().len() > before {
            self.read.notify_one();
        }
        result
    }
}

impl<T: AsyncWrite + Unpin> AsyncWrite for Tracked<T> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<io::Result<usize>> {
        let result = Pin::new(&mut self.inner).poll_write(cx, bytes);
        if result.is_pending() {
            self.stalled.notify_one();
        }
        result
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_shutdown(cx)
    }
}

#[derive(Clone, Copy, Debug)]
enum Work {
    Idle,
    Partial,
    Handler,
    Writer,
}

async fn cancellation(work: Work) {
    let temp = tempfile::tempdir().unwrap();
    let server = IpcServer::bind(temp.path()).unwrap();
    let socket = server.socket_path().to_path_buf();
    let terminated = Arc::new(AtomicUsize::new(0));
    let accepted = Arc::new(Notify::new());
    let entered = Arc::new(Notify::new());
    let stalled = Arc::new(Notify::new());
    let read = Arc::new(Notify::new());
    let termination = || Termination {
        socket: socket.clone(),
        count: terminated.clone(),
    };
    let (mut client, transport) = tokio::io::duplex(64);
    let (reader, writer) = tokio::io::split(transport);
    let mut connection = Some((
        BufReader::new(Tracked {
            inner: reader,
            _termination: termination(),
            stalled: stalled.clone(),
            read: read.clone(),
        }),
        Tracked {
            inner: writer,
            _termination: termination(),
            stalled: stalled.clone(),
            read: read.clone(),
        },
    ));
    let handler_socket = socket.clone();
    let handler_terminated = terminated.clone();
    let handler_entered = entered.clone();
    let accept_ready = accepted.clone();
    let mut running = Box::pin(supervise_until(pending(), move |shutdown| async move {
        let result = serve_connections(
            move || {
                let connection = connection.take();
                let accepted = accept_ready.clone();
                async move {
                    match connection {
                        Some(connection) => {
                            accepted.notify_one();
                            Ok(connection)
                        }
                        None => pending().await,
                    }
                }
            },
            async { shutdown.await.unwrap_or(Ok(())) },
            Limits::default(),
            move |request| {
                let socket = handler_socket.clone();
                let count = handler_terminated.clone();
                let entered = handler_entered.clone();
                async move {
                    match work {
                        Work::Handler => {
                            let _termination = Termination { socket, count };
                            entered.notify_one();
                            pending().await
                        }
                        Work::Writer => {
                            let mut result = serde_json::Map::new();
                            result.insert("large".into(), "x".repeat(4096).into());
                            Response::Success(SuccessResponse::new(request.id, result))
                        }
                        Work::Idle | Work::Partial => {
                            dispatch(request, Instant::now(), configuration())
                        }
                    }
                }
            },
        )
        .await;
        result.and(server.shutdown())
    }));
    let setup = async {
        accepted.notified().await;
        match work {
            Work::Idle => {}
            Work::Partial => {
                client.write_all(b"{\"version\":").await.unwrap();
                read.notified().await;
            }
            Work::Handler | Work::Writer => {
                client
                    .write_all(b"{\"version\":1,\"type\":\"request\",\"id\":1,\"method\":\"system.status\",\"params\":{}}\n")
                    .await
                    .unwrap();
                match work {
                    Work::Handler => entered.notified().await,
                    Work::Writer => stalled.notified().await,
                    Work::Idle | Work::Partial => unreachable!(),
                }
            }
        }
    };
    tokio::select! {
        result = &mut running => panic!("owner stopped early: {result:?}"),
        result = timeout(Duration::from_secs(5), setup) => result.unwrap(),
    }
    drop(running);
    assert!(socket.exists());
    assert_eq!(terminated.load(Ordering::SeqCst), 0);
    timeout(Duration::from_secs(5), async {
        while socket.exists() {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    let expected = match work {
        Work::Handler => 3,
        Work::Idle | Work::Partial | Work::Writer => 2,
    };
    assert_eq!(terminated.load(Ordering::SeqCst), expected);
    let mut remaining = Vec::new();
    timeout(Duration::from_secs(5), client.read_to_end(&mut remaining))
        .await
        .unwrap()
        .unwrap();
    IpcServer::bind(temp.path()).unwrap().shutdown().unwrap();
}

#[tokio::test]
async fn caller_drop_joins_idle_client_before_socket_cleanup() {
    cancellation(Work::Idle).await;
}

#[tokio::test]
async fn caller_drop_joins_partial_reader_before_socket_cleanup() {
    cancellation(Work::Partial).await;
}

#[tokio::test]
async fn caller_drop_joins_admitted_handler_before_socket_cleanup() {
    cancellation(Work::Handler).await;
}

#[tokio::test]
async fn caller_drop_joins_stalled_writer_before_socket_cleanup() {
    cancellation(Work::Writer).await;
}

#[tokio::test(start_paused = true)]
async fn cancelled_owner_retains_socket_through_one_second_forced_drain_and_join() {
    let temp = tempfile::tempdir().unwrap();
    let server = IpcServer::bind(temp.path()).unwrap();
    let socket = server.socket_path().to_path_buf();
    let terminated = Arc::new(AtomicUsize::new(0));
    let termination = Termination {
        socket: socket.clone(),
        count: terminated.clone(),
    };
    let (ready, started) = tokio::sync::oneshot::channel();
    let (draining, drain_started) = tokio::sync::oneshot::channel();
    let (finished, completion) = tokio::sync::oneshot::channel();
    let mut running = Box::pin(supervise_until(pending(), move |shutdown| async move {
        let mut tasks = JoinSet::new();
        tasks.spawn(async move {
            let _termination = termination;
            ready.send(()).unwrap();
            pending::<()>().await;
        });
        let _ = shutdown.await;
        draining.send(()).unwrap();
        drain(&mut tasks, Limits::default().drain).await;
        let result = server.shutdown();
        finished.send(()).unwrap();
        result
    }));
    tokio::select! {
        result = &mut running => panic!("owner stopped early: {result:?}"),
        result = started => result.unwrap(),
    }
    drop(running);
    drain_started.await.unwrap();
    let drain_start = Instant::now();
    tokio::time::advance(Duration::from_millis(999)).await;
    assert!(socket.exists());
    assert_eq!(terminated.load(Ordering::SeqCst), 0);
    tokio::time::advance(Duration::from_millis(1)).await;
    timeout(Duration::from_secs(5), completion)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(drain_start.elapsed(), Duration::from_secs(1));
    assert!(!socket.exists());
    assert_eq!(terminated.load(Ordering::SeqCst), 1);
    IpcServer::bind(temp.path()).unwrap().shutdown().unwrap();
}

#[derive(Clone, Copy)]
enum Replacement {
    File,
    Symlink,
    Socket,
}

#[tokio::test]
async fn cancelled_owner_preserves_replacement_objects() {
    for replacement in [Replacement::File, Replacement::Symlink, Replacement::Socket] {
        let temp = tempfile::tempdir().unwrap();
        let server = IpcServer::bind(temp.path()).unwrap();
        let socket = server.socket_path().to_path_buf();
        let (ready, started) = tokio::sync::oneshot::channel();
        let (finished, completion) = tokio::sync::oneshot::channel();
        let mut running = Box::pin(supervise_until(pending(), move |shutdown| async move {
            let result = serve(&server, Instant::now(), configuration(), async {
                ready.send(()).unwrap();
                shutdown.await.unwrap_or(Ok(()))
            })
            .await;
            let result = result.and(server.shutdown());
            finished.send(()).unwrap();
            result
        }));
        tokio::select! {
            result = &mut running => panic!("owner stopped early: {result:?}"),
            result = started => result.unwrap(),
        }
        std::fs::rename(&socket, temp.path().join("original.sock")).unwrap();
        let replacement_server = match replacement {
            Replacement::File => {
                std::fs::write(&socket, "replacement").unwrap();
                None
            }
            Replacement::Symlink => {
                std::os::unix::fs::symlink("missing-target", &socket).unwrap();
                None
            }
            Replacement::Socket => Some(IpcServer::bind(temp.path()).unwrap()),
        };
        drop(running);
        timeout(Duration::from_secs(5), completion)
            .await
            .unwrap()
            .unwrap();
        match replacement {
            Replacement::File => {
                assert_eq!(std::fs::read_to_string(&socket).unwrap(), "replacement");
            }
            Replacement::Symlink => {
                assert_eq!(
                    std::fs::read_link(&socket).unwrap(),
                    PathBuf::from("missing-target")
                );
            }
            Replacement::Socket => {
                let client = tokio::net::UnixStream::connect(&socket).await.unwrap();
                drop(client);
                replacement_server.unwrap().shutdown().unwrap();
            }
        }
    }
}
