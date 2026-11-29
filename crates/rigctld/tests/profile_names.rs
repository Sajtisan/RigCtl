use rigctl_ipc::error_codes::INVALID_PROFILE;
use rigctld::{
    paths::{ProfileKind, RigCtlPaths},
    profile_name::ProfileName,
};

#[test]
fn valid_names_follow_the_exact_character_contract() {
    // Repeated internal hyphens are allowed by the documented character rules.
    for name in [
        "default",
        "gaming",
        "competitive-fps",
        "music-neutral",
        "profile2",
        "a",
        "0",
        "2fast",
        "a--b",
    ] {
        assert_eq!(ProfileName::parse(name).unwrap().as_str(), name);
    }
}

#[test]
fn invalid_names_are_rejected_without_echoing_input() {
    for name in [
        "",
        "Gaming",
        "my profile",
        "../gaming",
        "gaming/profile",
        "gaming\\profile",
        "-gaming",
        "gaming-",
        "-",
        ".",
        "..",
        "/gaming",
        "gaming.toml",
        "a_b",
        "é",
        "a\0b",
        "a\nb",
    ] {
        let error = ProfileName::parse(name).unwrap_err();
        assert_eq!(error.code, INVALID_PROFILE);
        assert!(error.details.is_none());
    }
}

#[test]
fn filenames_have_independent_subsystem_namespaces_without_io() {
    let temp = tempfile::tempdir().unwrap();
    let paths = RigCtlPaths::from_env(|key| (key == "XDG_CONFIG_HOME").then(|| temp.path().into()));
    let name = ProfileName::parse("gaming").unwrap();
    for (kind, directory) in [
        (ProfileKind::Mouse, "mouse"),
        (ProfileKind::Keyboard, "keyboard"),
        (ProfileKind::Audio, "audio"),
    ] {
        assert_eq!(
            paths.profile_file(kind, &name).unwrap(),
            temp.path()
                .join("rigctl/profiles")
                .join(directory)
                .join("gaming.toml")
        );
    }
    assert_eq!(std::fs::read_dir(temp.path()).unwrap().count(), 0);
}
