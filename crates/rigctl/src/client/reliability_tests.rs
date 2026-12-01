use super::*;
use tokio::io::{AsyncBufReadExt, AsyncReadExt};

fn request(id: u64) -> Request {
    Request::new(id, "fixture.echo", Default::default())
}

async fn assert_unusable_and_closed(client: &mut IpcClient, peer: &mut UnixStream) {
    assert!(matches!(
        client.send_request(&request(9)).await,
        Err(IpcClientError::Unusable)
    ));
    assert!(matches!(
        client.receive_response(1).await,
        Err(IpcClientError::Unusable)
    ));
    assert!(client.pop_event().is_none());
    let mut remaining = Vec::new();
    let result = tokio::time::timeout(Duration::from_secs(1), peer.read_to_end(&mut remaining))
        .await
        .unwrap();
    if let Err(error) = result {
        assert_eq!(error.kind(), io::ErrorKind::ConnectionReset);
    }
}

#[tokio::test(start_paused = true)]
async fn connect_and_total_deadlines_include_connection_without_retry() {
    let (stream, mut peer) = UnixStream::pair().unwrap();
    let mut attempts = 0;
    let result = bounded_connect(
        async {
            attempts += 1;
            std::future::pending::<()>().await;
            Ok(stream)
        },
        Duration::from_millis(10),
    )
    .await;
    assert!(matches!(result, Err(IpcClientError::Timeout)));
    assert_eq!(attempts, 1);
    let mut byte = [0];
    assert_eq!(
        peer.read(&mut byte).await.unwrap(),
        0,
        "cancelled connect kept stream alive"
    );
    let (stream, mut peer) = UnixStream::pair().unwrap();
    let result = IpcClient::transact_with_connection(
        async {
            let client = IpcClient::from_stream(stream);
            std::future::pending::<()>().await;
            Ok(client)
        },
        &request(1),
        Duration::from_millis(10),
    )
    .await;
    assert!(matches!(result, Err(IpcClientError::Timeout)));
    assert_eq!(peer.read(&mut byte).await.unwrap(), 0);
}

#[tokio::test]
async fn transaction_deadline_is_total_even_with_peer_progress() {
    let (stream, peer) = UnixStream::pair().unwrap();
    let mut client = IpcClient::from_stream(stream);
    let mut peer = BufReader::new(peer);
    let transaction_request = request(1);
    let (result, ()) = tokio::join!(
        client.request_with_deadline(&transaction_request, Duration::from_millis(50)),
        async {
            let mut line = String::new();
            peer.read_line(&mut line).await.unwrap();
            assert_eq!(serde_json::from_str::<Request>(&line).unwrap().id, 1);
            for _ in 0..2 {
                tokio::time::sleep(Duration::from_millis(4)).await;
                peer.get_mut()
                    .write_all(
                        b"{\"version\":1,\"type\":\"event\",\"event\":\"a.b\",\"data\":{}}\n",
                    )
                    .await
                    .unwrap();
            }
            // Leave a partial reply; progress does not reset the total deadline.
            peer.get_mut().write_all(b"{\"version\":1").await.unwrap();
            let mut remaining = String::new();
            peer.read_to_string(&mut remaining).await.unwrap();
            assert!(remaining.is_empty(), "transaction retried");
        }
    );
    let error = result.unwrap_err();
    assert!(matches!(error, IpcClientError::Timeout));
    assert_eq!(RigCtlError::from(&error).code, error_codes::TIMEOUT);
    assert_eq!(
        crate::output::CliError::from(RigCtlError::from(&error)).exit_code(),
        1
    );
    assert!(matches!(
        client.send_request(&request(2)).await,
        Err(IpcClientError::Unusable)
    ));
    assert!(client.pop_event().is_none());
}

#[tokio::test]
async fn cancelled_receive_closes_idle_and_partially_consumed_streams() {
    for partial in [false, true] {
        let (stream, mut peer) = UnixStream::pair().unwrap();
        let mut client = IpcClient::from_stream(stream);
        client.send_request(&request(1)).await.unwrap();
        if partial {
            peer.write_all(b"{\"version\":1").await.unwrap();
            client
                .transport
                .as_ref()
                .unwrap()
                .reader
                .get_ref()
                .readable()
                .await
                .unwrap();
        }
        // Poll once to Pending, then drop the in-flight I/O future.
        let mut receive = Box::pin(client.receive_response(1));
        assert!(matches!(
            std::future::poll_fn(|cx| std::task::Poll::Ready(receive.as_mut().poll(cx))).await,
            std::task::Poll::Pending
        ));
        drop(receive);
        assert_unusable_and_closed(&mut client, &mut peer).await;
    }
}

