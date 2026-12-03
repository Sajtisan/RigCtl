#[path = "support/async_wait.rs"]
mod async_wait;
use async_wait::bounded;

use std::{fs, future, io, os::unix::fs::symlink};

use rigctld::Application;
use tempfile::tempdir;
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    net::UnixStream,
    sync::oneshot,
};

#[tokio::test]
async fn directly_dropping_polled_run_until_keeps_socket_until_active_client_stops() {
    let temp = tempdir().unwrap();
    let app = Application::start(temp.path()).unwrap();
    let socket = app.socket_path().to_path_buf();
    let mut running = Box::pin(app.run_until(future::pending()));
    let client = async {
        let mut stream = BufReader::new(UnixStream::connect(&socket).await.unwrap());
        stream
            .get_mut()
            .write_all(b"{\"version\":1,\"type\":\"request\",\"id\":1,\"method\":\"system.status\",\"params\":{}}\n")
            .await
            .unwrap();
        let mut response = String::new();
        assert!(stream.read_line(&mut response).await.unwrap() > 0);
        assert!(matches!(
            serde_json::from_str::<rigctl_ipc::Response>(&response).unwrap(),
            rigctl_ipc::Response::Success(_)
        ));
        stream
    };
    let client = tokio::select! {
        result = &mut running => panic!("daemon stopped early: {result:?}"),
        client = bounded("active status exchange", client) => client,
    };
    drop(running);
    // No yield between cancellation and these observations: async teardown
    // cannot already have joined the accepted connection on this runtime.
    assert!(socket.exists(), "socket removed before client teardown");
    let mut byte = [0];
    assert_eq!(
        client.get_ref().try_read(&mut byte).unwrap_err().kind(),
        io::ErrorKind::WouldBlock
    );
    bounded("cancelled lifecycle cleanup", async {
        while socket.exists() {
            tokio::task::yield_now().await;
        }
    })
    .await;
    assert_eq!(client.get_ref().try_read(&mut byte).unwrap(), 0);
    Application::start(temp.path())
        .unwrap()
        .run_until(async { Ok(()) })
        .await
        .unwrap();
}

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
    bounded("cancelled lifecycle cleanup", async {
        while socket.exists() {
            tokio::task::yield_now().await;
        }
    })
    .await;
    assert!(!socket.exists());
}

#[tokio::test]
async fn shutdown_future_can_borrow_non_send_state() {
    let temp = tempdir().unwrap();
    let called = std::rc::Rc::new(std::cell::Cell::new(false));
    Application::start(temp.path())
        .unwrap()
        .run_until(async {
            called.set(true);
            Ok(())
        })
        .await
        .unwrap();
    assert!(called.get());
}

#[tokio::test]
async fn dropping_unpolled_run_until_cleans_up_synchronously() {
    let temp = tempdir().unwrap();
    let app = Application::start(temp.path()).unwrap();
    let socket = app.socket_path().to_path_buf();
    drop(app.run_until(future::pending()));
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
async fn shutdown_failure_takes_precedence_over_cleanup_failure() {
    let temp = tempdir().unwrap();
    let runtime = temp.path().join("rigctl");
    let app = Application::start(&runtime).unwrap();
    fs::rename(&runtime, temp.path().join("moved-runtime")).unwrap();
    fs::write(&runtime, "blocking file").unwrap();
    let error = app
        .run_until(async {
            Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "primary shutdown failure",
            ))
        })
        .await
        .unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::Interrupted);
    assert_eq!(error.to_string(), "primary shutdown failure");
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
