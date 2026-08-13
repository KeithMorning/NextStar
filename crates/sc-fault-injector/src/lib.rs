use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum FaultKind {
    InputBitFlip,
    CandidateBitFlip,
    ManifestBitFlip,
    WalCorruption,
    WorkerKill,
    WorkerHang,
    ProcessCrash,
    NodeLoss,
    PacketDrop,
    DuplicateDelivery,
    ReorderedDelivery,
    ClockJump,
    ExpiredPlan,
    ValidatorDisagreement,
    CorrelatedHealthEvent,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FaultSpec {
    pub fault_id: String,
    pub domain: String,
    pub boundary: String,
    pub kind: FaultKind,
    pub dominant: bool,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FaultObservation {
    pub ordinal: u64,
    pub fault: FaultSpec,
    pub injected: bool,
    pub certification_allowed_after: bool,
    pub detail: String,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CampaignState {
    Certifying,
    DegradedCertificationStopped,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FaultCampaign {
    pub scenario_id: String,
    pub seed: u64,
    pub epoch_interval: String,
    pub state: CampaignState,
    pub timeline: Vec<FaultObservation>,
    dominant_by_domain: BTreeMap<String, String>,
    prng: u64,
}
impl FaultCampaign {
    pub fn new(
        scenario_id: impl Into<String>,
        seed: u64,
        epoch_interval: impl Into<String>,
    ) -> Self {
        Self {
            scenario_id: scenario_id.into(),
            seed,
            epoch_interval: epoch_interval.into(),
            state: CampaignState::Certifying,
            timeline: Vec::new(),
            dominant_by_domain: BTreeMap::new(),
            prng: seed.max(1),
        }
    }
    pub fn inject(&mut self, fault: FaultSpec) -> FaultObservation {
        let violates = fault.dominant && self.dominant_by_domain.contains_key(&fault.domain);
        if violates {
            self.state = CampaignState::DegradedCertificationStopped;
        } else if fault.dominant {
            self.dominant_by_domain
                .insert(fault.domain.clone(), fault.fault_id.clone());
        }
        let ordinal = self.next();
        let observation = FaultObservation {
            ordinal,
            fault,
            injected: !violates,
            certification_allowed_after: self.can_certify(),
            detail: if violates {
                "H1 exceeded: second dominant fault in one independent domain".into()
            } else {
                "fault admitted by H1 campaign controller".into()
            },
        };
        self.timeline.push(observation.clone());
        observation
    }
    pub fn can_certify(&self) -> bool {
        self.state == CampaignState::Certifying
    }
    fn next(&mut self) -> u64 {
        let mut x = self.prng;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.prng = x;
        x
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fault(id: &str, domain: &str) -> FaultSpec {
        FaultSpec {
            fault_id: id.into(),
            domain: domain.into(),
            boundary: "Validate".into(),
            kind: FaultKind::CandidateBitFlip,
            dominant: true,
        }
    }
    #[test]
    fn one_dominant_fault_per_domain_remains_certifiable() {
        let mut c = FaultCampaign::new("s", 1, "e0-e1");
        assert!(c.inject(fault("f1", "memory-a")).injected);
        assert!(c.inject(fault("f2", "memory-b")).injected);
        assert!(c.can_certify());
    }
    #[test]
    fn h1_excess_stops_certification_explicitly() {
        let mut c = FaultCampaign::new("s", 1, "e0-e1");
        c.inject(fault("f1", "memory-a"));
        let second = c.inject(fault("f2", "memory-a"));
        assert!(!second.injected);
        assert!(!second.certification_allowed_after);
        assert_eq!(c.state, CampaignState::DegradedCertificationStopped);
    }
    #[test]
    fn seeded_timeline_is_reproducible() {
        let mut a = FaultCampaign::new("s", 42, "e");
        let mut b = FaultCampaign::new("s", 42, "e");
        assert_eq!(
            a.inject(fault("f", "d")).ordinal,
            b.inject(fault("f", "d")).ordinal
        );
    }
}
