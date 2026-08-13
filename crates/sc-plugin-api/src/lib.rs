use sc_types::{Digest, SCHEMA_VERSION};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::BTreeSet,
    error::Error,
    fmt,
    path::{Component, Path},
};

pub const PLUGIN_PROTOCOL_VERSION: u16 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PluginKind {
    Worker,
    Validator,
    Platform,
    Transport,
    ContactPlanProvider,
    SchedulerPolicy,
    ObjectStore,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Capability {
    ReadInput,
    WriteCandidate,
    ReadCandidate,
    EmitEvidence,
    EmitResourceEnvelope,
    EmitHealthEvent,
    EmitTimeQuality,
    ReadOutbox,
    WriteInbox,
    EmitContactPlan,
    ReadPlanningSnapshot,
    EmitPlacement,
    ReadObject,
    WriteImmutableObject,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginManifest {
    pub schema_version: u16,
    pub plugin_id: String,
    pub plugin_version: String,
    pub kind: PluginKind,
    pub protocol_version: u16,
    pub executable: String,
    pub executable_digest: Digest,
    #[serde(default)]
    pub arguments: Vec<String>,
    pub capabilities: BTreeSet<Capability>,
    pub default_timeout_ms: u64,
    pub max_response_bytes: u64,
    pub development_only: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PluginRequest {
    pub protocol_version: u16,
    pub request_id: String,
    pub plugin_id: String,
    pub operation: String,
    pub deadline_monotonic_ms: u64,
    pub payload: Value,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PluginResponse {
    pub protocol_version: u16,
    pub request_id: String,
    pub plugin_id: String,
    pub success: bool,
    pub payload: Value,
    pub diagnostics: Vec<String>,
    pub error: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ManifestError {
    UnsupportedSchema,
    UnsupportedProtocol,
    InvalidIdentity,
    UnsafeExecutablePath,
    InvalidLimits,
    CapabilityNotAllowed {
        kind: PluginKind,
        capability: Capability,
    },
}
impl fmt::Display for ManifestError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}
impl Error for ManifestError {}

impl PluginManifest {
    pub fn validate(&self) -> Result<(), ManifestError> {
        if self.schema_version != SCHEMA_VERSION {
            return Err(ManifestError::UnsupportedSchema);
        }
        if self.protocol_version != PLUGIN_PROTOCOL_VERSION {
            return Err(ManifestError::UnsupportedProtocol);
        }
        if !valid_id(&self.plugin_id) || !valid_version(&self.plugin_version) {
            return Err(ManifestError::InvalidIdentity);
        }
        let path = Path::new(&self.executable);
        if path.is_absolute()
            || path.components().any(|c| {
                matches!(
                    c,
                    Component::ParentDir | Component::RootDir | Component::Prefix(_)
                )
            })
        {
            return Err(ManifestError::UnsafeExecutablePath);
        }
        if self.default_timeout_ms == 0
            || self.default_timeout_ms > 300_000
            || self.max_response_bytes == 0
            || self.max_response_bytes > 16 * 1024 * 1024
        {
            return Err(ManifestError::InvalidLimits);
        }
        if self.arguments.len() > 32
            || self
                .arguments
                .iter()
                .any(|argument| argument.len() > 1024 || argument.contains('\0'))
        {
            return Err(ManifestError::InvalidLimits);
        }
        for capability in &self.capabilities {
            if !allowed(self.kind, *capability) {
                return Err(ManifestError::CapabilityNotAllowed {
                    kind: self.kind,
                    capability: *capability,
                });
            }
        }
        Ok(())
    }
}
fn valid_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && value.bytes().all(|b| {
            b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'.' | b'_')
        })
}
fn valid_version(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
}
fn allowed(kind: PluginKind, c: Capability) -> bool {
    match kind {
        PluginKind::Worker => matches!(c, Capability::ReadInput | Capability::WriteCandidate),
        PluginKind::Validator => matches!(
            c,
            Capability::ReadInput | Capability::ReadCandidate | Capability::EmitEvidence
        ),
        PluginKind::Platform => matches!(
            c,
            Capability::EmitResourceEnvelope
                | Capability::EmitHealthEvent
                | Capability::EmitTimeQuality
        ),
        PluginKind::Transport => matches!(c, Capability::ReadOutbox | Capability::WriteInbox),
        PluginKind::ContactPlanProvider => matches!(c, Capability::EmitContactPlan),
        PluginKind::SchedulerPolicy => matches!(
            c,
            Capability::ReadPlanningSnapshot | Capability::EmitPlacement
        ),
        PluginKind::ObjectStore => {
            matches!(c, Capability::ReadObject | Capability::WriteImmutableObject)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn manifest() -> PluginManifest {
        PluginManifest {
            schema_version: SCHEMA_VERSION,
            plugin_id: "dev.worker".into(),
            plugin_version: "1.0.0".into(),
            kind: PluginKind::Worker,
            protocol_version: PLUGIN_PROTOCOL_VERSION,
            executable: "worker.exe".into(),
            executable_digest: Digest::sha256(b"worker"),
            arguments: Vec::new(),
            capabilities: [Capability::ReadInput, Capability::WriteCandidate]
                .into_iter()
                .collect(),
            default_timeout_ms: 1000,
            max_response_bytes: 4096,
            development_only: true,
        }
    }
    #[test]
    fn safe_manifest_is_accepted() {
        assert_eq!(manifest().validate(), Ok(()));
    }
    #[test]
    fn traversal_executable_is_rejected() {
        let mut m = manifest();
        m.executable = "../worker".into();
        assert_eq!(m.validate(), Err(ManifestError::UnsafeExecutablePath));
    }
    #[test]
    fn capability_escalation_is_rejected() {
        let mut m = manifest();
        m.capabilities.insert(Capability::EmitEvidence);
        assert!(matches!(
            m.validate(),
            Err(ManifestError::CapabilityNotAllowed { .. })
        ));
    }
}
