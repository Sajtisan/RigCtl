//! Daemon lifecycle. Unimplemented foundation and subsystem stages are explicit
//! integration points; they do not read configuration or touch hardware yet.

use std::{future::Future, io, path::Path};

use rigctl_ipc::{RigCtlError, error_codes};

use tokio::signal::unix::{SignalKind, signal};

use crate::ipc::IpcServer;

pub struct Application {
    ipc_server: IpcServer,
}

impl Application {
    /// Start using the session's standard XDG runtime directory.
    pub fn start_defaults() -> io::Result<Self> {
        initialize_stages();
        let ipc_server =
            IpcServer::bind_defaults().map_err(|error| context("starting IPC server", error))?;
        Ok(Self { ipc_server })
    }

    /// `runtime_dir` is the RigCtl directory itself, not its XDG parent.
    /// An active Tokio runtime is required to bind the listener.
    pub fn start(runtime_dir: impl AsRef<Path>) -> io::Result<Self> {
        initialize_stages();
        let ipc_server =
            IpcServer::bind(runtime_dir).map_err(|error| context("starting IPC server", error))?;
        Ok(Self { ipc_server })
    }

    pub fn socket_path(&self) -> &Path {
        self.ipc_server.socket_path()
    }

    /// Retain the listener until shutdown. Request acceptance and dispatch are
    /// separate work; a bound socket does not promise command readiness yet.
    pub async fn run_until<F>(self, shutdown: F) -> io::Result<()>
    where
        F: Future<Output = io::Result<()>>,
    {
        let shutdown_result = shutdown.await;
        let cleanup_result = self.ipc_server.shutdown();
        // Cleanup must run even when the shutdown source reports an error.
        shutdown_result.and(cleanup_result)
    }
}

pub async fn run() -> Result<(), RigCtlError> {
    // Register both handlers before exposing the listener to clients.
    let mut interrupt = signal(SignalKind::interrupt())
        .map_err(|error| public_lifecycle_error("registering SIGINT handler", &error))?;
    let mut terminate = signal(SignalKind::terminate())
        .map_err(|error| public_lifecycle_error("registering SIGTERM handler", &error))?;

    let app = Application::start_defaults().map_err(|error| {
        public_lifecycle_error(
            "starting IPC server (check XDG_RUNTIME_DIR and runtime path)",
            &error,
        )
    })?;
    app.run_until(async move {
        let received = tokio::select! {
            received = interrupt.recv() => received,
            received = terminate.recv() => received,
        };
        received.ok_or_else(|| io::Error::other("shutdown signal stream closed"))
    })
    .await
    .map_err(|error| public_lifecycle_error("shutting down daemon", &error))
}

fn initialize_stages() {
    initialize_application();
    initialize_logging();
    load_configuration();
    restore_persistent_state();
    initialize_mouse();
    initialize_keyboard();
    initialize_audio();
}

// These stages are deliberately no-ops until their respective issues supply
// fallible initialization and resources owned by Application.
fn initialize_application() {}
fn initialize_logging() {}
fn load_configuration() {}
fn restore_persistent_state() {}
fn initialize_mouse() {}
fn initialize_keyboard() {}
fn initialize_audio() {}

fn context(operation: &str, error: io::Error) -> io::Error {
    io::Error::new(error.kind(), format!("{operation}: {error}"))
}

/// Lifecycle errors are operation failures, not client-side daemon unavailability.
/// Keep source errors local; only this controlled context crosses the boundary.
pub fn public_lifecycle_error(operation: &'static str, error: &io::Error) -> RigCtlError {
    let code = match error.kind() {
        io::ErrorKind::PermissionDenied => error_codes::PERMISSION_DENIED,
        io::ErrorKind::TimedOut => error_codes::TIMEOUT,
        io::ErrorKind::AddrInUse | io::ErrorKind::AlreadyExists => error_codes::CONFLICT,
        _ => error_codes::INTERNAL_ERROR,
    };
    RigCtlError::new(code, format!("{operation} failed"))
}
