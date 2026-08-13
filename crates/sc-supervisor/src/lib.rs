use sc_arena::CandidateArena;
use sc_journal::{CrashPoint, Journal};
use sc_object_store::ObjectStore;
use sc_state_machine::{AttemptState, Machine, Transition};
use sc_types::{
    CandidateResult, CertifiedEpoch, ComputeCapsule, Digest, Evidence, ObjectManifest,
    SCHEMA_VERSION,
};
use sc_validator::validate_replay;
use serde::{Deserialize, Serialize};
use std::{
    error::Error,
    fmt, fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

pub trait Worker {
    fn execute(&self, read_only_input: &[u8], key: u8) -> Result<Vec<u8>, String>;
}
pub struct ReferenceWorker;
impl Worker for ReferenceWorker {
    fn execute(&self, input: &[u8], key: u8) -> Result<Vec<u8>, String> {
        Ok(sc_validator::transform(input, key))
    }
}

pub struct ProcessWorker {
    executable: PathBuf,
    timeout: Duration,
}
impl ProcessWorker {
    pub fn new(executable: impl Into<PathBuf>, timeout: Duration) -> Self {
        Self {
            executable: executable.into(),
            timeout,
        }
    }
}
impl Worker for ProcessWorker {
    fn execute(&self, input: &[u8], key: u8) -> Result<Vec<u8>, String> {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|e| e.to_string())?
            .as_nanos();
        let root = std::env::temp_dir().join(format!("sc-worker-{}-{nonce}", std::process::id()));
        fs::create_dir(&root).map_err(|e| e.to_string())?;
        let input_path = root.join("input.bin");
        let output_path = root.join("candidate.bin");
        fs::write(&input_path, input).map_err(|e| e.to_string())?;
        let mut permissions = fs::metadata(&input_path)
            .map_err(|e| e.to_string())?
            .permissions();
        permissions.set_readonly(true);
        fs::set_permissions(&input_path, permissions).map_err(|e| e.to_string())?;
        let mut child = Command::new(&self.executable)
            .arg(&input_path)
            .arg(&output_path)
            .arg(key.to_string())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| e.to_string())?;
        let start = Instant::now();
        let status = loop {
            match child.try_wait().map_err(|e| e.to_string())? {
                Some(status) => break status,
                None if start.elapsed() >= self.timeout => {
                    let _ = child.kill();
                    let _ = child.wait();
                    cleanup(&root);
                    return Err("worker deadline exceeded; process terminated".into());
                }
                None => thread::sleep(Duration::from_millis(2)),
            }
        };
        if !status.success() {
            cleanup(&root);
            return Err(format!("worker exited with {status}"));
        }
        let output = fs::read(&output_path).map_err(|e| e.to_string())?;
        cleanup(&root);
        Ok(output)
    }
}
fn cleanup(root: &Path) {
    let _ = fs::remove_file(root.join("input.bin"));
    let _ = fs::remove_file(root.join("candidate.bin"));
    let _ = fs::remove_dir(root);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EnvelopeAction {
    Continue,
    CheckpointAndReduce,
    Stop,
}
#[derive(Clone, Debug)]
pub struct EnvelopeController {
    active: sc_types::ResourceEnvelope,
    tightened_at_ms: Option<u64>,
}
impl EnvelopeController {
    pub fn new(active: sc_types::ResourceEnvelope) -> Self {
        Self {
            active,
            tightened_at_ms: None,
        }
    }
    pub fn update(
        &mut self,
        next: sc_types::ResourceEnvelope,
        now_monotonic_ms: u64,
    ) -> EnvelopeAction {
        let tightened = next.max_power_mw < self.active.max_power_mw
            || next.storage_bytes < self.active.storage_bytes
            || next.compute_millis < self.active.compute_millis
            || (!next.link_authorized && self.active.link_authorized);
        self.active = next;
        if tightened {
            self.tightened_at_ms = Some(now_monotonic_ms);
            EnvelopeAction::CheckpointAndReduce
        } else {
            EnvelopeAction::Continue
        }
    }
    pub fn poll(&self, now_monotonic_ms: u64) -> EnvelopeAction {
        match self.tightened_at_ms {
            Some(at)
                if now_monotonic_ms
                    >= at.saturating_add(self.active.tighten_response_deadline_ms) =>
            {
                EnvelopeAction::Stop
            }
            Some(_) => EnvelopeAction::CheckpointAndReduce,
            None => EnvelopeAction::Continue,
        }
    }
    pub fn acknowledge_reduced(&mut self) {
        self.tightened_at_ms = None;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FaultInjection {
    CandidateBitFlip,
    Crash(CrashPoint),
}

#[derive(Clone, Debug)]
pub struct ExecuteOptions {
    pub attempt_id: String,
    pub generation: u64,
    pub key: u8,
    pub fault: Option<FaultInjection>,
    pub correlated_health_event: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TransactionOutcome {
    pub epoch: CertifiedEpoch,
    pub evidence: Evidence,
    pub output_manifest: ObjectManifest,
    pub transition_trace: Vec<AttemptState>,
}

#[derive(Debug)]
pub enum SupervisorError {
    InvalidCapsule(String),
    InputDigest,
    Worker(String),
    Arena(String),
    State(String),
    ValidationRejected(Box<Evidence>),
    Journal(String),
    Serialize(String),
}
impl fmt::Display for SupervisorError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}
impl Error for SupervisorError {}

pub struct Supervisor {
    journal: Journal,
    objects: ObjectStore,
    node_id: String,
}
impl Supervisor {
    pub fn open(
        root: impl AsRef<Path>,
        node_id: impl Into<String>,
    ) -> Result<Self, SupervisorError> {
        let root = root.as_ref();
        Ok(Self {
            journal: Journal::open(root.join("journal"))
                .map_err(|e| SupervisorError::Journal(e.to_string()))?,
            objects: ObjectStore::open(root.join("store"))
                .map_err(|e| SupervisorError::Journal(e.to_string()))?,
            node_id: node_id.into(),
        })
    }

    pub fn execute<W: Worker>(
        &self,
        capsule: &ComputeCapsule,
        worker: &W,
        options: ExecuteOptions,
    ) -> Result<TransactionOutcome, SupervisorError> {
        let ExecuteOptions {
            attempt_id,
            generation,
            key,
            fault,
            correlated_health_event,
        } = options;
        capsule
            .validate()
            .map_err(|e| SupervisorError::InvalidCapsule(e.into()))?;
        self.journal
            .issue_lease(&capsule.capsule_id, generation)
            .map_err(|e| SupervisorError::Journal(e.to_string()))?;
        let input = self
            .objects
            .read(&capsule.input_manifest)
            .map_err(|_| SupervisorError::InputDigest)?;
        let recovered = self
            .journal
            .recover()
            .map_err(|e| SupervisorError::Journal(e.to_string()))?;
        let parent = match &recovered {
            Some(epoch)
                if epoch.attempt_id == attempt_id && epoch.lease_generation == generation =>
            {
                epoch.parent_epoch_id.clone()
            }
            Some(epoch) => Some(epoch.epoch_id.clone()),
            None => None,
        };
        let mut machine = Machine::declared(generation);
        let mut trace = vec![machine.state];
        advance(&mut machine, generation, Transition::Lease, &mut trace)?;
        advance(
            &mut machine,
            generation,
            Transition::StartExecution,
            &mut trace,
        )?;
        let bytes = worker
            .execute(&input, key)
            .map_err(SupervisorError::Worker)?;
        if bytes.len() as u64 > capsule.resource_envelope.storage_bytes {
            return Err(SupervisorError::Worker(
                "resource envelope storage limit".into(),
            ));
        }
        let mut arena = CandidateArena::allocate(
            format!("arena-{attempt_id}-{generation}"),
            &attempt_id,
            generation,
            parent.clone(),
            capsule.resource_envelope.storage_bytes as usize,
        );
        arena
            .write(generation, &bytes)
            .map_err(|e| SupervisorError::Arena(e.to_string()))?;
        let header = arena
            .seal(generation)
            .map_err(|e| SupervisorError::Arena(e.to_string()))?;
        advance(
            &mut machine,
            generation,
            Transition::SealCandidate,
            &mut trace,
        )?;
        if fault == Some(FaultInjection::CandidateBitFlip) {
            arena
                .inject_bit_flip_for_test(0)
                .map_err(|e| SupervisorError::Arena(e.to_string()))?;
        }
        let output = arena
            .sealed_bytes()
            .map_err(|e| SupervisorError::Arena(e.to_string()))?;
        let candidate = CandidateResult {
            schema_version: SCHEMA_VERSION,
            candidate_id: format!("candidate-{attempt_id}-{generation}"),
            attempt_id: attempt_id.clone(),
            lease_generation: generation,
            parent_epoch_id: parent.clone(),
            input_digest: Digest::sha256(&input),
            output_digest: header.payload_digest,
            output_len: header.payload_len,
            worker_binary_digest: capsule.worker_binary_digest.clone(),
            sealed: true,
        };
        let mut evidence = validate_replay(capsule, &candidate, &input, output, key);
        evidence.checks.push(sc_types::ValidationCheck {
            name: "health_correlation".into(),
            passed: !correlated_health_event,
            detail: "candidate is not correlated with a platform/EDAC health event".into(),
        });
        evidence.passed = evidence.checks.iter().all(|check| check.passed);
        if !evidence.passed {
            advance(&mut machine, generation, Transition::Quarantine, &mut trace)?;
            return Err(SupervisorError::ValidationRejected(Box::new(evidence)));
        }
        advance(&mut machine, generation, Transition::Certify, &mut trace)?;
        let manifest = self
            .objects
            .put(output, &attempt_id, generation, None)
            .map_err(|e| SupervisorError::Journal(e.to_string()))?;
        let evidence_bytes =
            serde_json::to_vec(&evidence).map_err(|e| SupervisorError::Serialize(e.to_string()))?;
        let epoch = CertifiedEpoch {
            schema_version: SCHEMA_VERSION,
            epoch_id: format!("epoch-{attempt_id}-{generation}"),
            parent_epoch_id: parent,
            state_root: manifest.content_digest.clone(),
            attempt_id,
            lease_generation: generation,
            evidence_digest: Digest::sha256(&evidence_bytes),
            policy_satisfaction: format!("DeterministicReplay/{}", evidence.validator_version),
        };
        let crash = match fault {
            Some(FaultInjection::Crash(p)) => Some(p),
            _ => None,
        };
        self.journal
            .commit(&epoch, generation, crash)
            .map_err(|e| SupervisorError::Journal(e.to_string()))?;
        Ok(TransactionOutcome {
            epoch,
            evidence,
            output_manifest: manifest,
            transition_trace: trace,
        })
    }
    pub fn recover(&self) -> Result<Option<CertifiedEpoch>, SupervisorError> {
        self.journal
            .recover()
            .map_err(|e| SupervisorError::Journal(e.to_string()))
    }
    pub fn issue_lease(&self, capsule_id: &str, generation: u64) -> Result<(), SupervisorError> {
        self.journal
            .issue_lease(capsule_id, generation)
            .map_err(|e| SupervisorError::Journal(e.to_string()))
    }
    pub fn ingest_authoritative_input(
        &self,
        capsule: &ComputeCapsule,
        bytes: &[u8],
    ) -> Result<ObjectManifest, SupervisorError> {
        if !capsule.input_manifest.verify(bytes) {
            return Err(SupervisorError::InputDigest);
        }
        self.objects
            .put(bytes, &format!("input-{}", capsule.capsule_id), 0, None)
            .map_err(|e| SupervisorError::Journal(e.to_string()))
    }
    pub fn node_id(&self) -> &str {
        &self.node_id
    }
}
fn advance(
    machine: &mut Machine,
    generation: u64,
    t: Transition,
    trace: &mut Vec<AttemptState>,
) -> Result<(), SupervisorError> {
    let s = machine
        .apply(generation, t)
        .map_err(|e| SupervisorError::State(e.to_string()))?;
    trace.push(s);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use sc_types::{DeterminismProfile, ResourceEnvelope, SurvivabilityClass, ValidationPolicy};
    use sc_validator::VALIDATOR_VERSION;
    use std::{
        fs,
        path::PathBuf,
        sync::atomic::{AtomicU64, Ordering},
    };
    static NEXT_TEMP: AtomicU64 = AtomicU64::new(1);
    fn temp() -> PathBuf {
        let p = std::env::temp_dir().join(format!(
            "sc-supervisor-{}-{}",
            std::process::id(),
            NEXT_TEMP.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&p).unwrap();
        p
    }
    fn capsule(input: &[u8]) -> ComputeCapsule {
        ComputeCapsule {
            schema_version: SCHEMA_VERSION,
            capsule_id: "capsule-xor".into(),
            workload_id: "xor".into(),
            workload_version: "1".into(),
            input_manifest: Digest::sha256(input),
            worker_binary_digest: Digest::sha256(b"reference-worker/v1"),
            validation_policy: ValidationPolicy::DeterministicReplay {
                validator_version: VALIDATOR_VERSION.into(),
            },
            resource_envelope: ResourceEnvelope {
                schema_version: SCHEMA_VERSION,
                envelope_id: "env".into(),
                max_power_mw: 1000,
                thermal_margin_millic: 10000,
                storage_bytes: 1024,
                compute_millis: 1000,
                link_authorized: false,
                tighten_response_deadline_ms: 100,
            },
            deadline_mission_ms: None,
            survivability_class: SurvivabilityClass::SingleEpochRpo,
            determinism_profile: DeterminismProfile::Deterministic,
            input_schema: "bytes/v1".into(),
            output_schema: "bytes/v1".into(),
        }
    }
    #[test]
    fn tightened_platform_envelope_forces_stop_at_deadline() {
        let mut controller = EnvelopeController::new(capsule(b"x").resource_envelope);
        let mut tightened = capsule(b"x").resource_envelope;
        tightened.max_power_mw = 10;
        tightened.tighten_response_deadline_ms = 5;
        assert_eq!(
            controller.update(tightened, 100),
            EnvelopeAction::CheckpointAndReduce
        );
        assert_eq!(controller.poll(104), EnvelopeAction::CheckpointAndReduce);
        assert_eq!(controller.poll(105), EnvelopeAction::Stop);
    }
    #[test]
    fn end_to_end_certifies_and_recovers() {
        let root = temp();
        let s = Supervisor::open(&root, "node-a").unwrap();
        s.ingest_authoritative_input(&capsule(b"payload"), b"payload")
            .unwrap();
        let out = s
            .execute(
                &capsule(b"payload"),
                &ReferenceWorker,
                ExecuteOptions {
                    attempt_id: "a1".into(),
                    generation: 1,
                    key: 42,
                    fault: None,
                    correlated_health_event: false,
                },
            )
            .unwrap();
        assert_eq!(s.recover().unwrap(), Some(out.epoch));
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn duplicate_full_transaction_is_idempotent() {
        let root = temp();
        let s = Supervisor::open(&root, "node-a").unwrap();
        let capsule = capsule(b"payload");
        s.ingest_authoritative_input(&capsule, b"payload").unwrap();
        let options = || ExecuteOptions {
            attempt_id: "same-attempt".into(),
            generation: 3,
            key: 42,
            fault: None,
            correlated_health_event: false,
        };
        let first = s.execute(&capsule, &ReferenceWorker, options()).unwrap();
        let second = s.execute(&capsule, &ReferenceWorker, options()).unwrap();
        assert_eq!(first.epoch, second.epoch);
        assert_eq!(s.recover().unwrap(), Some(first.epoch));
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn newer_persisted_lease_rejects_late_old_execution() {
        let root = temp();
        let s = Supervisor::open(&root, "node-a").unwrap();
        let capsule = capsule(b"payload");
        s.ingest_authoritative_input(&capsule, b"payload").unwrap();
        s.issue_lease(&capsule.capsule_id, 2).unwrap();
        let result = s.execute(
            &capsule,
            &ReferenceWorker,
            ExecuteOptions {
                attempt_id: "old".into(),
                generation: 1,
                key: 42,
                fault: None,
                correlated_health_event: false,
            },
        );
        assert!(
            matches!(result,Err(SupervisorError::Journal(message))if message.contains("StaleGeneration"))
        );
        assert_eq!(s.recover().unwrap(), None);
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn bit_flip_yields_zero_erroneous_certifications() {
        let root = temp();
        let s = Supervisor::open(&root, "node-a").unwrap();
        s.ingest_authoritative_input(&capsule(b"payload"), b"payload")
            .unwrap();
        assert!(matches!(
            s.execute(
                &capsule(b"payload"),
                &ReferenceWorker,
                ExecuteOptions {
                    attempt_id: "a1".into(),
                    generation: 1,
                    key: 42,
                    fault: Some(FaultInjection::CandidateBitFlip),
                    correlated_health_event: false,
                }
            ),
            Err(SupervisorError::ValidationRejected(_))
        ));
        assert_eq!(s.recover().unwrap(), None);
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn correlated_health_event_quarantines_even_correct_output() {
        let root = temp();
        let s = Supervisor::open(&root, "node-a").unwrap();
        let capsule = capsule(b"payload");
        s.ingest_authoritative_input(&capsule, b"payload").unwrap();
        let result = s.execute(
            &capsule,
            &ReferenceWorker,
            ExecuteOptions {
                attempt_id: "health".into(),
                generation: 1,
                key: 42,
                fault: None,
                correlated_health_event: true,
            },
        );
        assert!(matches!(result, Err(SupervisorError::ValidationRejected(e)) if !e.passed));
        assert_eq!(s.recover().unwrap(), None);
        fs::remove_dir_all(root).unwrap();
    }
}
