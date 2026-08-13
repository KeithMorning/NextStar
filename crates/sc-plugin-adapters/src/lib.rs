use sc_contact_plan::validate as validate_contact_plan;
use sc_plugin_api::{Capability, PLUGIN_PROTOCOL_VERSION, PluginKind, PluginRequest};
use sc_plugin_host::{InstalledPlugin, invoke};
use sc_scheduler::{NodeSnapshot, Placement, TaskDemand, validate_placement};
use sc_supervisor::Worker;
use sc_types::{ContactPlan, Digest, Evidence, NodeHealthEvent, ResourceEnvelope, SCHEMA_VERSION};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    error::Error,
    fmt,
    sync::atomic::{AtomicU64, Ordering},
};
static NEXT_REQUEST: AtomicU64 = AtomicU64::new(1);

#[derive(Debug)]
pub enum AdapterError {
    WrongKind,
    MissingCapability,
    Invocation(String),
    InvalidPayload(String),
    InvalidSchema,
    Plan(String),
}
impl fmt::Display for AdapterError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}
impl Error for AdapterError {}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkerProfile {
    Normal,
    BitFlip,
    Crash,
    Hang,
}
pub struct PluginWorker {
    plugin: InstalledPlugin,
}
impl PluginWorker {
    pub fn new(plugin: InstalledPlugin) -> Result<Self, AdapterError> {
        require(
            &plugin,
            PluginKind::Worker,
            &[Capability::ReadInput, Capability::WriteCandidate],
        )?;
        Ok(Self { plugin })
    }
    pub fn execute_profile(
        &self,
        input: &[u8],
        key: u8,
        profile: WorkerProfile,
    ) -> Result<Vec<u8>, AdapterError> {
        let response = invoke(
            &self.plugin,
            &request(
                &self.plugin,
                "worker.execute",
                json!({"input":input,"key":key,"profile":profile}),
            ),
        )
        .map_err(|e| AdapterError::Invocation(e.to_string()))?;
        if !response.success {
            return Err(AdapterError::Invocation(response.error.unwrap_or_default()));
        }
        serde_json::from_value(
            response.payload.get("output").cloned().ok_or_else(|| {
                AdapterError::InvalidPayload("worker response missing output".into())
            })?,
        )
        .map_err(|e| AdapterError::InvalidPayload(e.to_string()))
    }
}
impl Worker for PluginWorker {
    fn execute(&self, input: &[u8], key: u8) -> Result<Vec<u8>, String> {
        self.execute_profile(input, key, WorkerProfile::Normal)
            .map_err(|e| e.to_string())
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ContactPlanProfile {
    Normal,
    Expired,
    LowCapacity,
    WindowEnded,
}
pub struct ContactPlanPlugin {
    plugin: InstalledPlugin,
}
impl ContactPlanPlugin {
    pub fn new(plugin: InstalledPlugin) -> Result<Self, AdapterError> {
        require(
            &plugin,
            PluginKind::ContactPlanProvider,
            &[Capability::EmitContactPlan],
        )?;
        Ok(Self { plugin })
    }
    pub fn fetch(&self, now_mission_ms: u64) -> Result<ContactPlan, AdapterError> {
        self.fetch_profile(now_mission_ms, ContactPlanProfile::Normal)
    }
    pub fn fetch_profile(
        &self,
        now_mission_ms: u64,
        profile: ContactPlanProfile,
    ) -> Result<ContactPlan, AdapterError> {
        let response = invoke(
            &self.plugin,
            &request(
                &self.plugin,
                "contact_plan.get",
                json!({"now_mission_ms":now_mission_ms,"profile":profile}),
            ),
        )
        .map_err(|e| AdapterError::Invocation(e.to_string()))?;
        if !response.success {
            return Err(AdapterError::Invocation(response.error.unwrap_or_default()));
        }
        let plan: ContactPlan = serde_json::from_value(response.payload)
            .map_err(|e| AdapterError::InvalidPayload(e.to_string()))?;
        validate_contact_plan(&plan, now_mission_ms)
            .map_err(|e| AdapterError::Plan(e.to_string()))?;
        Ok(plan)
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlatformProfile {
    Nominal,
    Tightened,
    EmergencyStop,
    CorrelatedHealth,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PlatformSnapshot {
    pub schema_version: u16,
    pub envelope: ResourceEnvelope,
    pub health_events: Vec<NodeHealthEvent>,
    pub emergency_stop: bool,
    pub time_quality: String,
}
pub struct PlatformPlugin {
    plugin: InstalledPlugin,
}
impl PlatformPlugin {
    pub fn new(plugin: InstalledPlugin) -> Result<Self, AdapterError> {
        require(
            &plugin,
            PluginKind::Platform,
            &[
                Capability::EmitResourceEnvelope,
                Capability::EmitHealthEvent,
                Capability::EmitTimeQuality,
            ],
        )?;
        Ok(Self { plugin })
    }
    pub fn snapshot(&self, monotonic_ms: u64) -> Result<PlatformSnapshot, AdapterError> {
        self.snapshot_profile(monotonic_ms, PlatformProfile::Nominal)
    }
    pub fn snapshot_profile(
        &self,
        monotonic_ms: u64,
        profile: PlatformProfile,
    ) -> Result<PlatformSnapshot, AdapterError> {
        let response = invoke(
            &self.plugin,
            &request(
                &self.plugin,
                "platform.snapshot",
                json!({"monotonic_ms":monotonic_ms,"profile":profile}),
            ),
        )
        .map_err(|e| AdapterError::Invocation(e.to_string()))?;
        if !response.success {
            return Err(AdapterError::Invocation(response.error.unwrap_or_default()));
        }
        let snapshot: PlatformSnapshot = serde_json::from_value(response.payload)
            .map_err(|e| AdapterError::InvalidPayload(e.to_string()))?;
        if snapshot.schema_version != SCHEMA_VERSION
            || snapshot.envelope.schema_version != SCHEMA_VERSION
            || snapshot
                .health_events
                .iter()
                .any(|event| event.schema_version != SCHEMA_VERSION)
        {
            return Err(AdapterError::InvalidSchema);
        }
        Ok(snapshot)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ValidatorInvocation {
    pub capsule_id: String,
    pub attempt_id: String,
    pub lease_generation: u64,
    pub parent_epoch_id: Option<String>,
    pub input: Vec<u8>,
    pub output: Vec<u8>,
    pub key: u8,
    pub worker_binary_digest: Digest,
}
pub struct ValidatorPlugin {
    plugin: InstalledPlugin,
}
impl ValidatorPlugin {
    pub fn new(plugin: InstalledPlugin) -> Result<Self, AdapterError> {
        require(
            &plugin,
            PluginKind::Validator,
            &[
                Capability::ReadInput,
                Capability::ReadCandidate,
                Capability::EmitEvidence,
            ],
        )?;
        Ok(Self { plugin })
    }
    pub fn validate(&self, invocation: &ValidatorInvocation) -> Result<Evidence, AdapterError> {
        let response = invoke(
            &self.plugin,
            &request(
                &self.plugin,
                "validator.validate",
                serde_json::to_value(invocation)
                    .map_err(|e| AdapterError::InvalidPayload(e.to_string()))?,
            ),
        )
        .map_err(|e| AdapterError::Invocation(e.to_string()))?;
        if !response.success {
            return Err(AdapterError::Invocation(response.error.unwrap_or_default()));
        }
        let evidence: Evidence = serde_json::from_value(response.payload)
            .map_err(|e| AdapterError::InvalidPayload(e.to_string()))?;
        if evidence.schema_version != SCHEMA_VERSION
            || evidence.capsule_id != invocation.capsule_id
            || evidence.attempt_id != invocation.attempt_id
            || evidence.lease_generation != invocation.lease_generation
            || evidence.parent_epoch_id != invocation.parent_epoch_id
            || evidence.input_digest != Digest::sha256(&invocation.input)
            || evidence.output_digest != Digest::sha256(&invocation.output)
            || evidence.worker_binary_digest != invocation.worker_binary_digest
            || evidence.passed != evidence.checks.iter().all(|check| check.passed)
        {
            return Err(AdapterError::InvalidPayload(
                "validator evidence binding mismatch".into(),
            ));
        }
        Ok(evidence)
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum TransportProfile {
    Deliver,
    Drop,
    Duplicate,
    Hold,
    Reverse,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct TransportDecision {
    pub ordered_message_ids: Vec<String>,
    pub dropped_message_ids: Vec<String>,
    pub hold: bool,
    pub reason: String,
}
pub struct TransportPlugin {
    plugin: InstalledPlugin,
}
impl TransportPlugin {
    pub fn new(plugin: InstalledPlugin) -> Result<Self, AdapterError> {
        require(
            &plugin,
            PluginKind::Transport,
            &[Capability::ReadOutbox, Capability::WriteInbox],
        )?;
        Ok(Self { plugin })
    }
    pub fn decide(
        &self,
        message_ids: &[String],
        profile: TransportProfile,
    ) -> Result<TransportDecision, AdapterError> {
        let response = invoke(
            &self.plugin,
            &request(
                &self.plugin,
                "transport.decide",
                json!({"message_ids":message_ids,"profile":profile}),
            ),
        )
        .map_err(|e| AdapterError::Invocation(e.to_string()))?;
        if !response.success {
            return Err(AdapterError::Invocation(response.error.unwrap_or_default()));
        }
        let decision: TransportDecision = serde_json::from_value(response.payload)
            .map_err(|e| AdapterError::InvalidPayload(e.to_string()))?;
        if decision.ordered_message_ids.len() > message_ids.len().saturating_mul(2)
            || decision
                .ordered_message_ids
                .iter()
                .chain(&decision.dropped_message_ids)
                .any(|id| !message_ids.contains(id))
        {
            return Err(AdapterError::InvalidPayload(
                "transport decision references unknown or excessive messages".into(),
            ));
        }
        Ok(decision)
    }
}

pub struct SchedulerPlugin {
    plugin: InstalledPlugin,
}
impl SchedulerPlugin {
    pub fn new(plugin: InstalledPlugin) -> Result<Self, AdapterError> {
        require(
            &plugin,
            PluginKind::SchedulerPolicy,
            &[Capability::ReadPlanningSnapshot, Capability::EmitPlacement],
        )?;
        Ok(Self { plugin })
    }
    pub fn propose(
        &self,
        task: &TaskDemand,
        nodes: &[NodeSnapshot],
        plan: &ContactPlan,
        now: u64,
    ) -> Result<Placement, AdapterError> {
        let response = invoke(
            &self.plugin,
            &request(
                &self.plugin,
                "scheduler.place",
                json!({"task":task,"nodes":nodes,"plan":plan,"now":now}),
            ),
        )
        .map_err(|e| AdapterError::Invocation(e.to_string()))?;
        if !response.success {
            return Err(AdapterError::Invocation(response.error.unwrap_or_default()));
        }
        let placement: Placement = serde_json::from_value(response.payload)
            .map_err(|e| AdapterError::InvalidPayload(e.to_string()))?;
        validate_placement(task, nodes, plan, now, &placement)
            .map_err(|e| AdapterError::InvalidPayload(e.to_string()))?;
        Ok(placement)
    }
}

fn require(
    plugin: &InstalledPlugin,
    kind: PluginKind,
    capabilities: &[Capability],
) -> Result<(), AdapterError> {
    if plugin.manifest.kind != kind {
        return Err(AdapterError::WrongKind);
    }
    if capabilities
        .iter()
        .any(|c| !plugin.manifest.capabilities.contains(c))
    {
        return Err(AdapterError::MissingCapability);
    }
    Ok(())
}
fn request(plugin: &InstalledPlugin, operation: &str, payload: serde_json::Value) -> PluginRequest {
    PluginRequest {
        protocol_version: PLUGIN_PROTOCOL_VERSION,
        request_id: format!("adapter-{}", NEXT_REQUEST.fetch_add(1, Ordering::Relaxed)),
        plugin_id: plugin.manifest.plugin_id.clone(),
        operation: operation.into(),
        deadline_monotonic_ms: plugin.manifest.default_timeout_ms,
        payload,
    }
}
