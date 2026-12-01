use rigctl_ipc::{Response, error_codes};
use rigctld::ipc::{RequestValidation, validate_request};

fn correlated(wire: &[u8], id: u64, code: &str) {
    let RequestValidation::Reply(Response::Error(reply)) = validate_request(wire) else {
        panic!("expected correlated rejection");
    };
    assert_eq!(reply.id, id);
    assert_eq!(reply.version, 1);
    assert_eq!(reply.error.code, code);
    let serialized = serde_json::to_string(&reply).unwrap();
    assert!(!serialized.contains("SECRET"));
    assert_eq!(
        serde_json::from_str::<Response>(&serialized).unwrap(),
        Response::Error(reply)
    );
}

#[test]
fn malformed_or_ambiguous_identity_closes_without_reply() {
    for wire in [
        "",
        "{",
        "null",
        "[]",
        "true",
        "42",
        "\"text\"",
        "{}",
        r#"{"type":"request","id":1} trailing"#,
        r#"{"type":"request","id":1,"id":1}"#,
        r#"{"type":"request","id":1,"i\u0064":1}"#,
        r#"{"type":"request","id":1,"id":null}"#,
        r#"{"type":"request","params":{"id":1}}"#,
        r#"{"type":"request","id":true}"#,
        r#"{"type":"request","id":{}}"#,
        r#"{"type":"request","type":"request","id":1}"#,
        r#"{"type":"event","id":1}"#,
        r#"{"id":1}"#,
        r#"{"type":null,"id":1}"#,
        r#"{"type":"request"}"#,
        r#"{"type":"request","id":null}"#,
        r#"{"type":"request","id":"1"}"#,
        r#"{"type":"request","id":1.0}"#,
        r#"{"type":"request","id":-1}"#,
        r#"{"type":"request","id":18446744073709551616}"#,
    ] {
        assert!(
            matches!(validate_request(wire.as_bytes()), RequestValidation::Close),
            "{wire}"
        );
    }
    assert!(matches!(
        validate_request(b"\xff"),
        RequestValidation::Close
    ));
    assert!(matches!(
        validate_request(&vec![b' '; 1024 * 1024 + 1]),
        RequestValidation::Close
    ));
}

#[test]
fn recoverable_envelope_defects_keep_identity_and_safe_v1_error() {
    for wire in [
        r#"{"type":"request","id":7}"#,
        r#"{"version":null,"type":"request","id":7,"method":"system.status","params":{}}"#,
        r#"{"version":"1","type":"request","id":7,"method":"system.status","params":{}}"#,
        r#"{"version":1.0,"type":"request","id":7,"method":"system.status","params":{}}"#,
        r#"{"version":-1,"type":"request","id":7,"method":"system.status","params":{}}"#,
        r#"{"version":4294967296,"type":"request","id":7,"method":"system.status","params":{}}"#,
        r#"{"version":1,"version":1,"type":"request","id":7,"method":"system.status","params":{}}"#,
        r#"{"version":1,"type":"request","id":7,"params":{}}"#,
        r#"{"version":1,"type":"request","id":7,"method":null,"params":{}}"#,
        r#"{"version":1,"type":"request","id":7,"method":"","params":{}}"#,
        r#"{"version":1,"type":"request","id":7,"method":"a","method":"b","params":{}}"#,
        r#"{"version":1,"type":"request","id":7,"method":"system.status"}"#,
        r#"{"version":1,"type":"request","id":7,"method":"system.status","params":null}"#,
        r#"{"version":1,"type":"request","id":7,"method":"system.status","params":[]}"#,
        r#"{"version":1,"type":"request","id":7,"method":"system.status","params":{},"params":{}}"#,
        r#"{"version":1,"type":"request","id":7,"method":"system.status","params":{"SECRET":"/private/path"}}"#,
        r#"{"version":1,"type":"request","id":7,"method":"system.status","params":{},"SECRET":"/private/path"}"#,
        // Structure is checked before unsupported-version policy.
        r#"{"version":2,"type":"request","id":7,"method":null,"params":{}}"#,
    ] {
        correlated(wire.as_bytes(), 7, error_codes::INVALID_REQUEST);
    }
}

#[test]
fn integer_boundaries_versions_and_complete_requests() {
    correlated(br#"{"version":2,"type":"request","id":7,"method":"system.status","params":{"extra":true}}"#, 7, error_codes::PROTOCOL_MISMATCH);
    assert!(
        matches!(
            validate_request(
                br#"{"version":1,"type":"request","id":7,"method":"reserved.future","params":{}}"#
            ),
            RequestValidation::Request(_)
        ),
        "structural validation must not install or dispatch methods"
    );
    for id in [0, u64::MAX] {
        let wire = format!(
            r#"{{"version":1,"type":"request","id":{id},"method":"system.status","params":{{}}}}"#
        );
        let RequestValidation::Request(request) = validate_request(wire.as_bytes()) else {
            panic!("valid request rejected")
        };
        assert_eq!(request.id, id);
        for version in [0, 2, u32::MAX] {
            let wire = wire.replace("\"version\":1", &format!("\"version\":{version}"));
            correlated(wire.as_bytes(), id, error_codes::PROTOCOL_MISMATCH);
            let RequestValidation::Reply(Response::Error(reply)) =
                validate_request(wire.as_bytes())
            else {
                unreachable!()
            };
            assert_eq!(
                reply.error.details.unwrap(),
                *serde_json::json!({"supported_versions":[1]})
                    .as_object()
                    .unwrap()
            );
        }
    }
    // Exactly 1 MiB, including whitespace before the JSON object, remains valid.
    let wire = br#"{"version":1,"type":"request","id":0,"method":"system.status","params":{}}"#;
    let mut padded = vec![b' '; 1024 * 1024 - wire.len()];
    padded.extend_from_slice(wire);
    assert!(matches!(
        validate_request(&padded),
        RequestValidation::Request(_)
    ));
}
