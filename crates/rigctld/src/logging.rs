//! Process-wide daemon diagnostics. Library lifecycle users may install their own
//! subscriber; only `run()` installs the production subscriber.

use std::{env, io, io::Write};

use tracing::Subscriber;
use tracing_subscriber::{EnvFilter, filter::LevelFilter, fmt::MakeWriter, prelude::*};

/// Install before signal registration or any other daemon startup work. Logging
/// failure is never a daemon failure. Keep the existing subscriber if one exists.
pub fn initialize() {
    initialize_with_journal(tracing_journald::layer());
}

fn initialize_with_journal(journal: io::Result<tracing_journald::Layer>) {
    let subscriber = subscriber(env::var("RUST_LOG"), journal, &mut io::stderr(), io::stderr);
    if tracing::subscriber::set_global_default(subscriber).is_err() {
        let _ = writeln!(
            &mut io::stderr(),
            "rigctld: WARN operation=initialize_logging subsystem=logging: subscriber already installed; retaining existing subscriber"
        );
    }
}

fn subscriber<W>(
    rust_log: Result<String, env::VarError>,
    journal: io::Result<tracing_journald::Layer>,
    diagnostics: &mut dyn Write,
    writer: W,
) -> impl Subscriber + use<W>
where
    W: for<'a> MakeWriter<'a> + Send + Sync + 'static,
{
    let builder = || EnvFilter::builder().with_default_directive(LevelFilter::INFO.into());
    let filter = match rust_log {
        Ok(value) => builder().parse(value).ok(),
        Err(env::VarError::NotPresent) => Some(builder().parse("").expect("valid default filter")),
        Err(env::VarError::NotUnicode(_)) => None,
    }
    .unwrap_or_else(|| {
        // Do not echo the supplied filter or parser error: either can contain secrets.
        let _ = writeln!(diagnostics, "rigctld: WARN operation=initialize_logging subsystem=logging: invalid RUST_LOG; using INFO");
        builder().parse("").expect("valid default filter")
    });
    let journal = match journal {
        Ok(layer) => Some(layer.with_syslog_identifier("rigctld".into())),
        Err(_) => {
            // This warning bypasses filtering, including an explicit `off`.
            let _ = writeln!(
                diagnostics,
                "rigctld: WARN operation=initialize_logging subsystem=logging backend=journald: journal unavailable; continuing with stderr diagnostics"
            );
            None
        }
    };
    tracing_subscriber::registry()
        .with(filter)
        .with(journal)
        // journald ignores send failures after initialization. Always mirror to
        // stderr so a later journal outage cannot silently lose all diagnostics.
        .with(
            tracing_subscriber::fmt::layer()
                .with_ansi(false)
                .without_time()
                .with_writer(writer),
        )
}

