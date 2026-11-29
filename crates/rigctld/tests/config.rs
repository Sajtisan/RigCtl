use std::{fs, os::unix::fs::MetadataExt};

use rigctl_ipc::{
    RigCtlError,
    error_codes::{INVALID_PROFILE, INVALID_VALUE},
};
use rigctld::{
    config::{parse_config, parse_mouse_profile, read_config, read_mouse_profile},
    paths::{ProfileKind, RigCtlPaths},
    profile_name::ProfileName,
};

const MOUSE: &str = "schema_version = 1\ndpi = 800\npolling_rate = 1000\n";

fn reason(error: RigCtlError, code: &str, reason: &str) {
    assert_eq!(error.code, code);
    assert_eq!(error.details.unwrap()["reason"], reason);
}

#[test]
fn valid_global_document_keeps_subsystem_references_separate() {
    let config = parse_config("schema_version = 1\n[mouse]\ndefault_profile = 'gaming'\n[keyboard]\ndefault_profile = 'gaming'\n[audio]\ndefault_profile = 'music-neutral'").unwrap();
    assert_eq!(config.mouse.default_profile.unwrap().as_str(), "gaming");
    assert_eq!(config.keyboard.default_profile.unwrap().as_str(), "gaming");
    assert_eq!(
        config.audio.default_profile.unwrap().as_str(),
        "music-neutral"
    );
}

#[test]
fn absent_optional_tables_and_references_mean_no_default() {
    for source in [
        "schema_version = 1",
        "schema_version = 1\n[mouse]\n[keyboard]\n[audio]",
    ] {
        let config = parse_config(source).unwrap();
        assert!(config.mouse.default_profile.is_none());
        assert!(config.keyboard.default_profile.is_none());
        assert!(config.audio.default_profile.is_none());
    }
}

#[test]
fn mouse_identity_comes_from_filename_and_integer_fields_are_preserved() {
    let profile = parse_mouse_profile("gaming.toml", MOUSE).unwrap();
    assert_eq!(profile.name.as_str(), "gaming");
    assert_eq!(profile.dpi, 800);
    assert_eq!(profile.polling_rate, 1000);
    // Structure does not promise these values are semantically/hardware supported.
    assert_eq!(
        parse_mouse_profile("x.toml", "schema_version=1\ndpi=-1\npolling_rate=0")
            .unwrap()
            .dpi,
        -1
    );
}

#[test]
fn malformed_toml_is_rejected_in_each_defined_schema() {
    for source in [
        "[",
        "schema_version =",
        "schema_version=1\nschema_version=1",
        "schema_version=1\nunknown = ['SECRET'",
        "schema_version=1\n[mouse]\n[mouse]",
    ] {
        reason(
            parse_config(source).unwrap_err(),
            INVALID_VALUE,
            "malformed_toml",
        );
        reason(
            parse_mouse_profile("gaming.toml", source).unwrap_err(),
            INVALID_PROFILE,
            "malformed_toml",
        );
    }
}

#[test]
fn versions_are_required_integer_one_before_structure_validation() {
    for (header, expected) in [
        ("", "missing_field"),
        ("schema_version=0", "unsupported_schema_version"),
        ("schema_version=2", "unsupported_schema_version"),
        ("schema_version=-1", "unsupported_schema_version"),
        ("schema_version='1'", "invalid_type"),
        ("schema_version=1.0", "invalid_type"),
        ("schema_version=true", "invalid_type"),
        ("schema_version=[]", "invalid_type"),
        ("schema_version={}", "invalid_type"),
    ] {
        reason(parse_config(header).unwrap_err(), INVALID_VALUE, expected);
        reason(
            parse_mouse_profile(
                "gaming.toml",
                &format!("{header}\ndpi=800\npolling_rate=1000"),
            )
            .unwrap_err(),
            INVALID_PROFILE,
            expected,
        );
    }
}

#[test]
fn unknown_and_embedded_payload_fields_are_rejected() {
    for extra in [
        "name='SECRET'",
        "dpi=800",
        "daemon={}",
        "mouse={defaut_profile='gaming'}",
        "keyboard={keymap=[]}",
        "audio={filter=[]}",
    ] {
        reason(
            parse_config(&format!("schema_version=1\n{extra}")).unwrap_err(),
            INVALID_VALUE,
            "unknown_field",
        );
    }
    for extra in [
        "name='gaming'",
        "dpi_stages=[]",
        "filter=[]",
        "mouse={}",
        "SECRET='SECRET'",
    ] {
        reason(
            parse_mouse_profile("gaming.toml", &format!("{MOUSE}{extra}")).unwrap_err(),
            INVALID_PROFILE,
            "unknown_field",
        );
    }
}

