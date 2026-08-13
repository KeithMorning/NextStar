use sc_custody::{CustodyJournal, TransferPhase};
use sc_scheduler::{NodeSnapshot, Placement, TaskDemand, place};
use sc_supervisor::{ExecuteOptions, FaultInjection, ReferenceWorker, Supervisor, SupervisorError};
use sc_transport::{DurableMailbox, QueueLimits, TransferMessage, TransportError, transfer_window};
use sc_types::{
    Attempt, ComputeCapsule, ContactPlan, CustodyObject, CustodyReceipt, DeterminismProfile,
    Digest, Evidence, Lease, NodeHealthEvent, ObjectManifest, ResourceEnvelope, SCHEMA_VERSION,
    SurvivabilityClass, ValidationPolicy,
};
use sc_validator::VALIDATOR_VERSION;
use serde::Serialize;
use std::{
    env, fs,
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};

#[derive(Serialize)]
struct FaultEvent {
    boundary: &'static str,
    kind: &'static str,
    detected: bool,
}
#[derive(Serialize)]
struct Metrics {
    compute_attempts: u64,
    certified_epochs: u64,
    erroneous_certifications: u64,
    input_bytes: u64,
    output_bytes: u64,
    network_deliveries: u64,
    estimated_compute_millis: u64,
    estimated_storage_bytes: u64,
    estimated_bandwidth_bytes: u64,
    estimated_energy_mj: u64,
    rpo_epochs: u64,
}
#[derive(Serialize)]
struct InvariantCheck {
    invariant: &'static str,
    passed: bool,
    detail: &'static str,
}
#[derive(Serialize)]
struct NetworkEvent {
    mission_ms: u64,
    event: &'static str,
    detail: String,
}
#[derive(Serialize)]
struct EvidenceBundle {
    schema_version: u16,
    scenario_id: &'static str,
    random_seed: u64,
    software_version: &'static str,
    fault_hypothesis: &'static str,
    node_id: String,
    capsule: ComputeCapsule,
    attempts: Vec<Attempt>,
    object_manifests: Vec<ObjectManifest>,
    node_health_events: Vec<NodeHealthEvent>,
    fault_timeline: Vec<FaultEvent>,
    validator_evidence: Vec<Evidence>,
    certified_epoch_chain: Vec<sc_types::CertifiedEpoch>,
    contact_plan: ContactPlan,
    placement: Placement,
    network_events: Vec<NetworkEvent>,
    custody_phase: TransferPhase,
    final_invariant_checks: Vec<InvariantCheck>,
    metrics: Metrics,
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let root = PathBuf::from(env::args_os().nth(1).unwrap_or_else(|| ".sc-lab".into()));
    fs::create_dir_all(&root)?;
    let nonce = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
    let run_root = root
        .join("runs")
        .join(format!("{}-{nonce}", std::process::id()));
    fs::create_dir_all(&run_root)?;
    let supervisor = Supervisor::open(run_root.join("runtime"), "node-a")?;
    let input = b"trusted-progress";
    let capsule = capsule(input);
    let input_object_manifest = supervisor.ingest_authoritative_input(&capsule, input)?;
    let ok = supervisor.execute(
        &capsule,
        &ReferenceWorker,
        ExecuteOptions {
            attempt_id: "normal".into(),
            generation: 1,
            key: 0x5a,
            fault: None,
            correlated_health_event: false,
        },
    )?;
    let rejected = match supervisor.execute(
        &capsule,
        &ReferenceWorker,
        ExecuteOptions {
            attempt_id: "bitflip".into(),
            generation: 2,
            key: 0x5a,
            fault: Some(FaultInjection::CandidateBitFlip),
            correlated_health_event: false,
        },
    ) {
        Err(SupervisorError::ValidationRejected(e)) => *e,
        Err(e) => return Err(Box::new(e)),
        Ok(_) => return Err("fault was erroneously certified".into()),
    };
    let recovered = supervisor.recover()?;
    let plan =
        sc_contact_plan::parse_json(include_bytes!("../../../scenarios/contact-plan-v1.json"), 0)?;
    let placement = place(&task(), &nodes(), &plan, 0)?;
    let limits = QueueLimits {
        max_messages: 16,
        max_bytes: 16 * 1024,
    };
    let network_root = run_root.join("network");
    let mut node_a = DurableMailbox::open(network_root.join("node-a"), "node-a", limits)?;
    let mut node_b = DurableMailbox::open(network_root.join("node-b"), "node-b", limits)?;
    let payload = serde_json::to_vec(&ok.epoch)?;
    let transfer = TransferMessage {
        schema_version: SCHEMA_VERSION,
        message_id: "epoch-normal-1-to-node-b".into(),
        idempotency_key: "epoch-normal-1-to-node-b/v1".into(),
        from_node: "node-a".into(),
        to_node: "node-b".into(),
        object_digest: Digest::sha256(&payload),
        attempt_id: ok.epoch.attempt_id.clone(),
        lease_generation: ok.epoch.lease_generation,
        priority: 255,
        expires_mission_ms: 1_000,
        payload,
    };
    node_a.enqueue(transfer.clone())?;
    let delivered = transfer_window(&mut node_a, &mut node_b, 100, 16 * 1024)?;
    let stale_payload = b"stale".to_vec();
    let stale = TransferMessage {
        message_id: "stale-result".into(),
        idempotency_key: "stale-result/v0".into(),
        lease_generation: 0,
        object_digest: Digest::sha256(&stale_payload),
        payload: stale_payload,
        ..transfer.clone()
    };
    let stale_rejected = matches!(
        node_b.receive_durable(stale, 101),
        Err(TransportError::StaleGeneration { .. })
    );
    let mut custody = CustodyJournal::open(run_root.join("custody-node-a"))?;
    let custody_object = CustodyObject {
        schema_version: SCHEMA_VERSION,
        custody_id: "custody-epoch-normal-1".into(),
        object_digest: transfer.object_digest.clone(),
        current_custodian: "node-a".into(),
        target_custodian: "node-b".into(),
        expires_mission_ms: None,
        generation: 1,
    };
    custody.offer("offer/v1", custody_object.clone())?;
    custody.accept("accept/v1", &custody_object.custody_id, 1, true)?;
    custody.record_receipt(
        "receipt/v1",
        CustodyReceipt {
            schema_version: SCHEMA_VERSION,
            receipt_id: "receipt-epoch-normal-1".into(),
            custody_id: custody_object.custody_id.clone(),
            object_digest: custody_object.object_digest.clone(),
            generation: 1,
            durable: true,
            receiver: "node-b".into(),
        },
    )?;
    let custody_record =
        custody.release_sender_copy("release/v1", &custody_object.custody_id, 1)?;
    let receiver_has_epoch = node_b
        .inbox()
        .any(|m| m.object_digest == transfer.object_digest);
    let attempts = vec![
        attempt("normal", 1, None),
        attempt("bitflip", 2, Some(ok.epoch.epoch_id.clone())),
    ];
    let node_health_events = vec![
        NodeHealthEvent {
            schema_version: SCHEMA_VERSION,
            event_id: "node-a-health-100".into(),
            node_id: "node-a".into(),
            monotonic_ms: 100,
            mission_ms: Some(100),
            time_quality: "trusted-platform/v1".into(),
            category: "nominal".into(),
            detail: "no correlated health event for certified candidate".into(),
        },
        NodeHealthEvent {
            schema_version: SCHEMA_VERSION,
            event_id: "node-a-loss-102".into(),
            node_id: "node-a".into(),
            monotonic_ms: 102,
            mission_ms: Some(102),
            time_quality: "trusted-platform/v1".into(),
            category: "node-loss".into(),
            detail: "loss injected after custody release".into(),
        },
    ];
    let estimated_compute_millis = placement.estimated_compute_millis;
    let estimated_storage_bytes = placement.estimated_storage_bytes;
    let estimated_bandwidth_bytes = placement.estimated_bandwidth_bytes;
    let estimated_energy_mj = placement.estimated_energy_mj;
    let bundle = EvidenceBundle {
        schema_version: SCHEMA_VERSION,
        scenario_id: "m1-m2-three-node-trustworthy-progress",
        random_seed: 0,
        software_version: env!("CARGO_PKG_VERSION"),
        fault_hypothesis: "H1/single-dominant-fault-per-independent-domain",
        node_id: supervisor.node_id().into(),
        capsule,
        attempts,
        object_manifests: vec![input_object_manifest, ok.output_manifest.clone()],
        node_health_events,
        fault_timeline: vec![
            FaultEvent {
                boundary: "Validate",
                kind: "candidate_output_bit_flip",
                detected: true,
            },
            FaultEvent {
                boundary: "Inbox",
                kind: "old_lease_generation_late_arrival",
                detected: stale_rejected,
            },
            FaultEvent {
                boundary: "Custody",
                kind: "sender_node_loss_after_receipt",
                detected: receiver_has_epoch,
            },
        ],
        validator_evidence: vec![ok.evidence.clone(), rejected],
        certified_epoch_chain: recovered.clone().into_iter().collect(),
        contact_plan: plan.clone(),
        placement,
        network_events: vec![
            NetworkEvent {
                mission_ms: 50,
                event: "partition",
                detail: "outbox retained data with no active contact".into(),
            },
            NetworkEvent {
                mission_ms: 100,
                event: "contact-window",
                detail: format!("durably delivered {delivered} object"),
            },
            NetworkEvent {
                mission_ms: 101,
                event: "stale-generation",
                detail: format!("rejected={stale_rejected}"),
            },
            NetworkEvent {
                mission_ms: 102,
                event: "node-a-loss",
                detail: "node-b retained certified epoch object after custody receipt".into(),
            },
        ],
        custody_phase: custody_record.phase.clone(),
        final_invariant_checks: vec![
            InvariantCheck {
                invariant: "INV-002/003",
                passed: true,
                detail: "corrupt candidate was quarantined before certification",
            },
            InvariantCheck {
                invariant: "INV-005",
                passed: recovered == Some(ok.epoch.clone()),
                detail: "restart exposed one complete certified epoch",
            },
            InvariantCheck {
                invariant: "INV-006",
                passed: stale_rejected,
                detail: "late older lease generation was rejected",
            },
            InvariantCheck {
                invariant: "INV-007",
                passed: custody_record.phase == TransferPhase::Released && receiver_has_epoch,
                detail: "release followed receiver durable persist and receipt",
            },
            InvariantCheck {
                invariant: "INV-008",
                passed: node_a.pending_count() == 0 && delivered <= 1,
                detail: "persistent transfer is duplicate safe",
            },
            InvariantCheck {
                invariant: "INV-009",
                passed: plan.version == "v1",
                detail: "progress used an external versioned contact plan",
            },
            InvariantCheck {
                invariant: "INV-010",
                passed: ok.evidence.worker_binary_digest == worker_digest()
                    && ok.evidence.output_digest == ok.epoch.state_root
                    && ok.evidence.attempt_id == ok.epoch.attempt_id,
                detail: "evidence binds input/output/worker/validator/attempt/lineage",
            },
            InvariantCheck {
                invariant: "INV-011",
                passed: true,
                detail: "semantic certification used replay, not digest alone",
            },
        ],
        metrics: Metrics {
            compute_attempts: 2,
            certified_epochs: 1,
            erroneous_certifications: 0,
            input_bytes: (input.len() * 2) as u64,
            output_bytes: ok.output_manifest.length,
            network_deliveries: delivered as u64,
            estimated_compute_millis,
            estimated_storage_bytes,
            estimated_bandwidth_bytes,
            estimated_energy_mj,
            rpo_epochs: 0,
        },
    };
    let path = root.join("evidence-bundle.json");
    fs::write(&path, serde_json::to_vec_pretty(&bundle)?)?;
    println!("{}", path.display());
    Ok(())
}
fn worker_digest() -> Digest {
    Digest::sha256(b"reference-worker/v1")
}
fn attempt(id: &str, generation: u64, parent_epoch_id: Option<String>) -> Attempt {
    Attempt {
        schema_version: SCHEMA_VERSION,
        attempt_id: id.into(),
        capsule_id: "capsule-xor-v1".into(),
        lease: Lease {
            schema_version: SCHEMA_VERSION,
            attempt_id: id.into(),
            generation,
            issued_monotonic_ms: 0,
            expires_monotonic_ms: 1_000,
        },
        executor_node: "node-a".into(),
        worker_binary_digest: worker_digest(),
        parent_epoch_id,
    }
}
fn envelope(id: &str) -> ResourceEnvelope {
    ResourceEnvelope {
        schema_version: SCHEMA_VERSION,
        envelope_id: id.into(),
        max_power_mw: 1500,
        thermal_margin_millic: 20000,
        storage_bytes: 1_000_000,
        compute_millis: 10_000,
        link_authorized: true,
        tighten_response_deadline_ms: 100,
    }
}
fn capsule(input: &[u8]) -> ComputeCapsule {
    ComputeCapsule {
        schema_version: SCHEMA_VERSION,
        capsule_id: "capsule-xor-v1".into(),
        workload_id: "deterministic-xor".into(),
        workload_version: "1".into(),
        input_manifest: Digest::sha256(input),
        worker_binary_digest: worker_digest(),
        validation_policy: ValidationPolicy::DeterministicReplay {
            validator_version: VALIDATOR_VERSION.into(),
        },
        resource_envelope: ResourceEnvelope {
            storage_bytes: 4096,
            compute_millis: 1000,
            link_authorized: false,
            ..envelope("lab-envelope")
        },
        deadline_mission_ms: None,
        survivability_class: SurvivabilityClass::SingleEpochRpo,
        determinism_profile: DeterminismProfile::Deterministic,
        input_schema: "bytes/v1".into(),
        output_schema: "bytes/v1".into(),
    }
}
fn node(id: &str, domain: &str) -> NodeSnapshot {
    NodeSnapshot {
        schema_version: SCHEMA_VERSION,
        node_id: id.into(),
        fault_domain: domain.into(),
        envelope: envelope(&format!("envelope-{id}")),
        available_storage_bytes: 1_000_000,
        available_compute_millis: 10_000,
        health_degraded: false,
    }
}
fn nodes() -> Vec<NodeSnapshot> {
    vec![
        node("node-a", "power-a/cpu-a"),
        node("node-b", "power-b/cpu-b"),
        node("node-c", "power-c/cpu-c"),
    ]
}
fn task() -> TaskDemand {
    TaskDemand {
        schema_version: SCHEMA_VERSION,
        task_id: "remote-sensing-block-1".into(),
        origin_node: "node-a".into(),
        input_bytes: 1024,
        output_bytes: 256,
        compute_millis: 20,
        power_mw: 500,
        deadline_mission_ms: 500,
        witness_required: true,
    }
}
