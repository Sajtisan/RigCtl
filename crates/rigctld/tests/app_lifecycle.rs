#[path = "support/async_wait.rs"]
mod async_wait;
use async_wait::bounded;

use std::{fs, future, io, os::unix::fs::symlink};

use rigctld::Application;
use tempfile::tempdir;
use tokio::{net::UnixStream, sync::oneshot};

#[tokio::test]
async fn waits_for_shutdown_without_hardware_and_cleans_up_for_restart() {
    let temp = tempdir().unwrap();
    let runtime = temp.path().join("rigctl");
    let app = Application::start(&runtime).unwrap();
    let socket = app.socket_path().to_path_buf();
    let (shutdown, received) = oneshot::channel();
    let (running, started) = oneshot::channel();
    let mut tasks = tokio::task::JoinSet::new();
    let task = tasks.spawn(app.run_until(async {
        running.send(()).unwrap();
        received.await.map_err(io::Error::other)
    }));
    // Observe the shutdown future being polled before checking that it waits.
    bounded("shutdown future readiness handshake", started)
        .await
        .expect("daemon dropped readiness sender");

    let _client = bounded(
        "connect to retained lifecycle listener",
        UnixStream::connect(&socket),
    )
    .await
    .expect("lifecycle listener refused connection");
    assert!(!task.is_finished(), "daemon must wait for shutdown");
    shutdown.send(()).unwrap();
    bounded("daemon shutdown task", tasks.join_next())
        .await
        .expect("shutdown task missing")
        .expect("shutdown task panicked")
        .expect("daemon shutdown failed");

    assert!(!socket.exists());
    assert!(runtime.is_dir());
    let restarted = Application::start(&runtime).unwrap();
    restarted.run_until(async { Ok(()) }).await.unwrap();
    assert!(!socket.exists());
}

#[tokio::test]
async fn failed_shutdown_future_still_cleans_up() {
    let temp = tempdir().unwrap();
    let app = Application::start(temp.path()).unwrap();
    let socket = app.socket_path().to_path_buf();
    let error = app
        .run_until(async { Err(io::Error::other("injected shutdown failure")) })
        .await
        .unwrap_err();
    assert_eq!(error.to_string(), "injected shutdown failure");
    assert!(!socket.exists());
}

#[tokio::test]
async fn dropping_application_cleans_up() {
    let temp = tempdir().unwrap();
    let app = Application::start(temp.path()).unwrap();
    let socket = app.socket_path().to_path_buf();
    drop(app);
    assert!(!socket.exists());
}

#[tokio::test]
async fn cancelling_running_application_cleans_up() {
    let temp = tempdir().unwrap();
    let app = Application::start(temp.path()).unwrap();
    let socket = app.socket_path().to_path_buf();
    let (running, started) = oneshot::channel();
    let mut tasks = tokio::task::JoinSet::new();
    let task = tasks.spawn(app.run_until(async {
        running.send(()).unwrap();
        future::pending().await
    }));
    bounded("shutdown future readiness handshake", started)
        .await
        .expect("daemon dropped readiness sender");
    task.abort();
    assert!(
        bounded("cancelled daemon task", tasks.join_next())
            .await
            .expect("cancelled task missing")
            .unwrap_err()
            .is_cancelled()
    );
    assert!(!socket.exists());
}

#[tokio::test]
async fn occupied_socket_is_preserved_and_original_listener_still_works() {
    let temp = tempdir().unwrap();
    let app = Application::start(temp.path()).unwrap();
    assert!(Application::start(temp.path()).is_err());
    let _client = bounded(
        "connect to original occupied listener",
        UnixStream::connect(app.socket_path()),
    )
    .await
    .expect("original listener must remain available");
    app.run_until(async { Ok(()) }).await.unwrap();
}

#[tokio::test]
async fn occupied_regular_file_is_preserved() {
    let temp = tempdir().unwrap();
    let socket = temp.path().join("rigctld.sock");
    fs::write(&socket, "keep me").unwrap();
    assert!(Application::start(temp.path()).is_err());
    assert_eq!(fs::read_to_string(socket).unwrap(), "keep me");
}

#[tokio::test]
async fn cleanup_succeeds_if_socket_was_already_removed() {
    let temp = tempdir().unwrap();
    let app = Application::start(temp.path()).unwrap();
    fs::remove_file(app.socket_path()).unwrap();
    app.run_until(async { Ok(()) }).await.unwrap();
}

#[tokio::test]
async fn cleanup_preserves_replacement_file() {
    let temp = tempdir().unwrap();
    let app = Application::start(temp.path()).unwrap();
    let socket = app.socket_path().to_path_buf();
    fs::rename(&socket, temp.path().join("original.sock")).unwrap();
    fs::write(&socket, "replacement").unwrap();
    app.run_until(async { Ok(()) }).await.unwrap();
    assert_eq!(fs::read_to_string(socket).unwrap(), "replacement");
}

#[tokio::test]
async fn cleanup_preserves_replacement_socket() {
    let temp = tempdir().unwrap();
    let original = Application::start(temp.path()).unwrap();
    let socket = original.socket_path().to_path_buf();
    fs::rename(&socket, temp.path().join("original.sock")).unwrap();
    let replacement = Application::start(temp.path()).unwrap();
    original.run_until(async { Ok(()) }).await.unwrap();
    let _client = bounded(
        "connect to retained lifecycle listener",
        UnixStream::connect(&socket),
    )
    .await
    .expect("lifecycle listener refused connection");
    replacement.run_until(async { Ok(()) }).await.unwrap();
    assert!(!socket.exists());
}

#[tokio::test]
async fn cleanup_preserves_replacement_symlink() {
    let temp = tempdir().unwrap();
    let app = Application::start(temp.path()).unwrap();
    let socket = app.socket_path().to_path_buf();
    fs::rename(&socket, temp.path().join("original.sock")).unwrap();
    let target = temp.path().join("target");
    fs::write(&target, "keep target").unwrap();
    symlink(&target, &socket).unwrap();
    app.run_until(async { Ok(()) }).await.unwrap();
    assert!(
        fs::symlink_metadata(socket)
            .unwrap()
            .file_type()
            .is_symlink()
    );
    assert_eq!(fs::read_to_string(target).unwrap(), "keep target");
}

#[tokio::test]
async fn explicit_cleanup_failure_is_reported() {
    let temp = tempdir().unwrap();
    let runtime = temp.path().join("rigctl");
    let app = Application::start(&runtime).unwrap();
    fs::rename(&runtime, temp.path().join("moved-runtime")).unwrap();
    fs::write(&runtime, "blocking file").unwrap();
    let error = app.run_until(async { Ok(()) }).await.unwrap_err();
    assert!(error.to_string().contains("cleaning up IPC socket"));
    assert_eq!(fs::read_to_string(runtime).unwrap(), "blocking file");
}

#[tokio::test]
async fn invalid_runtime_directory_fails_startup() {
    let temp = tempdir().unwrap();
    let runtime = temp.path().join("not-a-directory");
    fs::write(&runtime, "keep me").unwrap();
    let error = match Application::start(&runtime) {
        Ok(_) => panic!("a regular file cannot be a runtime directory"),
        Err(error) => error,
    };
    assert!(error.to_string().contains("starting IPC server"));
    assert_eq!(fs::read_to_string(runtime).unwrap(), "keep me");
}
