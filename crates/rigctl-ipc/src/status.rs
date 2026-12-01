//! `system.status` result data only. Construction and application policy belong to the daemon.
use crate::RigCtlError;
use serde::{Deserialize, Deserializer, Serialize};

// Nullable contract fields are required on the wire, even when their value is null.
fn nullable<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::deserialize(deserializer)
}

macro_rules! states {
    ($name:ident { $($variant:ident => $wire:literal),+ $(,)? }) => {
        #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
        #[serde(from = "String", into = "String")]
        pub enum $name { $($variant,)+ Unknown(String) }
        impl From<String> for $name {
            fn from(value: String) -> Self {
                match value.as_str() { $($wire => Self::$variant,)+ _ => Self::Unknown(value) }
            }
        }
        impl From<$name> for String {
            fn from(value: $name) -> Self {
                match value { $($name::$variant => $wire.into(),)+ $name::Unknown(value) => value }
            }
        }
    }
}
states!(ConfigurationState {
    NotLoaded => "not_loaded", Defaults => "defaults", Loaded => "loaded", Degraded => "degraded"
});
states!(ProfileReferenceState {
    NotConfigured => "not_configured", StructurallyValid => "structurally_valid",
    Invalid => "invalid", Deferred => "deferred"
});
states!(SubsystemState {
    NotImplemented => "not_implemented", DisabledPendingResearch => "disabled_pending_research"
});

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SystemStatus {
    pub daemon: DaemonStatus,
    pub configuration: ConfigurationStatus,
    pub subsystems: SubsystemsStatus,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DaemonStatus {
    pub version: String,
    pub protocol_version: u32,
    pub uptime_ms: u64,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ConfigurationStatus {
    pub state: ConfigurationState,
    #[serde(deserialize_with = "nullable")]
    pub error: Option<RigCtlError>,
    #[serde(deserialize_with = "nullable")]
    pub profile_references: Option<ProfileReferences>,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProfileReferences {
    pub mouse: ProfileReference,
    pub keyboard: ProfileReference,
    pub audio: ProfileReference,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProfileReference {
    #[serde(deserialize_with = "nullable")]
    pub name: Option<String>,
    pub state: ProfileReferenceState,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SubsystemsStatus {
    pub mouse: SubsystemStatus,
    pub keyboard: SubsystemStatus,
    pub audio_eq: SubsystemStatus,
    pub crusher_anc2: SubsystemStatus,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SubsystemStatus {
    pub state: SubsystemState,
}