#[test]
fn mouse_fields_are_required_and_never_defaulted() {
    for fields in ["", "dpi=800", "polling_rate=1000"] {
        reason(
            parse_mouse_profile("gaming.toml", &format!("schema_version=1\n{fields}")).unwrap_err(),
            INVALID_PROFILE,
            "missing_field",
        );
    }
}

#[test]
fn invalid_types_are_rejected_without_coercion() {
    for value in ["'800'", "800.0", "true", "[]", "{}", "1979-05-27"] {
        for fields in [
            format!("dpi={value}\npolling_rate=1000"),
            format!("dpi=800\npolling_rate={value}"),
        ] {
            reason(
                parse_mouse_profile("gaming.toml", &format!("schema_version=1\n{fields}"))
                    .unwrap_err(),
                INVALID_PROFILE,
                "invalid_type",
            );
        }
        if value != "{}" {
            reason(
                parse_config(&format!("schema_version=1\nmouse={value}")).unwrap_err(),
                INVALID_VALUE,
                "invalid_type",
            );
        }
    }
}

#[test]
fn references_require_valid_profile_names_and_string_types() {
    for table in ["mouse", "keyboard", "audio"] {
        for name in [
            "",
            "Gaming",
            "../gaming",
            "a/b",
            "a\\b",
            "-a",
            "a-",
            "a.toml",
        ] {
            reason(
                parse_config(&format!(
                    "schema_version=1\n[{table}]\ndefault_profile='{name}'"
                ))
                .unwrap_err(),
                INVALID_VALUE,
                "invalid_profile_name",
            );
        }
        for value in ["1", "true", "[]", "{}"] {
            reason(
                parse_config(&format!(
                    "schema_version=1\n[{table}]\ndefault_profile={value}"
                ))
                .unwrap_err(),
                INVALID_VALUE,
                "invalid_type",
            );
        }
    }
}

#[test]
fn profile_parser_rejects_paths_extensions_and_duplicate_identity() {
    for filename in [
        "gaming",
        "gaming.TOML",
        ".toml",
        "../gaming.toml",
        "/gaming.toml",
        "a/b.toml",
        "a\\b.toml",
        "Gaming.toml",
    ] {
        assert_eq!(
            parse_mouse_profile(filename, MOUSE).unwrap_err().code,
            INVALID_PROFILE
        );
    }
    reason(
        parse_mouse_profile("gaming.toml", &format!("{MOUSE}name='other'")).unwrap_err(),
        INVALID_PROFILE,
        "unknown_field",
    );
}

#[test]
fn public_errors_have_controlled_context_and_round_trip() {
    for error in [
        parse_config("schema_version=1\nSECRET='SECRET'").unwrap_err(),
        parse_mouse_profile(
            "gaming.toml",
            "schema_version=1\ndpi='SECRET'\npolling_rate=1000",
        )
        .unwrap_err(),
        parse_config("schema_version='SECRET'").unwrap_err(),
    ] {
        let encoded = serde_json::to_string(&error).unwrap();
        assert!(!encoded.contains("SECRET"));
        assert_eq!(
            serde_json::from_str::<RigCtlError>(&encoded).unwrap(),
            error
        );
        assert!(error.details.as_ref().unwrap().contains_key("field"));
    }
}

