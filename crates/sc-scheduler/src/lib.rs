use sc_contact_plan::{next_contact, validate as validate_contact_plan};
use sc_types::{ContactPlan, ResourceEnvelope, SCHEMA_VERSION};
use serde::{Deserialize, Serialize};
use std::{error::Error, fmt};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NodeSnapshot {
    pub schema_version: u16,
    pub node_id: String,
    pub fault_domain: String,
    pub envelope: ResourceEnvelope,
    pub available_storage_bytes: u64,
    pub available_compute_millis: u64,
    pub health_degraded: bool,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskDemand {
    pub schema_version: u16,
    pub task_id: String,
    pub origin_node: String,
    pub input_bytes: u64,
    pub output_bytes: u64,
    pub compute_millis: u64,
    pub power_mw: u64,
    pub deadline_mission_ms: u64,
    pub witness_required: bool,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Placement {
    pub task_id: String,
    pub executor_node: String,
    pub witness_node: Option<String>,
    pub input_contact_id: Option<String>,
    pub witness_contact_id: Option<String>,
    pub planned_start_mission_ms: u64,
    pub deadline_mission_ms: u64,
    pub contact_plan_version: String,
    pub estimated_compute_millis: u64,
    pub estimated_storage_bytes: u64,
    pub estimated_bandwidth_bytes: u64,
    pub estimated_energy_mj: u64,
    pub rationale: Vec<String>,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResourceAccounting {
    pub compute_millis: u64,
    pub storage_bytes: u64,
    pub bandwidth_bytes: u64,
    pub energy_mj: u64,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SchedulePlan {
    pub schema_version: u16,
    pub contact_plan_version: String,
    pub generated_mission_ms: u64,
    pub placements: Vec<Placement>,
    pub accounting: ResourceAccounting,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ScheduleError {
    InvalidSchema,
    ExpiredPlan(String),
    NoFeasibleExecutor,
    NoIndependentWitness,
    InvalidPlacement(String),
}

pub fn validate_placement(
    task: &TaskDemand,
    nodes: &[NodeSnapshot],
    plan: &ContactPlan,
    now: u64,
    placement: &Placement,
) -> Result<(), ScheduleError> {
    validate_contact_plan(plan, now).map_err(|e| ScheduleError::ExpiredPlan(e.to_string()))?;
    if placement.task_id != task.task_id
        || placement.contact_plan_version != plan.version
        || placement.deadline_mission_ms != task.deadline_mission_ms
        || placement.planned_start_mission_ms < now
        || placement
            .planned_start_mission_ms
            .saturating_add(task.compute_millis)
            > task.deadline_mission_ms
    {
        return Err(ScheduleError::InvalidPlacement(
            "identity, plan, start, or deadline".into(),
        ));
    }
    let executor = nodes
        .iter()
        .find(|n| n.node_id == placement.executor_node)
        .ok_or_else(|| ScheduleError::InvalidPlacement("executor missing".into()))?;
    validate_node(task, executor, true)?;
    validate_data_path(
        task,
        plan,
        now,
        &executor.node_id,
        placement.input_contact_id.as_deref(),
        placement.planned_start_mission_ms,
    )?;
    match (&placement.witness_node, task.witness_required) {
        (None, true) => {
            return Err(ScheduleError::InvalidPlacement(
                "required witness missing".into(),
            ));
        }
        (Some(_), false) => {
            return Err(ScheduleError::InvalidPlacement("undeclared witness".into()));
        }
        (Some(id), true) => {
            let witness = nodes
                .iter()
                .find(|n| &n.node_id == id)
                .ok_or_else(|| ScheduleError::InvalidPlacement("witness missing".into()))?;
            if witness.node_id == executor.node_id || witness.fault_domain == executor.fault_domain
            {
                return Err(ScheduleError::InvalidPlacement(
                    "witness is not independent".into(),
                ));
            }
            validate_node(task, witness, false)?;
            validate_data_path(
                task,
                plan,
                now,
                &witness.node_id,
                placement.witness_contact_id.as_deref(),
                task.deadline_mission_ms.saturating_sub(task.compute_millis),
            )?
        }
        (None, false) => {}
    }
    let factor = if placement.witness_node.is_some() {
        2
    } else {
        1
    };
    if placement.estimated_compute_millis < task.compute_millis.saturating_mul(factor)
        || placement.estimated_storage_bytes < task.input_bytes.saturating_add(task.output_bytes)
    {
        return Err(ScheduleError::InvalidPlacement(
            "resource estimates under-report demand".into(),
        ));
    }
    Ok(())
}
fn validate_node(
    task: &TaskDemand,
    node: &NodeSnapshot,
    executor: bool,
) -> Result<(), ScheduleError> {
    let storage = if executor {
        task.input_bytes.saturating_add(task.output_bytes)
    } else {
        task.output_bytes
    };
    if node.health_degraded
        || node.envelope.max_power_mw < task.power_mw
        || node.envelope.compute_millis < task.compute_millis
        || node.available_compute_millis < task.compute_millis
        || node.envelope.storage_bytes < storage
        || node.available_storage_bytes < storage
    {
        return Err(ScheduleError::InvalidPlacement(format!(
            "node {} violates health/resource envelope",
            node.node_id
        )));
    }
    Ok(())
}
fn validate_data_path(
    task: &TaskDemand,
    plan: &ContactPlan,
    now: u64,
    node_id: &str,
    contact_id: Option<&str>,
    start: u64,
) -> Result<(), ScheduleError> {
    if node_id == task.origin_node {
        return if contact_id.is_none() {
            Ok(())
        } else {
            Err(ScheduleError::InvalidPlacement(
                "local input declared a contact".into(),
            ))
        };
    }
    let id = contact_id
        .ok_or_else(|| ScheduleError::InvalidPlacement("remote input contact missing".into()))?;
    let contact = plan
        .opportunities
        .iter()
        .find(|c| {
            c.contact_id == id
                && c.from_node == task.origin_node
                && c.to_node == node_id
                && c.expected_capacity_bytes >= task.input_bytes
                && c.ends_mission_ms > now
        })
        .ok_or_else(|| ScheduleError::InvalidPlacement("contact is not feasible".into()))?;
    if contact.starts_mission_ms.max(now) > start {
        return Err(ScheduleError::InvalidPlacement(
            "contact occurs after planned start".into(),
        ));
    }
    Ok(())
}
impl fmt::Display for ScheduleError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}
impl Error for ScheduleError {}

pub fn place(
    task: &TaskDemand,
    nodes: &[NodeSnapshot],
    plan: &ContactPlan,
    now: u64,
) -> Result<Placement, ScheduleError> {
    if task.schema_version != SCHEMA_VERSION
        || nodes.iter().any(|n| {
            n.schema_version != SCHEMA_VERSION || n.envelope.schema_version != SCHEMA_VERSION
        })
    {
        return Err(ScheduleError::InvalidSchema);
    }
    validate_contact_plan(plan, now).map_err(|e| ScheduleError::ExpiredPlan(e.to_string()))?;
    let mut feasible: Vec<(&NodeSnapshot, u64, Option<String>)> = nodes
        .iter()
        .filter(|n| {
            !n.health_degraded
                && n.envelope.compute_millis >= task.compute_millis
                && n.available_compute_millis >= task.compute_millis
                && n.envelope.max_power_mw >= task.power_mw
                && n.envelope.storage_bytes >= task.input_bytes + task.output_bytes
                && n.available_storage_bytes >= task.input_bytes + task.output_bytes
        })
        .filter_map(|n| {
            if n.node_id == task.origin_node {
                Some((n, now, None))
            } else {
                next_contact(plan, &task.origin_node, &n.node_id, now, task.input_bytes)
                    .map(|c| (n, c.starts_mission_ms.max(now), Some(c.contact_id.clone())))
            }
        })
        .filter(|(_, start, _)| {
            start.saturating_add(task.compute_millis) <= task.deadline_mission_ms
        })
        .collect();
    feasible.sort_by_key(|(n, start, _)| (*start, n.node_id.as_str()));
    let (executor, start, contact) = feasible
        .first()
        .cloned()
        .ok_or(ScheduleError::NoFeasibleExecutor)?;
    let witness_selection = if task.witness_required {
        let mut candidates: Vec<(&NodeSnapshot, Option<String>, u64)> = nodes
            .iter()
            .filter(|n| {
                !n.health_degraded
                    && n.node_id != executor.node_id
                    && n.fault_domain != executor.fault_domain
                    && n.available_compute_millis >= task.compute_millis
                    && n.envelope.compute_millis >= task.compute_millis
                    && n.available_storage_bytes >= task.output_bytes
                    && n.envelope.storage_bytes >= task.output_bytes
                    && n.envelope.max_power_mw >= task.power_mw
            })
            .filter_map(|n| {
                if n.node_id == task.origin_node {
                    Some((n, None, 0))
                } else {
                    next_contact(plan, &task.origin_node, &n.node_id, now, task.input_bytes)
                        .filter(|c| {
                            c.starts_mission_ms
                                .max(now)
                                .saturating_add(task.compute_millis)
                                <= task.deadline_mission_ms
                        })
                        .map(|c| (n, Some(c.contact_id.clone()), c.energy_mj))
                }
            })
            .collect();
        candidates.sort_by_key(|(n, _, _)| n.node_id.as_str());
        Some(
            candidates
                .first()
                .cloned()
                .ok_or(ScheduleError::NoIndependentWitness)?,
        )
    } else {
        None
    };
    let witness = witness_selection
        .as_ref()
        .map(|(n, _, _)| n.node_id.clone());
    let witness_contact = witness_selection
        .as_ref()
        .and_then(|(_, contact, _)| contact.clone());
    let witness_contact_energy = witness_selection
        .as_ref()
        .map_or(0, |(_, _, energy)| *energy);
    let mut rationale = vec![
        format!("executor meets compute/storage/power envelope at mission_ms {start}"),
        format!("contact plan {} validated and unexpired", plan.version),
    ];
    if witness.is_some() {
        rationale.push("witness uses a declared independent fault domain".into())
    }
    let contact_energy = contact
        .as_ref()
        .and_then(|id| plan.opportunities.iter().find(|o| &o.contact_id == id))
        .map_or(0, |o| o.energy_mj);
    let bandwidth_bytes = task
        .input_bytes
        .saturating_mul(u64::from(contact.is_some()) + u64::from(witness_contact.is_some()));
    let replica_factor = if witness.is_some() { 2 } else { 1 };
    let compute_energy = task
        .power_mw
        .saturating_mul(task.compute_millis)
        .div_ceil(1000);
    Ok(Placement {
        task_id: task.task_id.clone(),
        executor_node: executor.node_id.clone(),
        witness_node: witness,
        input_contact_id: contact,
        witness_contact_id: witness_contact,
        planned_start_mission_ms: start,
        deadline_mission_ms: task.deadline_mission_ms,
        contact_plan_version: plan.version.clone(),
        estimated_compute_millis: task.compute_millis.saturating_mul(replica_factor),
        estimated_storage_bytes: task.input_bytes.saturating_add(task.output_bytes),
        estimated_bandwidth_bytes: bandwidth_bytes,
        estimated_energy_mj: compute_energy
            .saturating_mul(replica_factor)
            .saturating_add(contact_energy)
            .saturating_add(witness_contact_energy),
        rationale,
    })
}

pub fn place_batch(
    tasks: &[TaskDemand],
    nodes: &[NodeSnapshot],
    plan: &ContactPlan,
    now: u64,
) -> Result<SchedulePlan, ScheduleError> {
    let mut available = nodes.to_vec();
    let mut placements = Vec::with_capacity(tasks.len());
    let mut accounting = ResourceAccounting::default();
    for task in tasks {
        let placement = place(task, &available, plan, now)?;
        for node_id in
            std::iter::once(&placement.executor_node).chain(placement.witness_node.iter())
        {
            let node = available
                .iter_mut()
                .find(|n| &n.node_id == node_id)
                .ok_or(ScheduleError::NoFeasibleExecutor)?;
            node.available_compute_millis = node
                .available_compute_millis
                .saturating_sub(task.compute_millis);
            node.available_storage_bytes = node
                .available_storage_bytes
                .saturating_sub(task.output_bytes);
        }
        accounting.compute_millis = accounting
            .compute_millis
            .saturating_add(placement.estimated_compute_millis);
        accounting.storage_bytes = accounting
            .storage_bytes
            .saturating_add(placement.estimated_storage_bytes);
        accounting.bandwidth_bytes = accounting
            .bandwidth_bytes
            .saturating_add(placement.estimated_bandwidth_bytes);
        accounting.energy_mj = accounting
            .energy_mj
            .saturating_add(placement.estimated_energy_mj);
        placements.push(placement);
    }
    Ok(SchedulePlan {
        schema_version: SCHEMA_VERSION,
        contact_plan_version: plan.version.clone(),
        generated_mission_ms: now,
        placements,
        accounting,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use sc_types::{ContactOpportunity, ContactPlan};
    fn envelope() -> ResourceEnvelope {
        ResourceEnvelope {
            schema_version: SCHEMA_VERSION,
            envelope_id: "e".into(),
            max_power_mw: 100,
            thermal_margin_millic: 10,
            storage_bytes: 1000,
            compute_millis: 100,
            link_authorized: true,
            tighten_response_deadline_ms: 10,
        }
    }
    fn node(id: &str, domain: &str) -> NodeSnapshot {
        NodeSnapshot {
            schema_version: SCHEMA_VERSION,
            node_id: id.into(),
            fault_domain: domain.into(),
            envelope: envelope(),
            available_storage_bytes: 1000,
            available_compute_millis: 100,
            health_degraded: false,
        }
    }
    fn plan() -> ContactPlan {
        ContactPlan {
            schema_version: SCHEMA_VERSION,
            plan_id: "p".into(),
            version: "v1".into(),
            expires_mission_ms: 1000,
            opportunities: vec![ContactOpportunity {
                schema_version: SCHEMA_VERSION,
                contact_id: "a-b".into(),
                from_node: "a".into(),
                to_node: "b".into(),
                starts_mission_ms: 10,
                ends_mission_ms: 30,
                expected_capacity_bytes: 500,
                energy_mj: 1,
                confidence: 1.0,
                plan_version: "v1".into(),
            }],
        }
    }
    fn task() -> TaskDemand {
        TaskDemand {
            schema_version: SCHEMA_VERSION,
            task_id: "t".into(),
            origin_node: "a".into(),
            input_bytes: 100,
            output_bytes: 20,
            compute_millis: 20,
            power_mw: 50,
            deadline_mission_ms: 100,
            witness_required: true,
        }
    }
    #[test]
    fn chooses_local_executor_and_independent_witness() {
        let p = place(&task(), &[node("a", "d1"), node("b", "d2")], &plan(), 0).unwrap();
        assert_eq!(p.executor_node, "a");
        assert_eq!(p.witness_node, Some("b".into()));
    }
    #[test]
    fn same_fault_domain_is_not_a_witness() {
        assert_eq!(
            place(&task(), &[node("a", "d1"), node("b", "d1")], &plan(), 0),
            Err(ScheduleError::NoIndependentWitness)
        );
    }
    #[test]
    fn tightened_local_envelope_moves_work_to_feasible_remote() {
        let mut n = node("a", "d1");
        n.envelope.max_power_mw = 1;
        let mut demand = task();
        demand.witness_required = false;
        let placement = place(&demand, &[n, node("b", "d2")], &plan(), 0).unwrap();
        assert_eq!(placement.executor_node, "b");
        assert_eq!(placement.input_contact_id, Some("a-b".into()));
    }
    #[test]
    fn all_tightened_envelopes_prevent_placement() {
        let mut a = node("a", "d1");
        let mut b = node("b", "d2");
        a.envelope.max_power_mw = 1;
        b.envelope.max_power_mw = 1;
        assert_eq!(
            place(&task(), &[a, b], &plan(), 0),
            Err(ScheduleError::NoFeasibleExecutor)
        );
    }
    #[test]
    fn batch_plan_accounts_and_depletes_bounded_resources() {
        let mut a = node("a", "d1");
        let mut b = node("b", "d2");
        a.available_compute_millis = 30;
        b.available_compute_millis = 30;
        let mut second = task();
        second.task_id = "t2".into();
        assert_eq!(
            place_batch(&[task(), second], &[a, b], &plan(), 0),
            Err(ScheduleError::NoFeasibleExecutor)
        );
        let one = place_batch(&[task()], &[node("a", "d1"), node("b", "d2")], &plan(), 0).unwrap();
        assert_eq!(one.accounting.compute_millis, 40);
        assert!(one.accounting.energy_mj > 0);
    }
    #[test]
    fn untrusted_placement_is_revalidated() {
        let nodes = [node("a", "d1"), node("b", "d2")];
        let valid = place(&task(), &nodes, &plan(), 0).unwrap();
        assert_eq!(
            validate_placement(&task(), &nodes, &plan(), 0, &valid),
            Ok(())
        );
        let mut invalid = valid;
        invalid.witness_node = Some("a".into());
        assert!(matches!(
            validate_placement(&task(), &nodes, &plan(), 0, &invalid),
            Err(ScheduleError::InvalidPlacement(_))
        ));
    }
}
