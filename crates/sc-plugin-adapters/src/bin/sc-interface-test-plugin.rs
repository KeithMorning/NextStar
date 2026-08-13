use sc_plugin_adapters::{
    ContactPlanProfile, PlatformProfile, TransportDecision, TransportProfile, ValidatorInvocation,
    WorkerProfile,
};
use sc_plugin_api::{PLUGIN_PROTOCOL_VERSION, PluginRequest, PluginResponse};
use sc_scheduler::{NodeSnapshot, TaskDemand, place};
use sc_types::{
    ContactOpportunity, ContactPlan, Digest, Evidence, NodeHealthEvent, ResourceEnvelope,
    SCHEMA_VERSION, ValidationCheck,
};
use serde_json::{Value, json};
use std::io::{self, Read};

fn main() {
    let mut bytes = Vec::new();
    if io::stdin().read_to_end(&mut bytes).is_err() {
        std::process::exit(2)
    }
    let request: PluginRequest = match serde_json::from_slice(&bytes) {
        Ok(v) => v,
        Err(_) => std::process::exit(3),
    };
    let result = match request.operation.as_str() {
        "worker.execute" => worker(&request.payload),
        "validator.validate" => validator(&request.payload),
        "platform.snapshot" => platform(&request.payload),
        "contact_plan.get" => contact(&request.payload),
        "transport.decide" => transport(&request.payload),
        "scheduler.place" => scheduler(&request.payload),
        _ => Err("unsupported operation".into()),
    };
    match result {
        Ok(payload) => respond(request, true, payload, None),
        Err(error) => respond(request, false, Value::Null, Some(error)),
    }
}
fn respond(request: PluginRequest, success: bool, payload: Value, error: Option<String>) {
    println!(
        "{}",
        serde_json::to_string(&PluginResponse {
            protocol_version: PLUGIN_PROTOCOL_VERSION,
            request_id: request.request_id,
            plugin_id: request.plugin_id,
            success,
            payload,
            diagnostics: vec!["deterministic interface simulator".into()],
            error
        })
        .unwrap()
    )
}

fn worker(payload: &Value) -> Result<Value, String> {
    let input: Vec<u8> =
        serde_json::from_value(payload["input"].clone()).map_err(|e| e.to_string())?;
    let key: u8 = serde_json::from_value(payload["key"].clone()).map_err(|e| e.to_string())?;
    let profile: WorkerProfile = serde_json::from_value(
        payload
            .get("profile")
            .cloned()
            .unwrap_or_else(|| json!("normal")),
    )
    .map_err(|e| e.to_string())?;
    match profile {
        WorkerProfile::Crash => std::process::exit(40),
        WorkerProfile::Hang => std::thread::sleep(std::time::Duration::from_secs(60)),
        _ => {}
    }
    let mut output = input.into_iter().map(|b| b ^ key).collect::<Vec<_>>();
    if matches!(profile, WorkerProfile::BitFlip) && !output.is_empty() {
        output[0] ^= 1
    }
    Ok(json!({"output":output}))
}

fn validator(payload: &Value) -> Result<Value, String> {
    let invocation: ValidatorInvocation =
        serde_json::from_value(payload.clone()).map_err(|e| e.to_string())?;
    let replay = sc_validator::transform(&invocation.input, invocation.key);
    let passed = replay == invocation.output;
    let evidence = Evidence {
        schema_version: SCHEMA_VERSION,
        evidence_id: format!("plugin-evidence-{}", invocation.attempt_id),
        capsule_id: invocation.capsule_id,
        attempt_id: invocation.attempt_id,
        lease_generation: invocation.lease_generation,
        parent_epoch_id: invocation.parent_epoch_id,
        input_digest: Digest::sha256(&invocation.input),
        output_digest: Digest::sha256(&invocation.output),
        worker_binary_digest: invocation.worker_binary_digest,
        validator_version: "dev-independent-validator/1".into(),
        fault_hypothesis: "H1/development-plugin".into(),
        checks: vec![ValidationCheck {
            name: "deterministic_replay".into(),
            passed,
            detail: "plugin replay comparison".into(),
        }],
        passed,
    };
    serde_json::to_value(evidence).map_err(|e| e.to_string())
}

