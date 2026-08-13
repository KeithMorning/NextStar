use serde::{Deserialize, Serialize};
use std::{error::Error, fmt};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AttemptState {
    Declared,
    Leased,
    Executing,
    Candidate,
    Certified,
    Custodied,
    Reconciled,
    Expired,
    Failed,
    Rejected,
    Quarantined,
    TransferPending,
    Abandoned,
}

impl AttemptState {
    pub fn is_certified(self) -> bool {
        matches!(
            self,
            Self::Certified | Self::Custodied | Self::TransferPending | Self::Reconciled
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Transition {
    Lease,
    StartExecution,
    SealCandidate,
    Certify,
    BeginCustody,
    MarkTransferPending,
    Reconcile,
    Expire,
    Fail,
    Reject,
    Quarantine,
    Abandon,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Machine {
    pub state: AttemptState,
    pub lease_generation: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TransitionError {
    StaleGeneration {
        expected: u64,
        actual: u64,
    },
    Invalid {
        from: AttemptState,
        transition: Transition,
    },
    CannotAbandonCertified,
}

impl fmt::Display for TransitionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}
impl Error for TransitionError {}

impl Machine {
    pub fn declared(generation: u64) -> Self {
        Self {
            state: AttemptState::Declared,
            lease_generation: generation,
        }
    }

    pub fn apply(
        &mut self,
        generation: u64,
        transition: Transition,
    ) -> Result<AttemptState, TransitionError> {
        if generation != self.lease_generation {
            return Err(TransitionError::StaleGeneration {
                expected: self.lease_generation,
                actual: generation,
            });
        }
        let target = target(transition);
        if self.state == target {
            return Ok(self.state); // duplicate delivery
        }
        if transition == Transition::Abandon {
            if self.state.is_certified() {
                return Err(TransitionError::CannotAbandonCertified);
            }
            self.state = AttemptState::Abandoned;
            return Ok(self.state);
        }
        let valid = matches!(
            (self.state, transition),
            (AttemptState::Declared, Transition::Lease)
                | (AttemptState::Leased, Transition::StartExecution)
                | (AttemptState::Leased, Transition::Expire)
                | (AttemptState::Executing, Transition::SealCandidate)
                | (AttemptState::Executing, Transition::Expire)
                | (AttemptState::Executing, Transition::Fail)
                | (AttemptState::Candidate, Transition::Certify)
                | (AttemptState::Candidate, Transition::Reject)
                | (AttemptState::Candidate, Transition::Quarantine)
                | (AttemptState::Certified, Transition::BeginCustody)
                | (AttemptState::Custodied, Transition::MarkTransferPending)
                | (AttemptState::TransferPending, Transition::BeginCustody)
                | (AttemptState::Custodied, Transition::Reconcile)
        );
        if !valid {
            return Err(TransitionError::Invalid {
                from: self.state,
                transition,
            });
        }
        self.state = target;
        Ok(self.state)
    }
}

fn target(t: Transition) -> AttemptState {
    match t {
        Transition::Lease => AttemptState::Leased,
        Transition::StartExecution => AttemptState::Executing,
        Transition::SealCandidate => AttemptState::Candidate,
        Transition::Certify => AttemptState::Certified,
        Transition::BeginCustody => AttemptState::Custodied,
        Transition::MarkTransferPending => AttemptState::TransferPending,
        Transition::Reconcile => AttemptState::Reconciled,
        Transition::Expire => AttemptState::Expired,
        Transition::Fail => AttemptState::Failed,
        Transition::Reject => AttemptState::Rejected,
        Transition::Quarantine => AttemptState::Quarantined,
        Transition::Abandon => AttemptState::Abandoned,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn happy_path_and_duplicates_are_idempotent() {
        let mut m = Machine::declared(7);
        for transition in [
            Transition::Lease,
            Transition::StartExecution,
            Transition::SealCandidate,
            Transition::Certify,
        ] {
            let state = m.apply(7, transition).unwrap();
            assert_eq!(m.apply(7, transition).unwrap(), state);
        }
        assert_eq!(m.state, AttemptState::Certified);
    }

    #[test]
    fn invalid_transitions_are_rejected() {
        let mut m = Machine::declared(1);
        assert!(matches!(
            m.apply(1, Transition::Certify),
            Err(TransitionError::Invalid { .. })
        ));
    }

    #[test]
    fn stale_generation_cannot_advance() {
        let mut m = Machine::declared(2);
        assert!(matches!(
            m.apply(1, Transition::Lease),
            Err(TransitionError::StaleGeneration { .. })
        ));
        assert_eq!(m.state, AttemptState::Declared);
    }

    #[test]
    fn certified_work_cannot_be_abandoned() {
        let mut m = Machine {
            state: AttemptState::Certified,
            lease_generation: 1,
        };
        assert_eq!(
            m.apply(1, Transition::Abandon),
            Err(TransitionError::CannotAbandonCertified)
        );
    }
}
