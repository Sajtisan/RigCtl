use rigctl_ipc::{
    ConfigurationState, ProfileReferenceState, Response, SubsystemState, SystemStatus,
};
use serde_json::{Value, json};
const STATUS: &str = r#"{
 "daemon":{"version":"0.1.0","protocol_version":1,"uptime_ms":18446744073709551615},
 "configuration":{"state":"not_loaded","error":null,"profile_references":null},
 "subsystems":{"mouse":{"state":"not_implemented"},"keyboard":{"state":"disabled_pending_research"},
 "audio_eq":{"state":"not_implemented"},"crusher_anc2":{"state":"disabled_pending_research"}}
}"#;
#[test]
fn literal_status_and_error_fixtures_round_trip() {
    let result: SystemStatus = serde_json::from_str(STATUS).unwrap();
    assert_eq!(result.daemon.uptime_ms, u64::MAX);
    assert_eq!(result.configuration.state, ConfigurationState::NotLoaded);
    assert_eq!(
        serde_json::to_value(result).unwrap(),
        serde_json::from_str::<Value>(STATUS).unwrap()
    );
    let wire = r#"{"version":1,"type":"response","id":0,"status":"error","error":{"code":"future_code","message":"Unavailable","details":{"retry":false}}}"#;
    let response: Response = serde_json::from_str(wire).unwrap();
    assert_eq!(
        serde_json::to_value(response).unwrap(),
        serde_json::from_str::<Value>(wire).unwrap()
    );
}
#[test]
fn configured_references_degraded_errors_and_future_states() {
    for (spelling, expected) in [
        ("not_loaded", ConfigurationState::NotLoaded),
        ("defaults", ConfigurationState::Defaults),
        ("loaded", ConfigurationState::Loaded),
        ("degraded", ConfigurationState::Degraded),
    ] {
        assert_eq!(
            serde_json::from_value::<ConfigurationState>(json!(spelling)).unwrap(),
            expected
        );
    }
    for (spelling, expected) in [
        ("not_configured", ProfileReferenceState::NotConfigured),
        (
            "structurally_valid",
            ProfileReferenceState::StructurallyValid,
        ),
        ("invalid", ProfileReferenceState::Invalid),
        ("deferred", ProfileReferenceState::Deferred),
    ] {
        assert_eq!(
            serde_json::from_value::<ProfileReferenceState>(json!(spelling)).unwrap(),
            expected
        );
    }
    for (spelling, expected) in [
        ("not_implemented", SubsystemState::NotImplemented),
        (
            "disabled_pending_research",
            SubsystemState::DisabledPendingResearch,
        ),
    ] {
        assert_eq!(
            serde_json::from_value::<SubsystemState>(json!(spelling)).unwrap(),
            expected
        );
    }
    let mut wire: Value = serde_json::from_str(STATUS).unwrap();
    wire["configuration"] = json!({"state":"degraded","error":{"code":"future_code","message":"Failed"},
      "profile_references":{"mouse":{"name":"mouse_1","state":"invalid"},"keyboard":{"name":"keys","state":"deferred"},"audio":{"name":null,"state":"not_configured"}}});
    let result: SystemStatus = serde_json::from_value(wire.clone()).unwrap();
    assert_eq!(serde_json::to_value(result).unwrap(), wire);
    wire["configuration"]["state"] = json!("future_state");
    wire["daemon"]["future_key"] = json!(true);
    let result: SystemStatus = serde_json::from_value(wire).unwrap();
    assert_eq!(
        result.configuration.state,
        ConfigurationState::Unknown("future_state".into())
    );
}
#[test]
fn status_requires_all_fields_and_correct_types() {
    let wire: Value = serde_json::from_str(STATUS).unwrap();
    for path in [
        vec!["daemon"],
        vec!["configuration"],
        vec!["subsystems"],
        vec!["daemon", "version"],
        vec!["daemon", "protocol_version"],
        vec!["daemon", "uptime_ms"],
        vec!["configuration", "state"],
        vec!["configuration", "error"],
        vec!["configuration", "profile_references"],
        vec!["subsystems", "mouse"],
        vec!["subsystems", "keyboard"],
        vec!["subsystems", "audio_eq"],
        vec!["subsystems", "crusher_anc2"],
        vec!["subsystems", "mouse", "state"],
    ] {
        let mut invalid = wire.clone();
        let mut parent = &mut invalid;
        for key in &path[..path.len() - 1] {
            parent = &mut parent[*key];
        }
        parent
            .as_object_mut()
            .unwrap()
            .remove(path.last().unwrap().to_owned());
        assert!(
            serde_json::from_value::<SystemStatus>(invalid).is_err(),
            "{path:?}"
        );
    }
    for (field, value) in [
        ("uptime_ms", json!(-1)),
        ("uptime_ms", json!(1.0)),
        ("protocol_version", json!(4294967296u64)),
        ("version", json!(null)),
    ] {
        let mut invalid = wire.clone();
        invalid["daemon"][field] = value;
        assert!(serde_json::from_value::<SystemStatus>(invalid).is_err());
    }
    for error in [
        json!({"code":1,"message":"Failed"}),
        json!({"code":"x"}),
        json!({"code":"x","message":"Failed","details":[]}),
    ] {
        let mut invalid = wire.clone();
        invalid["configuration"]["error"] = error;
        assert!(serde_json::from_value::<SystemStatus>(invalid).is_err());
    }
}
