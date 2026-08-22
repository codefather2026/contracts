use soroban_sdk::{contractevent, contracttype, Address, BytesN, String};

#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BallotState {
    Created,
    Active,
    Expired,
    ResultPublished,
}

impl BallotState {
    pub(crate) fn rank(self) -> u32 {
        match self {
            Self::Created => 0,
            Self::Active => 1,
            Self::Expired => 2,
            Self::ResultPublished => 3,
        }
    }
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Ballot {
    pub id: u64,
    pub state: BallotState,
    pub deadline: u64,
    pub created_at: u64,
    pub vote_count: u32,
    pub result: Option<BytesN<32>>,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Recovery {
    pub ballot_id: u64,
    pub from_state: BallotState,
    pub to_state: BallotState,
    pub initiated_by: Address,
    pub timestamp: u64,
    pub reason: String,
}

#[contractevent(topics = ["result"])]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ResultPublishedEvent {
    #[topic]
    pub ballot_id: u64,
    pub result: BytesN<32>,
    pub publisher: Address,
    pub timestamp: u64,
}

#[contractevent(topics = ["recovery"])]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RecoveryEvent {
    #[topic]
    pub ballot_id: u64,
    pub from_state: BallotState,
    pub to_state: BallotState,
    pub initiated_by: Address,
    pub timestamp: u64,
    pub reason: String,
}

#[contracttype]
#[derive(Clone)]
pub enum DataKey {
    Initialized,
    Admin(Address),
    Ballot(u64),
    Vote(u64, u32),
    Recovery(u32),
    RecoveryCount,
    RecoveryMonth,
    MonthlyRecoveryCount,
}
