use sc_types::{ContactOpportunity, ContactPlan, SCHEMA_VERSION};
use std::{error::Error, fmt};

#[derive(Clone, Debug, PartialEq)]
pub enum PlanError {
    UnsupportedSchema,
    EmptyIdentity,
    Expired { expires: u64, now: u64 },
    InvalidWindow(String),
    InvalidConfidence(String),
    WrongPlanVersion(String),
    Decode(String),
}
impl fmt::Display for PlanError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}
impl Error for PlanError {}

pub fn parse_json(bytes: &[u8], now_mission_ms: u64) -> Result<ContactPlan, PlanError> {
    let plan: ContactPlan =
        serde_json::from_slice(bytes).map_err(|e| PlanError::Decode(e.to_string()))?;
    validate(&plan, now_mission_ms)?;
    Ok(plan)
}

pub fn validate(plan: &ContactPlan, now_mission_ms: u64) -> Result<(), PlanError> {
    if plan.schema_version != SCHEMA_VERSION {
        return Err(PlanError::UnsupportedSchema);
    }
    if plan.plan_id.is_empty() || plan.version.is_empty() {
        return Err(PlanError::EmptyIdentity);
    }
    if plan.expires_mission_ms <= now_mission_ms {
        return Err(PlanError::Expired {
            expires: plan.expires_mission_ms,
            now: now_mission_ms,
        });
    }
    for opportunity in &plan.opportunities {
        validate_opportunity(opportunity, &plan.version)?;
    }
    Ok(())
}

fn validate_opportunity(o: &ContactOpportunity, version: &str) -> Result<(), PlanError> {
    if o.schema_version != SCHEMA_VERSION {
        return Err(PlanError::UnsupportedSchema);
    }
    if o.contact_id.is_empty()
        || o.from_node.is_empty()
        || o.to_node.is_empty()
        || o.from_node == o.to_node
    {
        return Err(PlanError::InvalidWindow(o.contact_id.clone()));
    }
    if o.starts_mission_ms >= o.ends_mission_ms || o.expected_capacity_bytes == 0 {
        return Err(PlanError::InvalidWindow(o.contact_id.clone()));
    }
    if !(0.0..=1.0).contains(&o.confidence) {
        return Err(PlanError::InvalidConfidence(o.contact_id.clone()));
    }
    if o.plan_version != version {
        return Err(PlanError::WrongPlanVersion(o.contact_id.clone()));
    }
    Ok(())
}

pub fn active_contacts(plan: &ContactPlan, now: u64) -> impl Iterator<Item = &ContactOpportunity> {
    plan.opportunities
        .iter()
        .filter(move |o| o.starts_mission_ms <= now && now < o.ends_mission_ms)
}

pub fn next_contact<'a>(
    plan: &'a ContactPlan,
    from: &str,
    to: &str,
    not_before: u64,
    bytes: u64,
) -> Option<&'a ContactOpportunity> {
    plan.opportunities
        .iter()
        .filter(|o| {
            o.from_node == from
                && o.to_node == to
                && o.ends_mission_ms > not_before
                && o.expected_capacity_bytes >= bytes
        })
        .min_by_key(|o| o.starts_mission_ms.max(not_before))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn plan() -> ContactPlan {
        ContactPlan {
            schema_version: SCHEMA_VERSION,
            plan_id: "p".into(),
            version: "v1".into(),
            expires_mission_ms: 100,
            opportunities: vec![ContactOpportunity {
                schema_version: SCHEMA_VERSION,
                contact_id: "c".into(),
                from_node: "a".into(),
                to_node: "b".into(),
                starts_mission_ms: 10,
                ends_mission_ms: 20,
                expected_capacity_bytes: 100,
                energy_mj: 5,
                confidence: 0.9,
                plan_version: "v1".into(),
            }],
        }
    }
    #[test]
    fn validates_and_queries_window() {
        let p = plan();
        assert_eq!(validate(&p, 0), Ok(()));
        assert_eq!(active_contacts(&p, 15).count(), 1);
        assert!(next_contact(&p, "a", "b", 0, 50).is_some());
    }
    #[test]
    fn expired_plan_stops_use() {
        assert!(matches!(
            validate(&plan(), 100),
            Err(PlanError::Expired { .. })
        ));
    }
    #[test]
    fn version_mismatch_is_rejected() {
        let mut p = plan();
        p.opportunities[0].plan_version = "old".into();
        assert!(matches!(
            validate(&p, 0),
            Err(PlanError::WrongPlanVersion(_))
        ));
    }
    #[test]
    fn json_ingestion_validates_before_use() {
        let bytes = serde_json::to_vec(&plan()).unwrap();
        assert_eq!(parse_json(&bytes, 0).unwrap(), plan());
        assert!(matches!(parse_json(b"{}", 0), Err(PlanError::Decode(_))));
    }
}
