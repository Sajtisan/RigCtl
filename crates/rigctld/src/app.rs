//! Daemon lifecycle. Configuration is loaded read-only into one startup
//! snapshot. Persistent state and subsystem stages are explicit integration
//! points; they do not touch hardware yet.

use std::{future::Future, io, path::Path};

use rigctl_ipc::{RigCtlError, error_codes};

use tokio::signal::unix::{SignalKind, signal};
use tokio::sync::oneshot;
use tracing::instrument::WithSubscriber;

use crate::{
    ipc::IpcServer,
    paths::RigCtlPaths,
    startup::{self, StartupConfiguration},
};

pub struct Application {
    ipc_server: IpcServer,
    started: tokio::time::Instant,
    configuration: StartupConfiguration,
}

impl Application {
    /// Start using the session's standard XDG environment: the standard
    /// runtime directory and a configuration snapshot loaded from it.
    pub fn start_defaults() -> io::Result<Self> {
        // The startup timestamp precedes loading, so reported uptime includes
        // the configuration read as the IPC uptime contract requires.
        let started = tokio::time::Instant::now();
        let paths = RigCtlPaths::from_environment();
        Self::start_with(started, IpcServer::bind_defaults, load_logged(&paths))
    }

    /// `runtime_dir` is the RigCtl directory itself, not its XDG parent.
    /// An active Tokio runtime is required to bind the listener.
    /// This runtime-only constructor never reads configuration, state or
    /// HOME; status reports `not_loaded`.
    pub fn start(runtime_dir: impl AsRef<Path>) -> io::Result<Self> {
        Self::start_with(
            tokio::time::Instant::now(),
            || IpcServer::bind(runtime_dir),
            StartupConfiguration::NotLoaded,
        )
    }

    /// The same injected paths select the listener runtime and the
    /// configuration; no process environment is read.
    pub fn start_with_paths(paths: &RigCtlPaths) -> io::Result<Self> {
        let started = tokio::time::Instant::now();
        let runtime_dir = paths
            .runtime_dir()
            .map_err(|error| io::Error::other(error.message))?;
        Self::start_with(started, || IpcServer::bind(runtime_dir), load_logged(paths))
    }

    fn start_with(
        started: tokio::time::Instant,
        bind: impl FnOnce() -> io::Result<IpcServer>,
        configuration: StartupConfiguration,
    ) -> io::Result<Self> {
        initialize_stages();
        let ipc_server = bind().map_err(startup_error)?;
        tracing::info!(
            operation = "bind",
            subsystem = "ipc",
            backend = "unix_socket",
            "IPC listener bound; serving requests"
        );
        Ok(Self {
            ipc_server,
            started,
            configuration,
        })
    }

    pub fn socket_path(&self) -> &Path {
        self.ipc_server.socket_path()
    }

    /// Serve bounded client work until shutdown or a fatal listener failure.
    ///
    /// Once polled, a lifecycle supervisor owns the server through teardown.
    /// Dropping this future requests shutdown; cleanup completes asynchronously
    /// while the Tokio runtime remains alive. An unpolled future owns no tasks.
    pub async fn run_until<F>(self, shutdown: F) -> io::Result<()>
    where
        F: Future<Output = io::Result<()>>,
    {
        supervise_until(shutdown, move |shutdown| self.run_owned(shutdown)).await
    }

    async fn run_owned(self, shutdown: oneshot::Receiver<io::Result<()>>) -> io::Result<()> {
        // Closing the caller's sender is cancellation, not a lifecycle failure.
        // Status publishes this snapshot view; no query reopens a file.
        let configuration = self.configuration.status();
        let shutdown_result =
            crate::ipc::serving::serve(&self.ipc_server, self.started, configuration, async {
                shutdown.await.unwrap_or(Ok(()))
            })
            .await;
        tracing::info!(
            operation = "shutdown",
            subsystem = "daemon",
            "Daemon shutting down"
        );
        if let Err(error) = &shutdown_result {
            log_failure("serve_or_shutdown", "daemon", error);
        }
        let cleanup_result = self.ipc_server.shutdown();
        if let Err(error) = &cleanup_result {
            log_failure("cleanup", "ipc", error);
        }
        if shutdown_result.is_ok() && cleanup_result.is_ok() {
            tracing::info!(
                operation = "shutdown",
                subsystem = "daemon",
                "Daemon stopped"
            );
        }
        // Cleanup must run even when the shutdown source reports an error.
        shutdown_result.and(cleanup_result)
    }
}

