//! Stable, versioned wire/persistence domain model. No raw memory layouts are persisted.

use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};
use std::fmt;

pub const SCHEMA_VERSION: u16 = 1;

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Digest(pub String);

impl Digest {
    pub fn sha256(bytes: &[u8]) -> Self {
        Self(hex::encode(Sha256::digest(bytes)))
    }

    pub fn verify(&self, bytes: &[u8]) -> bool {
        *self == Self::sha256(bytes)
    }
}

impl fmt::Display for Digest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VersionedId {
    pub schema_version: u16,
    pub id: String,
}

impl VersionedId {
    pub fn v1(id: impl Into<String>) -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            id: id.into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DeterminismProfile {
    Deterministic,
    NumericTolerance { absolute_microunits: u64 },
    NonDeterministic,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SurvivabilityClass {
    Ephemeral,
    SingleEpochRpo,
    Critical,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResourceEnvelope {
    pub schema_version: u16,
    pub envelope_id: String,
    pub max_power_mw: u64,
    pub thermal_margin_millic: i64,
    pub storage_bytes: u64,
    pub compute_millis: u64,
    pub link_authorized: bool,
    pub tighten_response_deadline_ms: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ValidationPolicy {
    DigestOnly,
    DomainInvariant {
        validator_version: String,
    },
    DeterministicReplay {
        validator_version: String,
    },
    ReplicaVote {
        replicas: u16,
        independent_fault_domains: Vec<String>,
    },
    HeterogeneousWitness {
        validator_version: String,
    },
    Abft {
        kernel: String,
    },
    SampledRecompute {
        sample_parts_per_million: u32,
    },
    HumanOrFlightGate,
}

impl ValidationPolicy {
    pub fn permits_semantic_certification(&self) -> bool {
        !matches!(self, Self::DigestOnly)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ComputeCapsule {
    pub schema_version: u16,
    pub capsule_id: String,
    pub workload_id: String,
    pub workload_version: String,
    pub input_manifest: Digest,
    pub worker_binary_digest: Digest,
    pub validation_policy: ValidationPolicy,
    pub resource_envelope: ResourceEnvelope,
    pub deadline_mission_ms: Option<u64>,
    pub survivability_class: SurvivabilityClass,
    pub determinism_profile: DeterminismProfile,
    pub input_schema: String,
    pub output_schema: String,
}

impl ComputeCapsule {
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.schema_version != SCHEMA_VERSION {
            return Err("unsupported capsule schema");
        }
        if self.capsule_id.is_empty() || self.workload_id.is_empty() {
            return Err("missing stable identifier");
        }
        if !self.validation_policy.permits_semantic_certification() {
            return Err("DigestOnly cannot certify semantics");
        }
        if self.resource_envelope.schema_version != SCHEMA_VERSION {
            return Err("unsupported resource envelope schema");
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lease {
    pub schema_version: u16,
    pub attempt_id: String,
    pub generation: u64,
    pub issued_monotonic_ms: u64,
    pub expires_monotonic_ms: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Attempt {
    pub schema_version: u16,
    pub attempt_id: String,
    pub capsule_id: String,
    pub lease: Lease,
    pub executor_node: String,
    pub worker_binary_digest: Digest,
    pub parent_epoch_id: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArenaHeader {
    pub schema_version: u16,
    pub arena_id: String,
    pub attempt_id: String,
    pub generation: u64,
    pub parent_epoch_id: Option<String>,
    pub payload_len: u64,
    pub payload_digest: Digest,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CandidateResult {
    pub schema_version: u16,
    pub candidate_id: String,
    pub attempt_id: String,
    pub lease_generation: u64,
    pub parent_epoch_id: Option<String>,
    pub input_digest: Digest,
    pub output_digest: Digest,
    pub output_len: u64,
    pub worker_binary_digest: Digest,
    pub sealed: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ValidationCheck {
    pub name: String,
    pub passed: bool,
    pub detail: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Evidence {
    pub schema_version: u16,
    pub evidence_id: String,
    pub capsule_id: String,
    pub attempt_id: String,
    pub lease_generation: u64,
    pub parent_epoch_id: Option<String>,
    pub input_digest: Digest,
    pub output_digest: Digest,
    pub worker_binary_digest: Digest,
    pub validator_version: String,
    pub fault_hypothesis: String,
    pub checks: Vec<ValidationCheck>,
    pub passed: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CertifiedEpoch {
    pub schema_version: u16,
    pub epoch_id: String,
    pub parent_epoch_id: Option<String>,
    pub state_root: Digest,
    pub attempt_id: String,
    pub lease_generation: u64,
    pub evidence_digest: Digest,
    pub policy_satisfaction: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ObjectManifest {
    pub schema_version: u16,
    pub object_id: String,
    pub length: u64,
    pub content_digest: Digest,
    pub creation_attempt_id: String,
    pub generation: u64,
    pub parent_object_id: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CustodyObject {
    pub schema_version: u16,
    pub custody_id: String,
    pub object_digest: Digest,
    pub current_custodian: String,
    pub target_custodian: String,
    pub expires_mission_ms: Option<u64>,
    pub generation: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CustodyReceipt {
    pub schema_version: u16,
    pub receipt_id: String,
    pub custody_id: String,
    pub object_digest: Digest,
    pub generation: u64,
    pub durable: bool,
    pub receiver: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ContactOpportunity {
    pub schema_version: u16,
    pub contact_id: String,
    pub from_node: String,
    pub to_node: String,
    pub starts_mission_ms: u64,
    pub ends_mission_ms: u64,
    pub expected_capacity_bytes: u64,
    pub energy_mj: u64,
    pub confidence: f32,
    pub plan_version: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ContactPlan {
    pub schema_version: u16,
    pub plan_id: String,
    pub version: String,
    pub expires_mission_ms: u64,
    pub opportunities: Vec<ContactOpportunity>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NodeHealthEvent {
    pub schema_version: u16,
    pub event_id: String,
    pub node_id: String,
    pub monotonic_ms: u64,
    pub mission_ms: Option<u64>,
    pub time_quality: String,
    pub category: String,
    pub detail: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn digest_only_is_not_semantic_certification() {
        assert!(!ValidationPolicy::DigestOnly.permits_semantic_certification());
    }

    #[test]
    fn digest_detects_bit_flip() {
        let digest = Digest::sha256(b"authoritative");
        assert!(digest.verify(b"authoritative"));
        assert!(!digest.verify(b"authoritativd"));
    }
}
