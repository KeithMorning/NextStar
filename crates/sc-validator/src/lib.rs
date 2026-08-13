use sc_types::{
    CandidateResult, ComputeCapsule, Digest, Evidence, SCHEMA_VERSION, ValidationCheck,
    ValidationPolicy,
};

pub const VALIDATOR_VERSION: &str = "sc-deterministic-xor/1";

pub fn transform(input: &[u8], key: u8) -> Vec<u8> {
    input.iter().map(|b| b ^ key).collect()
}

pub fn validate_replay(
    capsule: &ComputeCapsule,
    candidate: &CandidateResult,
    input: &[u8],
    output: &[u8],
    key: u8,
) -> Evidence {
    let replay = transform(input, key);
    let expected_policy = matches!(&capsule.validation_policy, ValidationPolicy::DeterministicReplay { validator_version } if validator_version == VALIDATOR_VERSION);
    let checks = vec![
        check(
            "policy",
            expected_policy,
            "deterministic replay validator version is bound",
        ),
        check(
            "sealed",
            candidate.sealed,
            "candidate arena was sealed before validation",
        ),
        check(
            "input_digest",
            candidate.input_digest.verify(input)
                && candidate.input_digest == capsule.input_manifest,
            "input binds capsule and candidate",
        ),
        check(
            "output_digest",
            candidate.output_digest.verify(output),
            "sealed output digest matches bytes",
        ),
        check(
            "output_length",
            candidate.output_len == output.len() as u64,
            "declared output length matches",
        ),
        check(
            "worker_binary",
            candidate.worker_binary_digest == capsule.worker_binary_digest,
            "worker binary digest is bound",
        ),
        check(
            "semantic_replay",
            replay == output,
            "independent exact replay agrees",
        ),
    ];
    let passed = checks.iter().all(|c| c.passed);
    Evidence {
        schema_version: SCHEMA_VERSION,
        evidence_id: format!("evidence-{}", candidate.candidate_id),
        capsule_id: capsule.capsule_id.clone(),
        attempt_id: candidate.attempt_id.clone(),
        lease_generation: candidate.lease_generation,
        parent_epoch_id: candidate.parent_epoch_id.clone(),
        input_digest: Digest::sha256(input),
        output_digest: Digest::sha256(output),
        worker_binary_digest: candidate.worker_binary_digest.clone(),
        validator_version: VALIDATOR_VERSION.into(),
        fault_hypothesis: "H1/single-node".into(),
        checks,
        passed,
    }
}

fn check(name: &str, passed: bool, detail: &str) -> ValidationCheck {
    ValidationCheck {
        name: name.into(),
        passed,
        detail: detail.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sc_types::{DeterminismProfile, ResourceEnvelope, SurvivabilityClass};
    fn fixture(output: &[u8]) -> (ComputeCapsule, CandidateResult) {
        let input = b"abc";
        let worker = Digest::sha256(b"worker");
        let capsule = ComputeCapsule {
            schema_version: SCHEMA_VERSION,
            capsule_id: "c".into(),
            workload_id: "xor".into(),
            workload_version: "1".into(),
            input_manifest: Digest::sha256(input),
            worker_binary_digest: worker.clone(),
            validation_policy: ValidationPolicy::DeterministicReplay {
                validator_version: VALIDATOR_VERSION.into(),
            },
            resource_envelope: ResourceEnvelope {
                schema_version: SCHEMA_VERSION,
                envelope_id: "r".into(),
                max_power_mw: 1,
                thermal_margin_millic: 1,
                storage_bytes: 100,
                compute_millis: 100,
                link_authorized: false,
                tighten_response_deadline_ms: 10,
            },
            deadline_mission_ms: None,
            survivability_class: SurvivabilityClass::SingleEpochRpo,
            determinism_profile: DeterminismProfile::Deterministic,
            input_schema: "bytes/v1".into(),
            output_schema: "bytes/v1".into(),
        };
        let candidate = CandidateResult {
            schema_version: SCHEMA_VERSION,
            candidate_id: "r".into(),
            attempt_id: "a".into(),
            lease_generation: 1,
            parent_epoch_id: None,
            input_digest: Digest::sha256(input),
            output_digest: Digest::sha256(output),
            output_len: output.len() as u64,
            worker_binary_digest: worker,
            sealed: true,
        };
        (capsule, candidate)
    }
    #[test]
    fn correct_replay_passes() {
        let output = transform(b"abc", 42);
        let (c, r) = fixture(&output);
        assert!(validate_replay(&c, &r, b"abc", &output, 42).passed);
    }
    #[test]
    fn candidate_bit_flip_never_passes() {
        let good = transform(b"abc", 42);
        let (c, r) = fixture(&good);
        let mut bad = good;
        bad[0] ^= 1;
        assert!(!validate_replay(&c, &r, b"abc", &bad, 42).passed);
    }
}
