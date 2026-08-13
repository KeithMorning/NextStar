use sc_plugin_adapters::{
    ContactPlanPlugin, ContactPlanProfile, PlatformPlugin, PlatformProfile, PluginWorker,
    SchedulerPlugin, TransportPlugin, TransportProfile, ValidatorInvocation, ValidatorPlugin,
    WorkerProfile,
};
use sc_plugin_api::PluginKind;
use sc_plugin_host::{install, pack_development};
use sc_scheduler::{NodeSnapshot, TaskDemand};
use sc_supervisor::Worker;
use sc_types::{Digest, ResourceEnvelope, SCHEMA_VERSION};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};
static NEXT: AtomicU64 = AtomicU64::new(1);
fn temp() -> PathBuf {
    let p = std::env::temp_dir().join(format!(
        "sc-adapters-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir_all(&p).unwrap();
    p
}
fn plugin(root: &Path, id: &str, kind: PluginKind) -> sc_plugin_host::InstalledPlugin {
    let package = root.join(format!("package-{id}"));
    let registry = root.join("registry");
    pack_development(
        env!("CARGO_BIN_EXE_sc-interface-test-plugin"),
        &package,
        id,
        "1",
        kind,
    )
    .unwrap();
    install(package, registry).unwrap()
}

#[test]
fn worker_profiles_produce_normal_and_corrupt_candidates() {
    let root = temp();
    let worker = PluginWorker::new(plugin(&root, "dev.worker", PluginKind::Worker)).unwrap();
    assert_eq!(worker.execute(b"abc", 42).unwrap(), b"KHI");
    let corrupt = worker
        .execute_profile(b"abc", 42, WorkerProfile::BitFlip)
        .unwrap();
    assert_ne!(corrupt, b"KHI");
    assert!(
        worker
            .execute_profile(b"abc", 42, WorkerProfile::Crash)
            .is_err()
    );
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn platform_and_contact_profiles_drive_degraded_paths() {
    let root = temp();
    let contact = ContactPlanPlugin::new(plugin(
        &root,
        "dev.contact",
        PluginKind::ContactPlanProvider,
    ))
    .unwrap();
    assert_eq!(contact.fetch(0).unwrap().version, "v1");
    assert!(
        contact
            .fetch_profile(1, ContactPlanProfile::Expired)
            .is_err()
    );
    let platform =
        PlatformPlugin::new(plugin(&root, "dev.platform", PluginKind::Platform)).unwrap();
    let tightened = platform
        .snapshot_profile(1, PlatformProfile::Tightened)
        .unwrap();
    assert_eq!(tightened.envelope.max_power_mw, 100);
    let emergency = platform
        .snapshot_profile(1, PlatformProfile::EmergencyStop)
        .unwrap();
    assert!(emergency.emergency_stop);
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn validator_and_transport_plugins_are_typed_and_bounded() {
    let root = temp();
    let validator =
        ValidatorPlugin::new(plugin(&root, "dev.validator", PluginKind::Validator)).unwrap();
    let input = b"abc".to_vec();
    let output = input.iter().map(|b| b ^ 42).collect();
    let invocation = ValidatorInvocation {
        capsule_id: "c".into(),
        attempt_id: "a".into(),
        lease_generation: 1,
        parent_epoch_id: None,
        input,
        output,
        key: 42,
        worker_binary_digest: Digest::sha256(b"worker"),
    };
    assert!(validator.validate(&invocation).unwrap().passed);
    let mut corrupt = invocation;
    corrupt.output[0] ^= 1;
    assert!(!validator.validate(&corrupt).unwrap().passed);
    let transport =
        TransportPlugin::new(plugin(&root, "dev.transport", PluginKind::Transport)).unwrap();
    let ids = vec!["m1".into(), "m2".into()];
    assert_eq!(
        transport
            .decide(&ids, TransportProfile::Duplicate)
            .unwrap()
            .ordered_message_ids
            .len(),
        4
    );
    assert_eq!(
        transport
            .decide(&ids, TransportProfile::Reverse)
            .unwrap()
            .ordered_message_ids,
        vec!["m2", "m1"]
    );
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn scheduler_plugin_proposal_is_revalidated_by_trusted_core() {
    let root = temp();
    let contact = ContactPlanPlugin::new(plugin(
        &root,
        "dev.contact2",
        PluginKind::ContactPlanProvider,
    ))
    .unwrap();
    let plan = contact.fetch(0).unwrap();
    let scheduler =
        SchedulerPlugin::new(plugin(&root, "dev.scheduler", PluginKind::SchedulerPolicy)).unwrap();
    let envelope = ResourceEnvelope {
        schema_version: SCHEMA_VERSION,
        envelope_id: "e".into(),
        max_power_mw: 1000,
        thermal_margin_millic: 1000,
        storage_bytes: 10000,
        compute_millis: 1000,
        link_authorized: true,
        tighten_response_deadline_ms: 10,
    };
    let nodes = vec![
        NodeSnapshot {
            schema_version: SCHEMA_VERSION,
            node_id: "a".into(),
            fault_domain: "d1".into(),
            envelope: envelope.clone(),
            available_storage_bytes: 10000,
            available_compute_millis: 1000,
            health_degraded: false,
        },
        NodeSnapshot {
            schema_version: SCHEMA_VERSION,
            node_id: "b".into(),
            fault_domain: "d2".into(),
            envelope,
            available_storage_bytes: 10000,
            available_compute_millis: 1000,
            health_degraded: false,
        },
    ];
    let task = TaskDemand {
        schema_version: SCHEMA_VERSION,
        task_id: "t".into(),
        origin_node: "a".into(),
        input_bytes: 100,
        output_bytes: 10,
        compute_millis: 10,
        power_mw: 100,
        deadline_mission_ms: 100,
        witness_required: true,
    };
    let placement = scheduler.propose(&task, &nodes, &plan, 0).unwrap();
    assert_eq!(placement.executor_node, "a");
    assert_eq!(placement.witness_node, Some("b".into()));
    fs::remove_dir_all(root).unwrap();
}
