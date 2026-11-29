use std::{
    fs,
    os::unix::fs::{MetadataExt, PermissionsExt, symlink},
};

use rigctl_ipc::error_codes;
use rigctld::{
    config::{parse_config, parse_mouse_profile, read_config, read_mouse_profile},
    paths::{ProfileKind, RigCtlPaths},
    persistence::{replace_config, replace_mouse_profile},
    profile_name::ProfileName,
};

const CONFIG: &str = "schema_version=1\n[mouse]\ndefault_profile='gaming'\n";
const MOUSE: &str = "schema_version=1\ndpi=800\npolling_rate=1000\n";

fn paths(directory: &tempfile::TempDir) -> RigCtlPaths {
    RigCtlPaths::from_env(|key| (key == "XDG_CONFIG_HOME").then(|| directory.path().into()))
}

#[test]
fn complete_global_and_mouse_replacements_round_trip_with_private_permissions() {
    let directory = tempfile::tempdir().unwrap();
    let paths = paths(&directory);
    let name = ProfileName::parse("gaming").unwrap();
    fs::create_dir_all(paths.profile_dir(ProfileKind::Mouse).unwrap()).unwrap();
    let config = paths.config_file().unwrap();
    let mouse = paths.profile_file(ProfileKind::Mouse, &name).unwrap();
    for target in [&config, &mouse] {
        fs::write(target, "schema_version=1\n# previous").unwrap();
        fs::set_permissions(target, fs::Permissions::from_mode(0o644)).unwrap();
    }
    let old_inode = fs::metadata(&config).unwrap().ino();
    replace_config(&paths, CONFIG).unwrap();
    replace_mouse_profile(&paths, &name, MOUSE).unwrap();
    assert_eq!(fs::read_to_string(&config).unwrap(), CONFIG);
    assert_eq!(fs::read_to_string(&mouse).unwrap(), MOUSE);
    assert_eq!(read_config(&paths).unwrap(), parse_config(CONFIG).unwrap());
    assert_eq!(
        read_mouse_profile(&paths, &name).unwrap(),
        parse_mouse_profile("gaming.toml", MOUSE).unwrap()
    );
    assert_ne!(fs::metadata(&config).unwrap().ino(), old_inode);
    for target in [&config, &mouse] {
        assert_eq!(
            fs::metadata(target).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
    assert_eq!(
        fs::read_dir(paths.config_dir().unwrap()).unwrap().count(),
        2
    );
    assert_eq!(
        fs::read_dir(paths.profile_dir(ProfileKind::Mouse).unwrap())
            .unwrap()
            .count(),
        1
    );
    assert!(!paths.profile_dir(ProfileKind::Keyboard).unwrap().exists());
    assert!(!paths.profile_dir(ProfileKind::Audio).unwrap().exists());
}

#[test]
fn intentional_replacement_can_create_a_missing_target_in_an_existing_parent() {
    let directory = tempfile::tempdir().unwrap();
    let paths = paths(&directory);
    let name = ProfileName::parse("gaming").unwrap();
    fs::create_dir_all(paths.profile_dir(ProfileKind::Mouse).unwrap()).unwrap();
    replace_config(&paths, CONFIG).unwrap();
    replace_mouse_profile(&paths, &name, MOUSE).unwrap();
    assert_eq!(
        fs::read_to_string(paths.config_file().unwrap()).unwrap(),
        CONFIG
    );
    assert_eq!(read_mouse_profile(&paths, &name).unwrap().dpi, 800);
}

#[test]
fn validation_failures_never_touch_existing_or_missing_targets() {
    let directory = tempfile::tempdir().unwrap();
    let paths = paths(&directory);
    let name = ProfileName::parse("gaming").unwrap();
    let invalid = [
        "[",
        "schema_version=2",
        "schema_version='1'",
        "schema_version=1\nunknown=1",
    ];
    for source in invalid {
        assert_eq!(
            replace_config(&paths, source).unwrap_err().code,
            error_codes::INVALID_VALUE
        );
        assert_eq!(
            replace_mouse_profile(&paths, &name, source)
                .unwrap_err()
                .code,
            error_codes::INVALID_PROFILE
        );
        assert_eq!(fs::read_dir(directory.path()).unwrap().count(), 0);
    }
    fs::create_dir_all(paths.profile_dir(ProfileKind::Mouse).unwrap()).unwrap();
    replace_config(&paths, CONFIG).unwrap();
    replace_mouse_profile(&paths, &name, MOUSE).unwrap();
    for source in invalid {
        replace_config(&paths, source).unwrap_err();
        replace_mouse_profile(&paths, &name, source).unwrap_err();
        assert_eq!(
            fs::read_to_string(paths.config_file().unwrap()).unwrap(),
            CONFIG
        );
        assert_eq!(
            fs::read_to_string(paths.profile_file(ProfileKind::Mouse, &name).unwrap()).unwrap(),
            MOUSE
        );
    }
    // Required mouse fields and embedded filename identity use the same strict parser.
    for source in [
        "schema_version=1",
        "schema_version=1\ndpi=800",
        "schema_version=1\ndpi=800\npolling_rate=1000\nname='gaming'",
    ] {
        assert_eq!(
            replace_mouse_profile(&paths, &name, source)
                .unwrap_err()
                .code,
            error_codes::INVALID_PROFILE
        );
    }
    assert_eq!(
        fs::read_dir(paths.config_dir().unwrap()).unwrap().count(),
        2
    );
    assert_eq!(
        fs::read_dir(paths.profile_dir(ProfileKind::Mouse).unwrap())
            .unwrap()
            .count(),
        1
    );
}

#[test]
fn missing_parent_is_reported_without_creating_directories() {
    let directory = tempfile::tempdir().unwrap();
    let paths = paths(&directory);
    let error = replace_config(&paths, CONFIG).unwrap_err();
    assert_eq!(error.code, error_codes::INTERNAL_ERROR);
    assert_eq!(error.details.unwrap()["operation"], "create_temporary");
    assert_eq!(fs::read_dir(directory.path()).unwrap().count(), 0);
}

#[test]
fn real_rename_failure_preserves_destination_and_removes_temporary() {
    let directory = tempfile::tempdir().unwrap();
    let paths = paths(&directory);
    let target = paths.config_file().unwrap();
    fs::create_dir_all(&target).unwrap();
    fs::write(target.join("sentinel"), "unchanged").unwrap();
    let error = replace_config(&paths, CONFIG).unwrap_err();
    assert_eq!(error.details.unwrap()["operation"], "rename");
    assert_eq!(
        fs::read_to_string(target.join("sentinel")).unwrap(),
        "unchanged"
    );
    assert_eq!(
        fs::read_dir(paths.config_dir().unwrap()).unwrap().count(),
        1
    );
}

#[test]
fn replacement_replaces_symlink_entry_and_leaves_old_hardlinks_unchanged() {
    let directory = tempfile::tempdir().unwrap();
    let paths = paths(&directory);
    fs::create_dir_all(paths.config_dir().unwrap()).unwrap();
    let original = directory.path().join("original");
    fs::write(&original, "old contents").unwrap();
    let target = paths.config_file().unwrap();
    symlink(&original, &target).unwrap();
    replace_config(&paths, CONFIG).unwrap();
    assert!(
        !fs::symlink_metadata(&target)
            .unwrap()
            .file_type()
            .is_symlink()
    );
    assert_eq!(fs::read_to_string(&original).unwrap(), "old contents");
    fs::remove_file(&target).unwrap();
    fs::hard_link(&original, &target).unwrap();
    replace_config(&paths, CONFIG).unwrap();
    assert_eq!(fs::read_to_string(&original).unwrap(), "old contents");
    assert_eq!(fs::read_to_string(&target).unwrap(), CONFIG);
}