fn platform(payload: &Value) -> Result<Value, String> {
    let profile: PlatformProfile = serde_json::from_value(
        payload
            .get("profile")
            .cloned()
            .unwrap_or_else(|| json!("nominal")),
    )
    .map_err(|e| e.to_string())?;
    let mut envelope = envelope();
    let mut health_event = health("nominal", "development simulator");
    let mut emergency = false;
    match profile {
        PlatformProfile::Nominal => {}
        PlatformProfile::Tightened => {
            envelope.max_power_mw = 100;
            envelope.compute_millis = 100;
            envelope.link_authorized = false;
        }
        PlatformProfile::EmergencyStop => emergency = true,
        PlatformProfile::CorrelatedHealth => {
            health_event = health("edac-uncorrectable", "candidate-correlated memory event")
        }
    };
    Ok(
        json!({"schema_version":SCHEMA_VERSION,"envelope":envelope,"health_events":[health_event],"emergency_stop":emergency,"time_quality":"simulated/v1"}),
    )
}
fn envelope() -> ResourceEnvelope {
    ResourceEnvelope {
        schema_version: SCHEMA_VERSION,
        envelope_id: "sim-envelope".into(),
        max_power_mw: 1000,
        thermal_margin_millic: 10000,
        storage_bytes: 1_000_000,
        compute_millis: 10_000,
        link_authorized: true,
        tighten_response_deadline_ms: 100,
    }
}
fn health(category: &str, detail: &str) -> NodeHealthEvent {
    NodeHealthEvent {
        schema_version: SCHEMA_VERSION,
        event_id: "sim-health".into(),
        node_id: "sim-node".into(),
        monotonic_ms: 1,
        mission_ms: Some(1),
        time_quality: "simulated/v1".into(),
        category: category.into(),
        detail: detail.into(),
    }
}

fn contact(payload: &Value) -> Result<Value, String> {
    let profile: ContactPlanProfile = serde_json::from_value(
        payload
            .get("profile")
            .cloned()
            .unwrap_or_else(|| json!("normal")),
    )
    .map_err(|e| e.to_string())?;
    let mut plan = plan();
    match profile {
        ContactPlanProfile::Normal => {}
        ContactPlanProfile::Expired => plan.expires_mission_ms = 0,
        ContactPlanProfile::LowCapacity => plan.opportunities[0].expected_capacity_bytes = 1,
        ContactPlanProfile::WindowEnded => {
            plan.opportunities[0].starts_mission_ms = 0;
            plan.opportunities[0].ends_mission_ms = 1;
        }
    }
    serde_json::to_value(plan).map_err(|e| e.to_string())
}
fn plan() -> ContactPlan {
    ContactPlan {
        schema_version: SCHEMA_VERSION,
        plan_id: "sim-plan".into(),
        version: "v1".into(),
        expires_mission_ms: 10_000,
        opportunities: vec![ContactOpportunity {
            schema_version: SCHEMA_VERSION,
            contact_id: "sim-contact".into(),
            from_node: "a".into(),
            to_node: "b".into(),
            starts_mission_ms: 10,
            ends_mission_ms: 20,
            expected_capacity_bytes: 1024,
            energy_mj: 10,
            confidence: 1.0,
            plan_version: "v1".into(),
        }],
    }
}

fn transport(payload: &Value) -> Result<Value, String> {
    let ids: Vec<String> =
        serde_json::from_value(payload["message_ids"].clone()).map_err(|e| e.to_string())?;
    let profile: TransportProfile =
        serde_json::from_value(payload["profile"].clone()).map_err(|e| e.to_string())?;
    let decision = match profile {
        TransportProfile::Deliver => TransportDecision {
            ordered_message_ids: ids,
            dropped_message_ids: vec![],
            hold: false,
            reason: "deliver in order".into(),
        },
        TransportProfile::Drop => TransportDecision {
            ordered_message_ids: vec![],
            dropped_message_ids: ids,
            hold: false,
            reason: "injected drop".into(),
        },
        TransportProfile::Duplicate => TransportDecision {
            ordered_message_ids: ids.iter().chain(&ids).cloned().collect(),
            dropped_message_ids: vec![],
            hold: false,
            reason: "injected duplicate".into(),
        },
        TransportProfile::Hold => TransportDecision {
            ordered_message_ids: vec![],
            dropped_message_ids: vec![],
            hold: true,
            reason: "partition hold".into(),
        },
        TransportProfile::Reverse => TransportDecision {
            ordered_message_ids: ids.into_iter().rev().collect(),
            dropped_message_ids: vec![],
            hold: false,
            reason: "injected reorder".into(),
        },
    };
    serde_json::to_value(decision).map_err(|e| e.to_string())
}

fn scheduler(payload: &Value) -> Result<Value, String> {
    let task: TaskDemand =
        serde_json::from_value(payload["task"].clone()).map_err(|e| e.to_string())?;
    let nodes: Vec<NodeSnapshot> =
        serde_json::from_value(payload["nodes"].clone()).map_err(|e| e.to_string())?;
    let plan: ContactPlan =
        serde_json::from_value(payload["plan"].clone()).map_err(|e| e.to_string())?;
    let now: u64 = serde_json::from_value(payload["now"].clone()).map_err(|e| e.to_string())?;
    serde_json::to_value(place(&task, &nodes, &plan, now).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())
}
