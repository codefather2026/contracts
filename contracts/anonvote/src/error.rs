use soroban_sdk::contracterror;

#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq, PartialOrd, Ord)]
#[repr(u32)]
pub enum Error {
    AlreadyInitialized = 1,
    NotInitialized = 2,
    InvalidAdminSet = 3,
    BallotAlreadyExists = 4,
    BallotNotFound = 5,
    InvalidDeadline = 6,
    InvalidState = 7,
    BallotExpired = 8,
    BallotNotExpired = 9,
    ResultFinalized = 10,
    Unauthorized = 11,
    InvalidApprovers = 12,
    RecoveryMustMoveBackward = 13,
    RecoveryWindowClosed = 14,
    RecoveryRateLimited = 15,
}