#[cfg(test)]
#[path = "../../../test-support/process.rs"]
mod test_process;

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        process::Command,
        sync::{Arc, Mutex},
    };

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

    impl Capture {
        fn text(&self) -> String {
            String::from_utf8(self.0.lock().unwrap().clone()).unwrap()
        }
    }

    fn capture(filter: Result<String, env::VarError>, run: impl FnOnce()) -> (String, String) {
        let output = Capture::default();
        let mut diagnostics = Vec::new();
        let subscriber = subscriber(
            filter,
            Err(io::Error::other("SECRET journal failure")),
            &mut diagnostics,
            output.clone(),
        );
        tracing::subscriber::with_default(subscriber, run);
        (output.text(), String::from_utf8(diagnostics).unwrap())
    }

    fn levels() {
        tracing::info!(target: "rigctld::app", operation = "test", "info probe");
        tracing::debug!(target: "rigctld::app", "debug probe");
        tracing::trace!(target: "rigctld::app", "trace probe");
        tracing::debug!(target: "rigctld::ipc", "ipc probe");
    }

    #[test]
    fn default_filter_is_info_and_unavailable_journal_keeps_diagnostics() {
        let (output, diagnostics) = capture(Err(env::VarError::NotPresent), levels);
        assert!(output.contains("info probe"));
        assert!(!output.contains("debug probe"));
        assert!(!output.contains("trace probe"));
        assert!(!output.contains("ipc probe"));
        assert!(diagnostics.contains("journal unavailable; continuing with stderr"));
        assert!(!diagnostics.contains("SECRET"));
    }

    #[test]
    fn global_and_targeted_filters_control_debug_and_trace() {
        for (filter, debug, trace, ipc) in [
            ("debug", true, false, true),
            ("trace", true, true, true),
            ("info,rigctld::app=trace", true, true, false),
            ("rigctld::app=trace", true, true, false),
            ("warn,rigctld::ipc=debug", false, false, true),
        ] {
            let (output, _) = capture(Ok(filter.into()), levels);
            assert_eq!(output.contains("debug probe"), debug, "{filter}: {output}");
            assert_eq!(output.contains("trace probe"), trace, "{filter}: {output}");
            assert_eq!(output.contains("ipc probe"), ipc, "{filter}: {output}");
        }
    }

    #[test]
    fn empty_and_invalid_filters_use_info_without_echoing_input() {
        use std::{ffi::OsString, os::unix::ffi::OsStringExt};
        for filter in [
            Ok(String::new()),
            Ok("SECRET=not-a-level".into()),
            Err(env::VarError::NotUnicode(OsString::from_vec(
                b"SECRET\xff".to_vec(),
            ))),
        ] {
            let invalid = !matches!(&filter, Ok(value) if value.is_empty());
            let (output, diagnostics) = capture(filter, levels);
            assert!(output.contains("info probe"));
            assert!(!output.contains("debug probe"));
            assert_eq!(
                diagnostics.contains("invalid RUST_LOG; using INFO"),
                invalid
            );
            assert!(!diagnostics.contains("SECRET"));
        }
    }

    #[test]
    fn off_filters_events_but_not_unavailable_journal_warning() {
        let (output, diagnostics) = capture(Ok("off".into()), levels);
        assert!(output.is_empty());
        assert!(diagnostics.contains("journal unavailable"));
    }

    #[test]
    fn lifecycle_events_are_structured_and_do_not_claim_placeholder_success() {
        let temp = tempfile::tempdir().unwrap();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let (output, _) = capture(Ok("trace".into()), || {
            runtime.block_on(async {
                let app = crate::Application::start(temp.path()).unwrap();
                app.run_until(async { Ok(()) }).await.unwrap();
            })
        });
        assert!(
            output.contains("operation=\"bind\" subsystem=\"ipc\" backend=\"unix_socket\""),
            "{output}"
        );
        assert!(output.contains("serving requests"));
        assert!(!output.contains("request dispatch not implemented"));
        assert!(output.contains("operation=\"shutdown\" subsystem=\"daemon\""));
        assert!(output.contains("Daemon stopped"));
        assert!(!output.contains(&temp.path().display().to_string()));
        assert!(!output.contains("configuration loaded"));
        assert!(!output.contains("hardware initialized"));
        // One placeholder diagnostic, bind, shutdown start, shutdown completion.
        assert_eq!(output.lines().count(), 4, "{output}");
    }

    #[test]
    fn startup_configuration_events_report_outcome_without_documents_or_paths() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        for (global_document, expected_event) in [
            (
                None,
                r#"operation="load_configuration" subsystem="configuration" outcome="defaults""#,
            ),
            (
                Some("schema_version = 1"),
                r#"operation="load_configuration" subsystem="configuration" outcome="loaded""#,
            ),
            (
                Some("not a valid document"),
                r#"operation="load_configuration" subsystem="configuration" outcome="degraded" document="config" error_code=invalid_value"#,
            ),
            (
                // A valid global document naming an absent mouse profile
                // exercises the referenced-document degradation path.
                Some("schema_version = 1\n[mouse]\ndefault_profile = 'missing'\n"),
                r#"operation="load_configuration" subsystem="configuration" outcome="degraded" document="mouse_profile" error_code=invalid_profile"#,
            ),
        ] {
            let temp = tempfile::tempdir().unwrap();
            if let Some(global_document) = global_document {
                let config_dir = temp.path().join("config/rigctl");
                std::fs::create_dir_all(&config_dir).unwrap();
                std::fs::write(config_dir.join("config.toml"), global_document).unwrap();
            }
            let (output, _) = capture(Ok("trace".into()), || {
                let paths = crate::paths::RigCtlPaths::from_env(|name| match name {
                    "XDG_CONFIG_HOME" => Some(temp.path().join("config").into_os_string()),
                    "XDG_STATE_HOME" => Some(temp.path().join("state").into_os_string()),
                    "XDG_RUNTIME_DIR" => Some(temp.path().join("runtime").into_os_string()),
                    _ => None,
                });
                runtime.block_on(async {
                    let app = crate::Application::start_with_paths(&paths).unwrap();
                    app.run_until(async { Ok(()) }).await.unwrap();
                })
            });
            assert!(output.contains(expected_event), "{output}");
            assert!(
                !output.contains(&temp.path().display().to_string()),
                "{output}"
            );
            assert!(!output.contains("not a valid document"), "{output}");
            assert!(!output.contains("schema_version"), "{output}");
        }
    }

    #[test]
    fn failures_preserve_returns_cleanup_and_sensitive_source_data() {
        let temp = tempfile::tempdir().unwrap();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let secret =
            "credentials=SECRET pairing=SECRET private_key=SECRET config=SECRET traffic=SECRET";
        let (output, _) = capture(Ok("trace".into()), || {
            runtime.block_on(async {
                let path = temp.path().join("SECRET-identifier");
                let app = crate::Application::start(&path).unwrap();
                let socket = app.socket_path().to_path_buf();
                assert!(crate::Application::start(&path).is_err());
                let error = app
                    .run_until(async { Err(io::Error::new(io::ErrorKind::TimedOut, secret)) })
                    .await
                    .unwrap_err();
                assert_eq!(error.to_string(), secret);
                assert_eq!(error.kind(), io::ErrorKind::TimedOut);
                let public = crate::app::public_lifecycle_error("shutting down daemon", &error);
                assert_eq!(public.code, "timeout");
                assert_eq!(public.message, "shutting down daemon failed");
                assert!(!socket.exists());
            })
        });
        assert!(output.contains("error_code=conflict"), "{output}");
        assert!(output.contains("error_code=timeout"));
        assert!(!output.contains("SECRET"));
        assert!(!output.contains("Daemon stopped"));
    }

    #[test]
    fn diagnostic_write_failure_preserves_operation_error_and_cleanup() {
        struct Broken;
        impl Write for Broken {
            fn write(&mut self, _: &[u8]) -> io::Result<usize> {
                Err(io::ErrorKind::BrokenPipe.into())
            }
            fn flush(&mut self) -> io::Result<()> {
                Err(io::ErrorKind::BrokenPipe.into())
            }
        }
        let subscriber = subscriber(
            Ok("trace".into()),
            Err(io::Error::other("journal unavailable")),
            &mut Broken,
            || Broken,
        );
        let temp = tempfile::tempdir().unwrap();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        tracing::subscriber::with_default(subscriber, || {
            runtime.block_on(async {
                let app = crate::Application::start(temp.path()).unwrap();
                let socket = app.socket_path().to_path_buf();
                let error = app
                    .run_until(async { Err(io::Error::other("original failure")) })
                    .await
                    .unwrap_err();
                assert_eq!(error.to_string(), "original failure");
                assert!(!socket.exists());
            });
        });
    }

    #[test]
    fn simultaneous_shutdown_and_cleanup_failures_are_logged_without_changing_precedence() {
        let temp = tempfile::tempdir().unwrap();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let (output, _) = capture(Ok("info".into()), || {
            runtime.block_on(async {
                let path = temp.path().join("runtime");
                let app = crate::Application::start(&path).unwrap();
                std::fs::rename(&path, temp.path().join("moved")).unwrap();
                std::fs::write(&path, "SECRET").unwrap();
                let error = app
                    .run_until(async { Err(io::Error::other("primary SECRET")) })
                    .await
                    .unwrap_err();
                assert_eq!(error.to_string(), "primary SECRET");
            })
        });
        assert!(output.contains("operation=\"serve_or_shutdown\""));
        assert!(output.contains("operation=\"cleanup\""));
        assert!(!output.contains("SECRET"));
        assert!(!output.contains("Daemon stopped"));
    }

    #[tokio::test]
    async fn scoped_subscriber_receives_shutdown_failure_without_private_data() {
        use tracing::instrument::WithSubscriber;

        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("SECRET-runtime");
        let output = Capture::default();
        let subscriber = subscriber(
            Ok("trace".into()),
            Err(io::Error::other("journal unavailable")),
            &mut io::sink(),
            output.clone(),
        );
        let lifecycle = async {
            let app = crate::Application::start(&path).unwrap();
            let socket = app.socket_path().to_path_buf();
            let error = app
                .run_until(async { Err(io::Error::new(io::ErrorKind::TimedOut, "SECRET error")) })
                .await
                .unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::TimedOut);
            assert_eq!(error.to_string(), "SECRET error");
            assert!(!socket.exists());
        }
        .with_subscriber(subscriber);
        tokio::time::timeout(std::time::Duration::from_secs(5), lifecycle)
            .await
            .unwrap();

        let text = output.text();
        assert!(!text.contains("SECRET"), "{text}");
        assert!(!text.contains("Daemon stopped"), "{text}");
        assert!(text.contains("operation=\"serve_or_shutdown\""), "{text}");
        assert!(text.contains("error_code=timeout"), "{text}");
    }

    #[tokio::test]
    async fn scoped_subscriber_receives_cleanup_failure_and_preserves_primary_error() {
        use tracing::instrument::WithSubscriber;

        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("SECRET-runtime");
        let moved = temp.path().join("moved");
        let output = Capture::default();
        let subscriber = subscriber(
            Ok("trace".into()),
            Err(io::Error::other("journal unavailable")),
            &mut io::sink(),
            output.clone(),
        );
        let lifecycle = async {
            let app = crate::Application::start(&path).unwrap();
            let socket_name = app.socket_path().file_name().unwrap().to_owned();
            std::fs::rename(&path, &moved).unwrap();
            std::fs::write(&path, "SECRET replacement").unwrap();
            let error = app
                .run_until(async { Err(io::Error::other("SECRET primary")) })
                .await
                .unwrap_err();
            assert_eq!(error.to_string(), "SECRET primary");
            assert_eq!(std::fs::read(&path).unwrap(), b"SECRET replacement");
            assert!(moved.join(socket_name).exists());
        }
        .with_subscriber(subscriber);
        tokio::time::timeout(std::time::Duration::from_secs(5), lifecycle)
            .await
            .unwrap();

        let text = output.text();
        assert!(!text.contains("SECRET"), "{text}");
        assert!(!text.contains("Daemon stopped"), "{text}");
        assert!(text.contains("operation=\"serve_or_shutdown\""), "{text}");
        assert!(text.contains("operation=\"cleanup\""), "{text}");
    }

    #[tokio::test]
    async fn scoped_subscriber_survives_caller_cancellation_through_cleanup() {
        use std::time::Duration;
        use tracing::instrument::WithSubscriber;

        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("SECRET-runtime");
        let output = Capture::default();
        let subscriber = subscriber(
            Ok("trace".into()),
            Err(io::Error::other("journal unavailable")),
            &mut io::sink(),
            output.clone(),
        );
        let (started_tx, started_rx) = tokio::sync::oneshot::channel();
        let (socket_tx, socket_rx) = tokio::sync::oneshot::channel();
        let mut callers = tokio::task::JoinSet::new();
        callers.spawn(
            async move {
                let app = crate::Application::start(&path).unwrap();
                socket_tx.send(app.socket_path().to_path_buf()).unwrap();
                app.run_until(async {
                    started_tx.send(()).unwrap();
                    std::future::pending().await
                })
                .await
            }
            .with_subscriber(subscriber),
        );
        let socket = tokio::time::timeout(Duration::from_secs(5), socket_rx)
            .await
            .unwrap()
            .unwrap();
        tokio::time::timeout(Duration::from_secs(5), started_rx)
            .await
            .unwrap()
            .unwrap();
        assert!(socket.exists());
        callers.abort_all();
        assert!(
            tokio::time::timeout(Duration::from_secs(5), callers.join_next())
                .await
                .unwrap()
                .unwrap()
                .unwrap_err()
                .is_cancelled()
        );
        tokio::time::timeout(Duration::from_secs(5), async {
            while socket.exists() {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();

        let text = output.text();
        assert!(!text.contains("SECRET"), "{text}");
        assert!(text.contains("Daemon shutting down"), "{text}");
        assert!(text.contains("Daemon stopped"), "{text}");
    }

    #[test]
    fn global_initialization_is_isolated_and_repeated_installation_is_nonfatal() {
        const CHILD: &str = "RIGCTL_LOGGING_TEST_CHILD";
        if env::var_os(CHILD).is_some() {
            initialize_with_journal(Err(io::Error::other("SECRET")));
            initialize_with_journal(Err(io::Error::other("SECRET")));
            tracing::info!(operation = "test", "subscriber installation probe");
            return;
        }
        let mut command = Command::new(env::current_exe().unwrap());
        command
            .args([
                "--exact",
                "logging::tests::global_initialization_is_isolated_and_repeated_installation_is_nonfatal",
            ])
            .env(CHILD, "1")
            .env("RUST_LOG", "info");
        let output = super::test_process::TestChild::spawn(&mut command)
            .wait_output("isolated global subscriber installation");
        assert!(output.status.success(), "{output:?}");
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert!(stderr.contains("subscriber already installed; retaining existing subscriber"));
        assert!(stderr.contains("subscriber installation probe"));
        assert!(stderr.contains("journal unavailable"));
        assert!(!stderr.contains("SECRET"));
        assert!(
            !String::from_utf8(output.stdout)
                .unwrap()
                .contains("subscriber installation probe")
        );
    }

    #[test]
    #[ignore = "requires a running, readable system journal; run separately"]
    fn real_journal_receives_structured_event() {
        let journal = tracing_journald::layer().expect("journal socket available");
        let subscriber = subscriber(Ok("info".into()), Ok(journal), &mut io::sink(), io::stderr);
        tracing::subscriber::with_default(subscriber, || {
            tracing::info!(
                operation = "journal_probe",
                subsystem = "logging",
                "RigCtl journal integration probe"
            );
        });
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            let output = Command::new("journalctl")
                .args([
                    "--no-pager",
                    "-o",
                    "json",
                    "-t",
                    "rigctld",
                    &format!("_PID={}", std::process::id()),
                ])
                .output()
                .unwrap();
            let found = String::from_utf8_lossy(&output.stdout).lines().any(|line| {
                let event: serde_json::Value = serde_json::from_str(line).unwrap();
                event["MESSAGE"] == "RigCtl journal integration probe"
                    && event["F_OPERATION"] == "journal_probe"
                    && event["F_SUBSYSTEM"] == "logging"
            });
            if output.status.success() && found {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "journal event not readable: {output:?}"
            );
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    }
}
