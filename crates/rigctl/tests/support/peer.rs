use rigctl::client::IpcClient;
use rigctl_ipc::Request;
use std::future::Future;
use tempfile::TempDir;
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    net::{UnixListener, UnixStream},
};

pub async fn bounded<T>(contract: &str, scenario: impl Future<Output = T>) -> T {
    tokio::time::timeout(std::time::Duration::from_secs(5), scenario)
        .await
        .unwrap_or_else(|_| panic!("{contract}: exceeded five-second test deadline"))
}

/// Owns the private socket directory; no default endpoint or user state is used.
pub struct Peer {
    pub client: IpcClient,
    stream: BufReader<UnixStream>,
    _directory: TempDir,
}

impl Peer {
    pub async fn connect() -> Self {
        let directory = tempfile::tempdir().expect("create peer directory");
        let socket = directory.path().join("peer.sock");
        let listener = UnixListener::bind(&socket).expect("bind test-owned peer");
        let client = IpcClient::connect(&socket)
            .await
            .expect("connect public client to peer");
        let (stream, _) = listener.accept().await.expect("accept public client");
        Self {
            _directory: directory,
            client,
            stream: BufReader::new(stream),
        }
    }

    pub async fn read_request(&mut self) -> Request {
        let mut line = String::new();
        assert!(
            self.stream
                .read_line(&mut line)
                .await
                .expect("read request JSONL")
                > 0,
            "client disconnected before request"
        );
        serde_json::from_str(&line)
            .unwrap_or_else(|error| panic!("invalid request {line:?}: {error}"))
    }

    pub async fn write(&mut self, bytes: &[u8]) {
        self.stream
            .get_mut()
            .write_all(bytes)
            .await
            .expect("write test peer frames");
    }

    pub async fn write_frames(&mut self, frames: &[&str]) {
        let mut wire = frames.join("\n");
        wire.push('\n');
        self.write(wire.as_bytes()).await;
    }

    pub async fn close(&mut self) {
        self.stream
            .get_mut()
            .shutdown()
            .await
            .expect("close peer write half");
    }
}
