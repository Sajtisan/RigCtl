#[path = "support/async_wait.rs"]
mod async_wait;
use async_wait::bounded;

use std::os::unix::fs::PermissionsExt;

use rigctl_ipc::{Response, SuccessResponse};
use rigctld::ipc::IpcServer;
use tempfile::tempdir;
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    net::UnixStream,
};

#[tokio::test]
async fn binds_socket_with_expected_permissions() {
    bounded("binds_socket_with_expected_permissions", async {
        let temp = tempdir().expect("failed to create temporary directory");

        let runtime_dir = temp.path().join("rigctl");

        let server = IpcServer::bind(&runtime_dir).expect("failed to bind IPC server");

        let directory_metadata =
            std::fs::metadata(&runtime_dir).expect("runtime directory missing");

        let directory_mode = directory_metadata.permissions().mode() & 0o777;

        assert_eq!(directory_mode, 0o700);

        let socket_metadata = std::fs::metadata(server.socket_path()).expect("socket missing");

        let socket_mode = socket_metadata.permissions().mode() & 0o777;

        assert_eq!(socket_mode, 0o600);
    })
    .await;
}

#[tokio::test]
async fn accepts_unix_socket_connection() {
    bounded("accepts_unix_socket_connection", async {
        let temp = tempdir().expect("failed to create temporary directory");

        let runtime_dir = temp.path().join("rigctl");

        let server = IpcServer::bind(&runtime_dir).expect("failed to bind IPC server");

        let socket_path = server.socket_path().to_path_buf();

        let client = UnixStream::connect(&socket_path)
            .await
            .expect("client failed to connect");

        let server_connection = server
            .accept()
            .await
            .expect("server failed to accept connection");

        drop(client);
        drop(server_connection);
    })
    .await;
}

#[tokio::test]
async fn receives_request_over_unix_socket() {
    bounded("receives_request_over_unix_socket", async {
        let temp = tempdir().expect("failed to create temporary directory");

        let runtime_dir = temp.path().join("rigctl");

        let server = IpcServer::bind(&runtime_dir).expect("failed to bind IPC server");

        let socket_path = server.socket_path().to_path_buf();

        let mut client = UnixStream::connect(&socket_path)
            .await
            .expect("client failed to connect");

        let wire = concat!(
            r#"{"version":1,"type":"request","id":42,"method":"mouse.dpi.get","params":{}}"#,
            "\n"
        );
        client
            .write_all(wire.as_bytes())
            .await
            .expect("client failed to send request");

        let mut connection = server
            .accept()
            .await
            .expect("server failed to accept connection");

        let request = connection
            .read_request()
            .await
            .expect("server failed to read request")
            .expect("client disconnected before sending request");

        assert_eq!(request.version, 1);
        assert_eq!(request.id, 42);
        assert_eq!(request.method, "mouse.dpi.get");
        assert!(request.params.is_empty());
    })
    .await;
}

#[tokio::test]
async fn persistent_connection_receives_multiple_requests() {
    let wire = concat!(
        r#"{"version":1,"type":"request","id":1,"method":"mouse.dpi.get","params":{}}"#,
        "\n",
        r#"{"version":1,"type":"request","id":2,"method":"mouse.polling_rate.get","params":{}}"#,
        "\n",
    );
    bounded("persistent_connection_receives_multiple_requests", async {
        let temp = tempdir().expect("failed to create temporary directory");

        let runtime_dir = temp.path().join("rigctl");

        let server = IpcServer::bind(&runtime_dir).expect("failed to bind IPC server");

        let socket_path = server.socket_path().to_path_buf();

        let mut client = UnixStream::connect(&socket_path)
            .await
            .expect("client failed to connect");

        client
            .write_all(wire.as_bytes())
            .await
            .expect("client failed to send requests");

        let mut connection = server
            .accept()
            .await
            .expect("server failed to accept connection");

        let first = connection
            .read_request()
            .await
            .expect("failed to read first request")
            .expect("expected first request");

        let second = connection
            .read_request()
            .await
            .expect("failed to read second request")
            .expect("expected second request");

        assert_eq!(first.id, 1);
        assert_eq!(first.method, "mouse.dpi.get");

        assert_eq!(second.id, 2);
        assert_eq!(second.method, "mouse.polling_rate.get");
    })
    .await;
}

#[tokio::test]
async fn sends_response_over_unix_socket() {
    bounded("sends_response_over_unix_socket", async {
        let temp = tempdir().expect("failed to create temporary directory");

        let runtime_dir = temp.path().join("rigctl");

        let server = IpcServer::bind(&runtime_dir).expect("failed to bind IPC server");

        let socket_path = server.socket_path().to_path_buf();

        let server_task = async move {
            let mut connection = server.accept().await.expect("failed to accept connection");

            let request = connection
                .read_request()
                .await
                .expect("failed to read request")
                .expect("expected request");

            let response =
                Response::Success(SuccessResponse::new(request.id, serde_json::Map::new()));

            connection
                .send_response(&response)
                .await
                .expect("failed to send response");
        };

        let mut client = UnixStream::connect(&socket_path)
            .await
            .expect("failed to connect");

        let wire = concat!(
            r#"{"version":1,"type":"request","id":42,"method":"system.status","params":{}}"#,
            "\n"
        );
        client
            .write_all(wire.as_bytes())
            .await
            .expect("failed to send request");

        let read_response = async {
            let mut reader = BufReader::new(client);

            let mut line = String::new();

            reader
                .read_line(&mut line)
                .await
                .expect("failed to read response");

            let response: Response =
                serde_json::from_str(line.trim_end()).expect("invalid response");

            match response {
                Response::Success(response) => {
                    assert_eq!(response.id, 42);
                }
                Response::Error(_) => {
                    panic!("expected successful response");
                }
            }
        };
        tokio::join!(server_task, read_response);
    })
    .await;
}

