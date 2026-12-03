#[path = "support/async_wait.rs"]
mod async_wait;

use std::{
    io::{self, Write},
    sync::{Arc, Mutex},
};

use rigctld::Application;
use tempfile::tempdir;
use tracing::instrument::WithSubscriber;
use tracing_subscriber::fmt::MakeWriter;

#[derive(Clone, Default)]
struct Capture(Arc<Mutex<Vec<u8>>>);

impl Write for Capture {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl<'a> MakeWriter<'a> for Capture {
    type Writer = Self;

    fn make_writer(&'a self) -> Self::Writer {
        self.clone()
    }
}

async fn scoped_lifecycle_logging() {
    let temp = tempdir().unwrap();
    let capture = Capture::default();
    let subscriber = tracing_subscriber::fmt()
        .with_ansi(false)
        .without_time()
        .with_writer(capture.clone())
        .finish();

    async_wait::bounded(
        "scoped lifecycle",
        async {
            let app = Application::start(temp.path()).unwrap();
            let socket = app.socket_path().to_path_buf();
            assert!(socket.exists());
            app.run_until(async { Ok(()) }).await.unwrap();
            assert!(!socket.exists(), "owned socket was not cleaned up");
        }
        .with_subscriber(subscriber),
    )
    .await;

    let output = String::from_utf8(capture.0.lock().unwrap().clone()).unwrap();
    let missing: Vec<_> = [
        "IPC listener bound; serving requests",
        "Daemon shutting down",
        "Daemon stopped",
    ]
    .into_iter()
    .filter(|message| !output.contains(message))
    .collect();
    assert!(
        missing.is_empty(),
        "missing {missing:?}; captured:\n{output}"
    );
}

#[tokio::test]
async fn scoped_lifecycle_logging_current_thread() {
    scoped_lifecycle_logging().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn scoped_lifecycle_logging_multi_thread() {
    scoped_lifecycle_logging().await;
}
