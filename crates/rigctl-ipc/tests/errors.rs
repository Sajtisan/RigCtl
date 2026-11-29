use rigctl_ipc::{ErrorResponse, Response, RigCtlError, error_codes::*};
use serde_json::json;

#[test]
fn stable_vocabulary_serializes_in_v1_responses() {
    let codes = [
        (DAEMON_UNAVAILABLE, "daemon_unavailable"),
        (DEVICE_NOT_FOUND, "device_not_found"),
        (BACKEND_UNAVAILABLE, "backend_unavailable"),
        (UNSUPPORTED_OPERATION, "unsupported_operation"),
        (UNSUPPORTED_VALUE, "unsupported_value"),
        (INVALID_VALUE, "invalid_value"),
        (INVALID_PROFILE, "invalid_profile"),
        (PERMISSION_DENIED, "permission_denied"),
        (TRANSPORT_ERROR, "transport_error"),
        (TIMEOUT, "timeout"),
        (VERIFICATION_FAILED, "verification_failed"),
        (CONFLICT, "conflict"),
        (PROTOCOL_MISMATCH, "protocol_mismatch"),
        (INVALID_REQUEST, "invalid_request"),
        (INTERNAL_ERROR, "internal_error"),
    ];
    for (code, literal) in codes {
        assert_eq!(code, literal);
        let response = Response::Error(ErrorResponse::new(
            42,
            RigCtlError::new(code, "Safe message"),
        ));
        let expected = json!({"version":1,"type":"response","id":42,"status":"error",
            "error":{"code":literal,"message":"Safe message"}});
        assert_eq!(serde_json::to_value(&response).unwrap(), expected);
        assert_eq!(
            serde_json::from_value::<Response>(expected).unwrap(),
            response
        );
    }
}

#[test]
fn optional_details_are_objects_and_round_trip() {
    for details in [
        json!({}),
        json!({"requested":700,"supported":[125,500,1000],"rollback":{"attempted":false}}),
    ] {
        let error = RigCtlError::with_details(
            UNSUPPORTED_VALUE,
            "Unsupported rate",
            details.as_object().unwrap().clone(),
        );
        let value = serde_json::to_value(&error).unwrap();
        assert_eq!(value["details"], details);
        assert_eq!(serde_json::from_value::<RigCtlError>(value).unwrap(), error);
    }
    let absent: RigCtlError =
        serde_json::from_value(json!({"code":TIMEOUT,"message":"Timed out"})).unwrap();
    assert!(absent.details.is_none());
    assert!(
        serde_json::to_value(absent)
            .unwrap()
            .get("details")
            .is_none()
    );
    // Existing v1 deserialization accepts null as absence; retain that behavior.
    let null: RigCtlError =
        serde_json::from_value(json!({"code":TIMEOUT,"message":"Timed out","details":null}))
            .unwrap();
    assert!(null.details.is_none());
    for details in [json!([]), json!("raw error"), json!(12), json!(false)] {
        assert!(
            serde_json::from_value::<RigCtlError>(
                json!({"code":TIMEOUT,"message":"Timed out","details":details})
            )
            .is_err()
        );
    }
}

#[test]
fn code_and_message_are_required_strings() {
    for value in [
        json!({}),
        json!({"code":"timeout"}),
        json!({"message":"Missing code"}),
        json!({"code":null,"message":"Bad code"}),
        json!({"code":"timeout","message":12}),
    ] {
        assert!(serde_json::from_value::<RigCtlError>(value).is_err());
    }
}

#[test]
fn unknown_codes_remain_forward_compatible() {
    let value = json!({"version":1,"type":"response","id":1,"status":"error",
        "error":{"code":"future_code","message":"Future failure","details":{"future":true}}});
    let response: Response = serde_json::from_value(value.clone()).unwrap();
    assert_eq!(serde_json::to_value(response).unwrap(), value);
}