/// Start exactly one lifecycle owner, not a cleanup task from Drop. Its handle
/// may be detached by caller cancellation, but its server/child tree remains
/// owned until bounded serving teardown and socket cleanup have both finished.
/// The caller's shutdown future stays local: it need not be Send or 'static.
pub(crate) async fn supervise_until<F, S>(
    shutdown: F,
    supervisor: impl FnOnce(oneshot::Receiver<io::Result<()>>) -> S,
) -> io::Result<()>
where
    F: Future<Output = io::Result<()>>,
    S: Future<Output = io::Result<()>> + Send + 'static,
{
    let (requested, received) = oneshot::channel();
    let mut owner = tokio::spawn(supervisor(received).with_current_subscriber());
    tokio::pin!(shutdown);
    let result = tokio::select! {
        biased;
        result = &mut owner => result,
        result = &mut shutdown => {
            let _ = requested.send(result);
            owner.await
        }
    };
    result
        .map_err(|error| io::Error::other(format!("daemon lifecycle supervisor failed: {error}")))?
}

pub async fn run() -> Result<(), RigCtlError> {
    crate::logging::initialize();
    tracing::info!(
        operation = "startup",
        subsystem = "daemon",
        "Daemon starting"
    );
    // Register both handlers before exposing the listener to clients.
    let mut interrupt = signal(SignalKind::interrupt()).map_err(|error| {
        log_failure("register_sigint", "daemon", &error);
        public_lifecycle_error("registering SIGINT handler", &error)
    })?;
    let mut terminate = signal(SignalKind::terminate()).map_err(|error| {
        log_failure("register_sigterm", "daemon", &error);
        public_lifecycle_error("registering SIGTERM handler", &error)
    })?;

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
        tracing::debug!(
            operation = "receive_signal",
            subsystem = "daemon",
            "Shutdown signal received"
        );
        received.ok_or_else(|| io::Error::other("shutdown signal stream closed"))
    })
    .await
    .map_err(|error| public_lifecycle_error("shutting down daemon", &error))
}

fn initialize_stages() {
    tracing::debug!(
        operation = "initialize_stages",
        subsystem = "daemon",
        "State and hardware startup stages remain placeholders"
    );
    initialize_application();
    restore_persistent_state();
    initialize_mouse();
    initialize_keyboard();
    initialize_audio();
}

// These stages are deliberately no-ops until their respective issues supply
// fallible initialization and resources owned by Application. Configuration
// loading is real and owned by the constructors through `load_logged`.
fn initialize_application() {}
fn restore_persistent_state() {}
fn initialize_mouse() {}
fn initialize_keyboard() {}
fn initialize_audio() {}

/// Load and log the startup configuration snapshot. The structured event
/// records only the outcome, the failing document and a controlled error
/// code, never document contents or private paths.
fn load_logged(paths: &RigCtlPaths) -> StartupConfiguration {
    let configuration = startup::load_configuration(paths);
    match &configuration {
        StartupConfiguration::NotLoaded => tracing::info!(
            operation = "load_configuration",
            subsystem = "configuration",
            outcome = "not_loaded",
            "Startup configuration not loaded by this constructor"
        ),
        StartupConfiguration::Defaults => tracing::info!(
            operation = "load_configuration",
            subsystem = "configuration",
            outcome = "defaults",
            "Global configuration absent; documented in-memory defaults apply"
        ),
        StartupConfiguration::Loaded(_) => tracing::info!(
            operation = "load_configuration",
            subsystem = "configuration",
            outcome = "loaded",
            "Global configuration loaded; configured references validated"
        ),
        StartupConfiguration::Degraded { error, .. } => {
            // The failing document is the source category: a controlled name,
            // never a path or document content. Base failures carry no
            // details and report the configuration itself.
            let document = error
                .details
                .as_ref()
                .and_then(|details| details.get("document"))
                .and_then(|document| document.as_str())
                .unwrap_or("configuration");
            tracing::warn!(
                operation = "load_configuration",
                subsystem = "configuration",
                outcome = "degraded",
                document = document,
                error_code = %error.code,
                "Startup configuration degraded; the daemon remains queryable"
            );
        }
    }
    configuration
}

fn startup_error(error: io::Error) -> io::Error {
    log_failure("bind", "ipc", &error);
    context("starting IPC server", error)
}

// Only controlled context and error classifications are logged, never source
// Display/Debug text, paths, configuration, or protocol payloads.
fn log_failure(operation: &'static str, subsystem: &'static str, error: &io::Error) {
    let public = public_lifecycle_error(operation, error);
    tracing::error!(operation, subsystem, error_code = %public.code, error_kind = ?error.kind(), "Daemon operation failed");
}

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
