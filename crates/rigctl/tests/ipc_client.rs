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
                Err(IpcClientError::Conflict)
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
            peer.register_request(7, "fixture.echo").await;
            peer.write(wire.as_bytes()).await;
            peer.close().await;
            let error = peer
                .client
                .receive_response(7)
                .await
                .expect_err("invalid frame accepted");
            let matches_expected = match expected {
                "json" => matches!(
                    error,
                    IpcClientError::Json(_) | IpcClientError::InvalidMessage
                ),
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

#[tokio::test]
async fn admission_is_bounded_before_write_and_ids_can_be_reused() {
    bounded("admission and reuse", async {
        let mut peer = Peer::connect().await;
        for id in 0..4 {
            let request = Request::new(id, "fixture.echo", Default::default());
            peer.client.send_request(&request).await.unwrap();
            assert_eq!(peer.read_request().await, request);
            if id == 0 {
                assert!(matches!(
                    peer.client.send_request(&request).await,
                    Err(IpcClientError::Conflict)
                ));
            }
        }
        for id in [3, 4] {
            let error = peer
                .client
                .send_request(&Request::new(id, "fixture.echo", Default::default()))
                .await
                .unwrap_err();
            assert!(matches!(error, IpcClientError::Conflict));
            assert_eq!(RigCtlError::from(&error).code, error_codes::CONFLICT);
        }
        peer.write_frames(&[r#"{"version":1,"type":"response","id":0,"status":"ok","result":{}}"#])
            .await;
        peer.client.receive_response(0).await.unwrap();
        let request = Request::new(0, "fixture.echo", Default::default());
        peer.client.send_request(&request).await.unwrap();
        assert_eq!(
            peer.read_request().await,
            request,
            "rejected sends wrote bytes"
        );
    })
    .await;
}

#[tokio::test]
async fn invalid_peer_envelopes_invalidate_and_close_connection() {
    bounded("strict reply validation", async {
        for (wire, code) in [
            (r#"{"version":2,"type":"response","id":1,"status":"ok","result":{}}"#, error_codes::PROTOCOL_MISMATCH),
            (r#"{"version":4294967295,"type":"event","event":"a.b","data":{}}"#, error_codes::PROTOCOL_MISMATCH),
            (r#"{"version":4294967296,"type":"response","id":1,"status":"ok","result":{}}"#, error_codes::INVALID_REQUEST),
            (r#"{"version":1.0,"type":"response","id":1,"status":"ok","result":{}}"#, error_codes::INVALID_REQUEST),
            (r#"{"version":1,"type":"response","id":2,"status":"ok","result":{}}"#, error_codes::INVALID_REQUEST),
            (r#"{"version":1,"type":"response","id":1,"id":1,"status":"ok","result":{}}"#, error_codes::INVALID_REQUEST),
            (r#"{"version":1,"version":1,"type":"response","id":1,"status":"ok","result":{}}"#, error_codes::INVALID_REQUEST),
            (r#"{"version":1,"type":"response","type":"response","id":1,"status":"ok","result":{}}"#, error_codes::INVALID_REQUEST),
            (r#"{"version":1,"type":"response","id":-1,"status":"ok","result":{}}"#, error_codes::INVALID_REQUEST),
            (r#"{"version":1,"type":"response","id":18446744073709551616,"status":"ok","result":{}}"#, error_codes::INVALID_REQUEST),
            (r#"{"version":1,"type":"response","id":1.0,"status":"ok","result":{}}"#, error_codes::INVALID_REQUEST),
            (r#"{"version":1,"type":"response","id":"1","status":"ok","result":{}}"#, error_codes::INVALID_REQUEST),
            (r#"{"version":1,"type":"response","id":1,"status":"ok","status":"error","result":{}}"#, error_codes::INVALID_REQUEST),
            (r#"{"version":1,"type":"response","id":1,"status":"ok","result":null}"#, error_codes::INVALID_REQUEST),
            (r#"{"version":1,"type":"response","id":1,"status":"ok","result":{},"error":{"code":"x","message":"x"}}"#, error_codes::INVALID_REQUEST),
            (r#"{"version":1,"type":"response","id":1,"status":"error","error":{"code":"x","code":"y","message":"x"}}"#, error_codes::INVALID_REQUEST),
            (r#"{"version":1,"type":"response","id":1,"status":"error","error":{"code":"x","message":"x","details":[]}}"#, error_codes::INVALID_REQUEST),
            (r#"{"version":1,"type":"response","id":1,"status":"ok","result":{},"SECRET":"/private"}"#, error_codes::INVALID_REQUEST),
            (r#"{"version":1,"type":"event","event":"a.b","event":"c.d","data":{}}"#, error_codes::INVALID_REQUEST),
            (r#"{"version":1,"type":"event","event":"a.b","data":{},"id":1}"#, error_codes::INVALID_REQUEST),
            (r#"{"version":1,"type":"event","event":"","data":{}}"#, error_codes::INVALID_REQUEST),
            (r#"{"version":1,"type":"event","event":"a.b","data":[]}"#, error_codes::INVALID_REQUEST),
            (r#"{"type":"event","event":"a.b","data":{}}"#, error_codes::INVALID_REQUEST),
            ("null", error_codes::INVALID_REQUEST),
            ("[]", error_codes::INVALID_REQUEST),
        ] {
            let mut peer = Peer::connect().await;
            peer.register_request(1, "fixture.echo").await;
            peer.write_frames(&[wire]).await;
            let error = peer.client.receive_response(1).await.unwrap_err();
            let public = RigCtlError::from(&error);
            assert_eq!(public.code, code, "wire={wire}");
            let diagnostic = serde_json::to_string(&public).unwrap();
            assert!(!diagnostic.contains("SECRET") && !diagnostic.contains("/private"));
            assert!(matches!(peer.client.send_request(&Request::new(2, "fixture.echo", Default::default())).await, Err(IpcClientError::Unusable)));
            assert!(peer.client.pop_event().is_none());
            peer.expect_disconnect().await;
        }
    }).await;
}

#[tokio::test]
async fn duplicate_buffered_and_consumed_replies_are_rejected() {
    bounded("duplicate reply rejection", async {
        for consume_first in [false, true] {
            let mut peer = Peer::connect().await;
            for id in [1, 2] {
                peer.register_request(id, "fixture.echo").await;
            }
            let wire = r#"{"version":1,"type":"response","id":2,"status":"ok","result":{}}"#;
            peer.write_frames(&[wire, wire]).await;
            if consume_first {
                peer.client.receive_response(2).await.unwrap();
            }
            let error = peer.client.receive_response(1).await.unwrap_err();
            assert_eq!(RigCtlError::from(&error).code, error_codes::INVALID_REQUEST);
            peer.expect_disconnect().await;
        }
    })
    .await;
}

#[tokio::test]
async fn future_error_codes_and_optional_details_survive_validation() {
    bounded("future error codes", async {
        for details in ["", ",\"details\":null", ",\"details\":{\"future_key\":true}", ",\"future_metadata\":{\"ignored\":true}"] {
            let mut peer = Peer::connect().await;
            peer.register_request(0, "fixture.echo").await;
            let wire = format!(r#"{{"version":1,"type":"response","id":0,"status":"error","error":{{"code":"future_code","message":"Failed"{details}}}}}"#);
            peer.write_frames(&[&wire]).await;
            let Response::Error(reply) = peer.client.receive_response(0).await.unwrap() else { panic!("not error") };
            assert_eq!(reply.error.code, "future_code");
            assert_eq!(reply.error.details.is_some(), details.contains("future_key"));
        }
    }).await;
}

#[tokio::test]
async fn event_count_and_byte_caps_have_exact_boundaries_without_eviction() {
    bounded("event queue boundaries", async {
        for (count, total_bytes, overflow) in [(16, 4096, false), (17, 4096, true), (2, 1024*1024, false), (2, 1024*1024+1, true)] {
            let mut peer = Peer::connect().await;
            peer.register_request(1, "fixture.echo").await;
            let mut wire = Vec::new();
            for index in 0..count {
                let size = total_bytes / count + usize::from(index < total_bytes % count);
                let base = format!(r#"{{"version":1,"type":"event","event":"a.b","data":{{"index":{index},"text":""}}}}"#);
                // Wire whitespace counts even though parsing discards it.
                let frame = " ".repeat(size-base.len()) + &base;
                assert_eq!(frame.len(), size);
                wire.extend_from_slice(frame.as_bytes()); wire.push(b'\n');
            }
            wire.extend_from_slice(b"{\"version\":1,\"type\":\"response\",\"id\":1,\"status\":\"ok\",\"result\":{}}\n");
            // Write concurrently: the byte-boundary fixture exceeds socket capacity.
            let (result, ()) = peer.exchange(&wire, 1).await;
            if overflow {
                let error = result.unwrap_err();
                assert!(matches!(error, IpcClientError::EventOverflow));
                assert_eq!(RigCtlError::from(&error).code, error_codes::TRANSPORT_ERROR);
                assert!(peer.client.pop_event().is_none());
            } else {
                result.unwrap();
                for index in 0..count { assert_eq!(peer.client.pop_event().unwrap().data["index"], index); }
                assert!(peer.client.pop_event().is_none());
                // Draining releases the byte budget for a subsequent transaction.
                peer.register_request(2, "fixture.echo").await;
                peer.write_frames(&[r#"{"version":1,"type":"event","event":"a.b","data":{}}"#, r#"{"version":1,"type":"response","id":2,"status":"ok","result":{}}"#]).await;
                peer.client.receive_response(2).await.unwrap();
                assert!(peer.client.pop_event().is_some());
            }
        }
    }).await;
}

#[tokio::test]
async fn pending_replies_keep_admission_slots_until_consumed() {
    bounded("pending response capacity", async {
        let mut peer = Peer::connect().await;
        for id in 0..4 {
            peer.register_request(id, "fixture.echo").await;
        }
        peer.write_frames(&[
            r#"{"version":1,"type":"response","id":3,"status":"ok","result":{}}"#,
            r#"{"version":1,"type":"response","id":2,"status":"ok","result":{}}"#,
            r#"{"version":1,"type":"response","id":1,"status":"ok","result":{}}"#,
            r#"{"version":1,"type":"response","id":0,"status":"ok","result":{}}"#,
        ])
        .await;
        peer.client.receive_response(0).await.unwrap();
        peer.client
            .send_request(&Request::new(4, "fixture.echo", Default::default()))
            .await
            .unwrap();
        assert_eq!(peer.read_request().await.id, 4);
        assert!(matches!(
            peer.client
                .send_request(&Request::new(5, "fixture.echo", Default::default()))
                .await,
            Err(IpcClientError::Conflict)
        ));
        for id in 1..4 {
            let Response::Success(reply) = peer.client.receive_response(id).await.unwrap() else {
                panic!("wrong status")
            };
            assert_eq!(reply.id, id);
        }
        peer.client
            .send_request(&Request::new(5, "fixture.echo", Default::default()))
            .await
            .unwrap();
        assert_eq!(peer.read_request().await.id, 5);
    })
    .await;
}

#[tokio::test]
async fn status_results_are_validated_and_original_additive_data_is_preserved() {
    bounded("typed status receive boundary", async {
        let mut peer = Peer::connect().await;
        peer.register_request(1, "fixture.echo").await;
        peer.register_request(2, "system.status").await;
        peer.write_frames(&[r#"{"version":1,"type":"response","id":2,"status":"ok","result":{}}"#]).await;
        let error = peer.client.receive_response(1).await.unwrap_err();
        assert_eq!(RigCtlError::from(&error).code, error_codes::INVALID_REQUEST);
        peer.expect_disconnect().await;
        let valid = r#"{"daemon":{"version":"0.1.0","protocol_version":1,"uptime_ms":0,"future":true},"configuration":{"state":"future_state","error":null,"profile_references":null},"subsystems":{"mouse":{"state":"not_implemented"},"keyboard":{"state":"disabled_pending_research"},"audio_eq":{"state":"not_implemented"},"crusher_anc2":{"state":"disabled_pending_research"}},"future":42}"#;
        for (result, expected_code) in [(valid.to_string(), None), (valid.replace("\"uptime_ms\":0", "\"uptime_ms\":-1"), Some(error_codes::INVALID_REQUEST)), (valid.replace("\"protocol_version\":1", "\"protocol_version\":2"), Some(error_codes::PROTOCOL_MISMATCH)), ("{}".into(), Some(error_codes::INVALID_REQUEST))] {
            let mut peer = Peer::connect().await;
            peer.register_request(1, "system.status").await;
            let wire = format!(r#"{{"version":1,"type":"response","id":1,"status":"ok","result":{result}}}"#);
            peer.write_frames(&[&wire]).await;
            let response = peer.client.receive_response(1).await;
            if let Some(code) = expected_code {
                assert_eq!(RigCtlError::from(&response.unwrap_err()).code, code);
                peer.expect_disconnect().await;
            } else {
                let Response::Success(response) = response.unwrap() else { panic!("wrong status") };
                assert_eq!(serde_json::Value::Object(response.result), serde_json::from_str::<serde_json::Value>(&result).unwrap());
            }
        }
    }).await;
}

#[tokio::test]
async fn oversized_incoming_frame_invalidates_connection() {
    bounded("oversized peer payload", async {
        let mut peer = Peer::connect().await;
        peer.register_request(1, "fixture.echo").await;
        let wire = vec![b' '; 1024 * 1024 + 1];
        let (result, ()) = peer.exchange(&wire, 1).await;
        assert!(matches!(result, Err(IpcClientError::MessageTooLarge)));
        assert!(matches!(
            peer.client.receive_response(1).await,
            Err(IpcClientError::Unusable)
        ));
    })
    .await;
}