#[tokio::test]
async fn malformed_client_does_not_break_listener() {
    bounded("malformed_client_does_not_break_listener", async {
        let temp = tempdir().expect("failed to create temporary directory");

        let runtime_dir = temp.path().join("rigctl");

        let server = IpcServer::bind(&runtime_dir).expect("failed to bind IPC server");

        let socket_path = server.socket_path().to_path_buf();

        let server_task = async move {
            let mut bad_connection = server.accept().await.expect("failed to accept bad client");

            assert!(bad_connection.read_request().await.is_err());

            drop(bad_connection);

            let mut good_connection = server.accept().await.expect("failed to accept good client");

            good_connection
                .read_request()
                .await
                .expect("valid request failed")
                .expect("expected valid request")
        };

        let mut bad_client = UnixStream::connect(&socket_path)
            .await
            .expect("bad client failed to connect");

        bad_client
            .write_all(b"{not valid json}\n")
            .await
            .expect("failed to send malformed request");

        drop(bad_client);

        let mut good_client = UnixStream::connect(&socket_path)
            .await
            .expect("good client failed to connect");

        let wire = concat!(
            r#"{"version":1,"type":"request","id":99,"method":"system.status","params":{}}"#,
            "\n"
        );
        good_client
            .write_all(wire.as_bytes())
            .await
            .expect("failed to send valid request");

        let request = server_task.await;

        assert_eq!(request.id, 99);
    })
    .await;
}

#[tokio::test]
async fn public_client_and_server_transport_preserve_requests_and_both_response_statuses() {
    bounded("public client/server transport contract", async {
        let temp = tempdir().expect("create transport directory");
        let server = IpcServer::bind(temp.path()).expect("bind public server");
        let request = rigctl_ipc::Request::new(
            73,
            "fixture.echo",
            serde_json::json!({"value":800})
                .as_object()
                .unwrap()
                .clone(),
        );
        let mut client = rigctl::client::IpcClient::connect(server.socket_path())
            .await
            .expect("connect public client");
        let mut connection = server.accept().await.expect("accept public client");
        for response in [
            Response::Success(SuccessResponse::new(
                request.id,
                serde_json::json!({"value":800})
                    .as_object()
                    .unwrap()
                    .clone(),
            )),
            Response::Error(rigctl_ipc::ErrorResponse::new(
                request.id,
                rigctl_ipc::RigCtlError::new(
                    rigctl_ipc::error_codes::UNSUPPORTED_OPERATION,
                    "Fixture operation unavailable",
                ),
            )),
        ] {
            let serve = async {
                assert_eq!(
                    connection
                        .read_request()
                        .await
                        .expect("decode public request"),
                    Some(request.clone())
                );
                connection
                    .send_response(&response)
                    .await
                    .expect("encode public response");
            };
            let call = async {
                assert_eq!(
                    client
                        .request(&request)
                        .await
                        .expect("decode public response"),
                    response
                );
            };
            tokio::join!(serve, call);
        }
        drop(connection);
        drop(client);
        server.shutdown().expect("clean up test-owned endpoint");
        assert!(!temp.path().join("rigctld.sock").exists());
    })
    .await;
}

#[tokio::test]
async fn validated_request_errors_preserve_stream_and_next_request() {
    use rigctld::ipc::RequestValidation;
    bounded("recoverable validation on persistent transport", async {
        let directory = tempdir().unwrap();
        let server = IpcServer::bind(directory.path().join("rigctl")).unwrap();
        let mut peer = UnixStream::connect(server.socket_path()).await.unwrap();
        let mut connection = server.accept().await.unwrap();
        peer.write_all(concat!(
            "{\"version\":2,\"type\":\"request\",\"id\":0,\"method\":\"system.status\",\"params\":{}}\n",
            "{\"version\":1,\"type\":\"request\",\"id\":1,\"method\":\"system.status\",\"params\":{}}\n"
        ).as_bytes()).await.unwrap();
        let Some(RequestValidation::Reply(reply)) = connection.read_validated_request().await.unwrap() else { panic!("expected version rejection") };
        connection.send_response(&reply).await.unwrap();
        let mut peer = BufReader::new(peer);
        let mut line = String::new();
        peer.read_line(&mut line).await.unwrap();
        assert_eq!(serde_json::from_str::<serde_json::Value>(&line).unwrap(), serde_json::json!({
            "version":1,"type":"response","id":0,"status":"error",
            "error":{"code":"protocol_mismatch","message":"Unsupported IPC protocol version","details":{"supported_versions":[1]}}
        }));
        let Some(RequestValidation::Request(request)) = connection.read_validated_request().await.unwrap() else { panic!("subsequent request rejected") };
        assert_eq!(request.id, 1);
        peer.get_mut().write_all(b"{\"type\":\"request\",\"id\":1,\"id\":1}\n").await.unwrap();
        assert!(matches!(connection.read_validated_request().await.unwrap(), Some(RequestValidation::Close)));
        drop(connection); // The future production owner must enforce Close.
    }).await;
}
