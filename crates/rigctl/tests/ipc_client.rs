#[path = "support/peer.rs"]
mod peer;

use peer::{Peer, bounded};
use rigctl::{
    client::{IpcClient, IpcClientError},
    output::Output,
};
use rigctl_ipc::{Request, Response, RigCtlError, error_codes};
use serde_json::json;

#[tokio::test]
async fn request_round_trip_preserves_id_method_params_and_result() {
    let frames = [
        r#"{"version":1,"type":"response","id":18446744073709551615,"status":"ok","result":{"dpi":800}}"#,
    ];
    bounded("public client request round trip", async {
        let mut peer = Peer::connect().await;
        let request = Request::new(
            u64::MAX,
            "fixture.echo",
            json!({"dpi":800}).as_object().unwrap().clone(),
        );
        // A peer response may already be buffered when request() sends the request.
        peer.write_frames(&frames).await;
        let response = peer
            .client
            .request(&request)
            .await
            .expect("receive matching response");
        assert_eq!(
            peer.read_request().await,
            request,
            "public request changed on wire"
        );
        let Response::Success(response) = response else {
            panic!("expected success: {response:?}")
        };
        assert_eq!(response.id, u64::MAX);
        assert_eq!(response.result, *json!({"dpi":800}).as_object().unwrap());
    })
    .await;
}

#[tokio::test]
async fn out_of_order_success_and_error_responses_keep_their_ids_and_events() {
    let frames = [
        r#"{"version":1,"type":"event","event":"fixture.changed","data":{"sequence":1}}"#,
        concat!(
            r#"{"version":1,"type":"response","id":18446744073709551615,"status":"error","error":{"code":"verification_failed","#,
            r#""message":"Read-back failed","details":{"applied":true}}}"#,
        ),
        r#"{"version":1,"type":"response","id":42,"status":"ok","result":{"answer":42}}"#,
        r#"{"version":1,"type":"event","event":"fixture.changed","data":{"sequence":2}}"#,
        r#"{"version":1,"type":"response","id":0,"status":"ok","result":{"answer":0}}"#,
    ];
    bounded("response correlation and event FIFO", async {
        let mut peer = Peer::connect().await;
        for id in [0, 42, u64::MAX] {
            let request = Request::new(id, "fixture.echo", Default::default());
            peer.client
                .send_request(&request)
                .await
                .expect("send pipelined request");
            assert_eq!(peer.read_request().await, request);
        }
        peer.write_frames(&frames).await;
        peer.close().await; // Buffered replies must remain available after EOF.
        for id in [0, 42] {
            let response = peer
                .client
                .receive_response(id)
                .await
                .expect("receive correlated success");
            let Response::Success(response) = response else {
                panic!("ID {id} received {response:?}")
            };
            assert_eq!(response.id, id);
            assert_eq!(response.result["answer"], json!(id));
        }
        let response = peer
            .client
            .receive_response(u64::MAX)
            .await
            .expect("receive buffered error");
        let Response::Error(response) = response else {
            panic!("expected correlated failure: {response:?}")
        };
        assert_eq!(response.id, u64::MAX);
        let expected_error = RigCtlError::with_details(
            error_codes::VERIFICATION_FAILED,
            "Read-back failed",
            json!({"applied":true}).as_object().unwrap().clone(),
        );
        assert_eq!(response.error, expected_error);
        for sequence in [1, 2] {
            let event = peer.client.pop_event().expect("interleaved event lost");
            assert_eq!(event.event, "fixture.changed");
            assert_eq!(event.data["sequence"], sequence);
        }
        assert!(peer.client.pop_event().is_none(), "event delivered twice");
        assert!(
            matches!(
                peer.client.receive_response(42).await,
                Err(IpcClientError::UnexpectedEof)
            ),
            "a consumed response must not be returned twice"
        );
    })
    .await;
}

#[tokio::test]
async fn missing_and_refused_sockets_render_unavailable_without_source_paths() {
    bounded("unavailable socket to CLI output", async {
        let directory = tempfile::tempdir().unwrap();
        let socket = directory.path().join("absent.sock");
        for refused in [false, true] {
            if refused {
                // Closing a listener leaves an owned stale pathname: deterministic ECONNREFUSED.
                drop(tokio::net::UnixListener::bind(&socket).unwrap());
            }
            let error = match IpcClient::connect(&socket).await {
                Ok(_) => panic!("connected to unavailable endpoint (refused={refused})"),
                Err(error) => error,
            };
            assert!(
                matches!(error, IpcClientError::DaemonUnavailable(_)),
                "{error:?}"
            );
            let public = RigCtlError::from(&error);
            assert_eq!(public.code, error_codes::DAEMON_UNAVAILABLE);
            for json_output in [false, true] {
                let (mut stdout, mut stderr) = (Vec::new(), Vec::new());
                assert_eq!(
                    Output::new(&mut stdout, &mut stderr, json_output)
                        .finish(Err(public.clone().into()), "unused")
                        .unwrap(),
                    3
                );
                assert!(stdout.is_empty());
                if json_output {
                    assert_eq!(
                        serde_json::from_slice::<serde_json::Value>(&stderr).unwrap(),
                        json!({"error":public})
                    );
                } else {
                    assert_eq!(stderr, b"Error: RigCtl daemon is unavailable\n");
                }
            }
        }
    })
    .await;
}

#[tokio::test]
async fn malformed_and_incomplete_peer_frames_return_typed_failures() {
    bounded("malformed peer frames", async {
        for (wire, expected) in [
            ("{broken}\n", "json"),
            (concat!(r#"{"type":"request"}"#, "\n"), "type"),
            ("{}\n", "type"),
            (
                concat!(
                    r#"{"version":1,"type":"response","id":7,"status":"unknown","result":{}}"#,
                    "\n"
                ),
                "json",
            ),
            ("partial", "eof"),
            ("", "eof"),
        ] {
            let mut peer = Peer::connect().await;
            peer.write(wire.as_bytes()).await;
            peer.close().await;
            let error = peer
                .client
                .receive_response(7)
                .await
                .expect_err("invalid frame accepted");
            let matches_expected = match expected {
                "json" => matches!(error, IpcClientError::Json(_)),
                "type" => matches!(error, IpcClientError::UnexpectedMessageType(_)),
                "eof" => matches!(error, IpcClientError::UnexpectedEof),
                _ => unreachable!("unknown fixture classification"),
            };
            assert!(
                matches_expected,
                "wire={wire:?}, expected={expected}, actual={error:?}"
            );
        }
    })
    .await;
}

#[tokio::test]
async fn oversized_request_writes_nothing_and_connection_remains_usable() {
    bounded("oversized send leaves stream intact", async {
        let mut peer = Peer::connect().await;
        let oversized = Request::new(
            1,
            "fixture.echo",
            json!({"payload":"x".repeat(1024 * 1024)})
                .as_object()
                .unwrap()
                .clone(),
        );
        assert!(matches!(
            peer.client.send_request(&oversized).await,
            Err(IpcClientError::MessageTooLarge)
        ));
        let valid = Request::new(2, "fixture.echo", Default::default());
        peer.client
            .send_request(&valid)
            .await
            .expect("send after rejected frame");
        assert_eq!(
            peer.read_request().await,
            valid,
            "oversized send leaked bytes into the stream"
        );
    })
    .await;
}