#[tokio::test]
async fn cancelled_partial_write_closes_stream_and_never_registers_id() {
    let (stream, mut peer) = UnixStream::pair().unwrap();
    let mut client = IpcClient::from_stream(stream);
    let large = Request::new(
        1,
        "fixture.echo",
        serde_json::json!({"text":"x".repeat(MAX_MESSAGE_SIZE-128)})
            .as_object()
            .unwrap()
            .clone(),
    );
    let mut send = Box::pin(client.send_request(&large));
    let mut prefix = [0; 16];
    tokio::time::timeout(Duration::from_secs(1), async {
        tokio::select! {
            result = &mut send => panic!("large send completed before peer drained: {result:?}"),
            result = peer.read_exact(&mut prefix) => { result.unwrap(); }
        }
    })
    .await
    .unwrap();
    assert_eq!(&prefix[..1], b"{");
    drop(send);
    assert!(!client.outstanding.contains_key(&1));
    assert_unusable_and_closed(&mut client, &mut peer).await;
}

#[tokio::test]
async fn partial_frame_eof_and_write_failure_leave_no_reusable_transport() {
    let (stream, mut peer) = UnixStream::pair().unwrap();
    let mut client = IpcClient::from_stream(stream);
    client.send_request(&request(1)).await.unwrap();
    peer.write_all(b"{\"version\":1").await.unwrap();
    peer.shutdown().await.unwrap();
    assert!(matches!(
        client.receive_response(1).await,
        Err(IpcClientError::UnexpectedEof)
    ));
    assert_unusable_and_closed(&mut client, &mut peer).await;
    let (stream, peer) = UnixStream::pair().unwrap();
    let mut client = IpcClient::from_stream(stream);
    drop(peer);
    assert!(matches!(
        client.send_request(&request(1)).await,
        Err(IpcClientError::Io(_))
    ));
    assert!(matches!(
        client.send_request(&request(2)).await,
        Err(IpcClientError::Unusable)
    ));
}

#[tokio::test]
async fn transaction_timeout_during_partial_write_invalidates_connection() {
    let (stream, mut peer) = UnixStream::pair().unwrap();
    let mut client = IpcClient::from_stream(stream);
    let request = Request::new(
        1,
        "fixture.echo",
        serde_json::json!({"text":"x".repeat(MAX_MESSAGE_SIZE-128)})
            .as_object()
            .unwrap()
            .clone(),
    );
    let full_size = serde_json::to_vec(&request).unwrap().len() + 1;
    let result = client
        .request_with_deadline(&request, Duration::from_millis(10))
        .await;
    assert!(matches!(result, Err(IpcClientError::Timeout)));
    assert!(matches!(
        client.send_request(&request).await,
        Err(IpcClientError::Unusable)
    ));
    let mut partial = Vec::new();
    tokio::time::timeout(Duration::from_secs(1), peer.read_to_end(&mut partial))
        .await
        .unwrap()
        .unwrap();
    assert!(!partial.is_empty() && partial.len() < full_size);
    assert!(
        !partial.contains(&b'\n'),
        "partial request retried or completed"
    );
    assert!(client.outstanding.is_empty());
}

#[tokio::test]
async fn injected_resource_limits_enforce_admission_and_event_caps() {
    let event = b"{\"version\":1,\"type\":\"event\",\"event\":\"a.b\",\"data\":{}}";
    for (event_count, event_bytes) in [(0, event.len()), (1, event.len() - 1)] {
        let (stream, mut peer) = UnixStream::pair().unwrap();
        let mut client = IpcClient::from_stream(stream);
        client.limits = ClientLimits {
            outstanding_requests: 1,
            event_count,
            event_bytes,
        };
        client.send_request(&request(1)).await.unwrap();
        assert!(matches!(
            client.send_request(&request(2)).await,
            Err(IpcClientError::Conflict)
        ));
        peer.write_all(event).await.unwrap();
        peer.write_all(b"\n").await.unwrap();
        assert!(matches!(
            client.receive_response(1).await,
            Err(IpcClientError::EventOverflow)
        ));
        assert_unusable_and_closed(&mut client, &mut peer).await;
    }
}