#[test]
fn reads_preserve_files_and_defaults_never_create_missing_profiles() {
    let temp = tempfile::tempdir().unwrap();
    let paths = RigCtlPaths::from_env(|key| (key == "XDG_CONFIG_HOME").then(|| temp.path().into()));
    assert_eq!(read_config(&paths).unwrap_err().code, INVALID_VALUE);
    let name = ProfileName::parse("gaming").unwrap();
    assert_eq!(
        read_mouse_profile(&paths, &name).unwrap_err().code,
        INVALID_PROFILE
    );
    assert_eq!(fs::read_dir(temp.path()).unwrap().count(), 0);
    fs::create_dir_all(paths.profile_dir(ProfileKind::Mouse).unwrap()).unwrap();
    let config_path = paths.config_file().unwrap();
    let profile_path = paths.profile_file(ProfileKind::Mouse, &name).unwrap();
    let source = "# retain formatting\nschema_version=1\n[mouse]\ndefault_profile='missing'\n";
    fs::write(&config_path, source).unwrap();
    fs::write(&profile_path, MOUSE).unwrap();
    let before = fs::metadata(&config_path).unwrap();
    let profile_before = fs::metadata(&profile_path).unwrap();
    assert_eq!(
        read_config(&paths)
            .unwrap()
            .mouse
            .default_profile
            .unwrap()
            .as_str(),
        "missing"
    );
    read_mouse_profile(&paths, &name).unwrap();
    assert_eq!(fs::read_to_string(&config_path).unwrap(), source);
    assert_eq!(fs::read_to_string(&profile_path).unwrap(), MOUSE);
    let profile_after = fs::metadata(&profile_path).unwrap();
    assert_eq!(
        (
            profile_before.ino(),
            profile_before.mode(),
            profile_before.mtime(),
            profile_before.mtime_nsec()
        ),
        (
            profile_after.ino(),
            profile_after.mode(),
            profile_after.mtime(),
            profile_after.mtime_nsec()
        )
    );
    let after = fs::metadata(&config_path).unwrap();
    assert_eq!(
        (
            before.ino(),
            before.mode(),
            before.mtime(),
            before.mtime_nsec()
        ),
        (after.ino(), after.mode(), after.mtime(), after.mtime_nsec())
    );
    assert_eq!(
        fs::read_dir(paths.profile_dir(ProfileKind::Mouse).unwrap())
            .unwrap()
            .count(),
        1
    );
    assert!(!paths.profile_dir(ProfileKind::Keyboard).unwrap().exists());
    assert!(!paths.profile_dir(ProfileKind::Audio).unwrap().exists());
    // Reading a valid document with defaults cannot rewrite its formatting either.
    let optional_source = "# no configured defaults\nschema_version = 1\n";
    fs::write(&config_path, optional_source).unwrap();
    assert!(read_config(&paths).unwrap().mouse.default_profile.is_none());
    assert_eq!(fs::read_to_string(&config_path).unwrap(), optional_source);
    fs::write(&config_path, "schema_version=2").unwrap();
    reason(
        read_config(&paths).unwrap_err(),
        INVALID_VALUE,
        "unsupported_schema_version",
    );
    assert_eq!(
        fs::read_to_string(&config_path).unwrap(),
        "schema_version=2"
    );
    // Invalid UTF-8 and invalid documents are also read-only failures.
    for bytes in [&b"\xff"[..], &b"schema_version=2"[..]] {
        fs::write(&profile_path, bytes).unwrap();
        assert_eq!(
            read_mouse_profile(&paths, &name).unwrap_err().code,
            INVALID_PROFILE
        );
        assert_eq!(fs::read(&profile_path).unwrap(), bytes);
    }
}

#[test]
fn deferred_subsystem_references_do_not_load_or_modify_profiles() {
    let temp = tempfile::tempdir().unwrap();
    let paths = RigCtlPaths::from_env(|key| (key == "XDG_CONFIG_HOME").then(|| temp.path().into()));
    let name = ProfileName::parse("gaming").unwrap();
    for kind in [ProfileKind::Keyboard, ProfileKind::Audio] {
        fs::create_dir_all(paths.profile_dir(kind).unwrap()).unwrap();
        fs::write(paths.profile_file(kind, &name).unwrap(), b"\xffunmapped").unwrap();
    }
    let source = "schema_version=1\n[keyboard]\ndefault_profile='gaming'\n[audio]\ndefault_profile='gaming'\n";
    fs::write(paths.config_file().unwrap(), source).unwrap();
    let config = read_config(&paths).unwrap();
    assert_eq!(config.keyboard.default_profile.as_ref(), Some(&name));
    assert_eq!(config.audio.default_profile.as_ref(), Some(&name));
    for kind in [ProfileKind::Keyboard, ProfileKind::Audio] {
        assert_eq!(
            fs::read(paths.profile_file(kind, &name).unwrap()).unwrap(),
            b"\xffunmapped"
        );
    }
    assert_eq!(
        fs::read_to_string(paths.config_file().unwrap()).unwrap(),
        source
    );
    assert!(!paths.profile_dir(ProfileKind::Mouse).unwrap().exists());
}
