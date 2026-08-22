//! Anonymous-ballot lifecycle contract.
//!
//! The normal state machine is strictly
//! `Created -> Active -> Expired -> ResultPublished`. Timestamp checks are
//! performed inside every time-sensitive mutation, so transaction ordering at
//! the deadline cannot admit a late vote. A finalized result is immutable in
//! the normal lifecycle. Exceptional recovery is separately authenticated,
//! bounded and audited.
#![no_std]

mod error;
mod types;

#[cfg(test)]
mod test;

pub use error::Error;
pub use types::{Ballot, BallotState, Recovery};

use soroban_sdk::{contract, contractimpl, Address, BytesN, Env, String, Vec};
use types::{DataKey, RecoveryEvent, ResultPublishedEvent};

const ADMIN_COUNT: u32 = 5;
const RECOVERY_QUORUM: u32 = 3;
const RECOVERY_WINDOW: u64 = 30 * 24 * 60 * 60;
const RECOVERY_MONTH: u64 = 30 * 24 * 60 * 60;
const MAX_MONTHLY_RECOVERIES: u32 = 10;

#[contract]
pub struct AnonVoteContract;

#[contractimpl]
impl AnonVoteContract {
    /// Initializes the immutable recovery committee. Exactly five distinct
    /// addresses are required and each member consents via authorization.
    pub fn initialize(env: Env, admins: Vec<Address>) -> Result<(), Error> {
        if env.storage().instance().has(&DataKey::Initialized) {
            return Err(Error::AlreadyInitialized);
        }
        if admins.len() != ADMIN_COUNT {
            return Err(Error::InvalidAdminSet);
        }
        for i in 0..ADMIN_COUNT {
            let admin = admins.get(i).ok_or(Error::InvalidAdminSet)?;
            admin.require_auth();
            for j in 0..i {
                if admins.get(j).ok_or(Error::InvalidAdminSet)? == admin {
                    return Err(Error::InvalidAdminSet);
                }
            }
            env.storage().instance().set(&DataKey::Admin(admin), &true);
        }
        env.storage().instance().set(&DataKey::Initialized, &true);
        Ok(())
    }

    /// Records a new ballot in `Created`. The deadline must be in the future.
    pub fn record_ballot(env: Env, ballot_id: u64, deadline: u64) -> Result<(), Error> {
        require_initialized(&env)?;
        let key = DataKey::Ballot(ballot_id);
        if env.storage().persistent().has(&key) {
            return Err(Error::BallotAlreadyExists);
        }
        let now = env.ledger().timestamp();
        if deadline <= now {
            return Err(Error::InvalidDeadline);
        }
        put_ballot(
            &env,
            &Ballot {
                id: ballot_id,
                state: BallotState::Created,
                deadline,
                created_at: now,
                vote_count: 0,
                result: None,
            },
        );
        Ok(())
    }

    /// Performs the only valid transition out of `Created`.
    pub fn activate_ballot(env: Env, ballot_id: u64) -> Result<(), Error> {
        let mut ballot = load_ballot(&env, ballot_id)?;
        if ballot.state != BallotState::Created {
            return Err(Error::InvalidState);
        }
        if env.ledger().timestamp() >= ballot.deadline {
            return Err(Error::BallotExpired);
        }
        ballot.state = BallotState::Active;
        put_ballot(&env, &ballot);
        Ok(())
    }

    /// Appends an opaque vote commitment. At exactly the deadline voting is
    /// closed, independent of whether `expire_ballot` has yet been called.
    pub fn record_vote(env: Env, ballot_id: u64, vote: BytesN<32>) -> Result<(), Error> {
        let mut ballot = load_ballot(&env, ballot_id)?;
        if ballot.state != BallotState::Active {
            return Err(Error::InvalidState);
        }
        if env.ledger().timestamp() >= ballot.deadline {
            return Err(Error::BallotExpired);
        }
        let index = ballot.vote_count;
        ballot.vote_count = index.checked_add(1).ok_or(Error::InvalidState)?;
        let key = DataKey::Vote(ballot_id, index);
        env.storage().persistent().set(&key, &vote);
        mergefi_common::extend_ttl(&env, &key);
        put_ballot(&env, &ballot);
        Ok(())
    }

    /// Permissionlessly materializes timestamp expiry in contract state.
    pub fn expire_ballot(env: Env, ballot_id: u64) -> Result<(), Error> {
        let mut ballot = load_ballot(&env, ballot_id)?;
        if ballot.state != BallotState::Active {
            return Err(Error::InvalidState);
        }
        if env.ledger().timestamp() < ballot.deadline {
            return Err(Error::BallotNotExpired);
        }
        ballot.state = BallotState::Expired;
        put_ballot(&env, &ballot);
        Ok(())
    }

    /// Publishes and permanently finalizes a result in the normal lifecycle.
    pub fn record_result(
        env: Env,
        ballot_id: u64,
        result: BytesN<32>,
        publisher: Address,
    ) -> Result<(), Error> {
        require_admin(&env, &publisher)?;
        publisher.require_auth();
        let mut ballot = load_ballot(&env, ballot_id)?;
        if ballot.state == BallotState::ResultPublished {
            return Err(Error::ResultFinalized);
        }
        if ballot.state != BallotState::Expired {
            return Err(Error::InvalidState);
        }
        ballot.result = Some(result.clone());
        ballot.state = BallotState::ResultPublished;
        put_ballot(&env, &ballot);
        ResultPublishedEvent {
            ballot_id,
            result,
            publisher,
            timestamp: env.ledger().timestamp(),
        }
        .publish(&env);
        Ok(())
    }

    /// Exceptional 3-of-5 rollback. Approval addresses must be distinct,
    /// configured committee members and all three must authorize this call.
    pub fn admin_recover(
        env: Env,
        ballot_id: u64,
        target_state: BallotState,
        approvers: Vec<Address>,
        reason: String,
    ) -> Result<(), Error> {
        let mut ballot = load_ballot(&env, ballot_id)?;
        validate_recovery_approvers(&env, &approvers)?;
        if target_state.rank() >= ballot.state.rank() {
            return Err(Error::RecoveryMustMoveBackward);
        }
        let now = env.ledger().timestamp();
        if now.saturating_sub(ballot.created_at) >= RECOVERY_WINDOW {
            return Err(Error::RecoveryWindowClosed);
        }
        consume_recovery_quota(&env, now)?;

        let from_state = ballot.state;
        ballot.state = target_state;
        // Rolling back publication removes the canonical result; its former
        // value remains observable in the immutable event/audit history.
        if target_state != BallotState::ResultPublished {
            ballot.result = None;
        }
        put_ballot(&env, &ballot);

        let index: u32 = env
            .storage()
            .persistent()
            .get(&DataKey::RecoveryCount)
            .unwrap_or(0);
        let recovery = Recovery {
            ballot_id,
            from_state,
            to_state: target_state,
            initiated_by: approvers.get(0).ok_or(Error::InvalidApprovers)?,
            timestamp: now,
            reason,
        };
        let key = DataKey::Recovery(index);
        env.storage().persistent().set(&key, &recovery);
        mergefi_common::extend_ttl(&env, &key);
        let next_index = index.checked_add(1).ok_or(Error::RecoveryRateLimited)?;
        env.storage()
            .persistent()
            .set(&DataKey::RecoveryCount, &next_index);
        mergefi_common::extend_ttl(&env, &DataKey::RecoveryCount);
        RecoveryEvent {
            ballot_id,
            from_state: recovery.from_state,
            to_state: recovery.to_state,
            initiated_by: recovery.initiated_by.clone(),
            timestamp: recovery.timestamp,
            reason: recovery.reason.clone(),
        }
        .publish(&env);
        Ok(())
    }

    pub fn get_ballot(env: Env, ballot_id: u64) -> Result<Ballot, Error> {
        load_ballot(&env, ballot_id)
    }

    pub fn get_vote(env: Env, ballot_id: u64, index: u32) -> Result<BytesN<32>, Error> {
        load_ballot(&env, ballot_id)?;
        env.storage()
            .persistent()
            .get(&DataKey::Vote(ballot_id, index))
            .ok_or(Error::InvalidState)
    }

    pub fn get_recovery(env: Env, index: u32) -> Result<Recovery, Error> {
        env.storage()
            .persistent()
            .get(&DataKey::Recovery(index))
            .ok_or(Error::InvalidState)
    }

    pub fn get_recovery_count(env: Env) -> u32 {
        env.storage()
            .persistent()
            .get(&DataKey::RecoveryCount)
            .unwrap_or(0)
    }

    /// Monitoring-friendly snapshot of this contract's only expected states.
    pub fn state_is_valid(env: Env, ballot_id: u64) -> Result<bool, Error> {
        let ballot = load_ballot(&env, ballot_id)?;
        Ok(!(ballot.state == BallotState::ResultPublished && ballot.result.is_none()))
    }
}

fn require_initialized(env: &Env) -> Result<(), Error> {
    if env.storage().instance().has(&DataKey::Initialized) {
        Ok(())
    } else {
        Err(Error::NotInitialized)
    }
}

fn require_admin(env: &Env, address: &Address) -> Result<(), Error> {
    require_initialized(env)?;
    if env
        .storage()
        .instance()
        .get::<_, bool>(&DataKey::Admin(address.clone()))
        .unwrap_or(false)
    {
        Ok(())
    } else {
        Err(Error::Unauthorized)
    }
}

fn validate_recovery_approvers(env: &Env, approvers: &Vec<Address>) -> Result<(), Error> {
    if approvers.len() != RECOVERY_QUORUM {
        return Err(Error::InvalidApprovers);
    }
    for i in 0..RECOVERY_QUORUM {
        let approver = approvers.get(i).ok_or(Error::InvalidApprovers)?;
        for j in 0..i {
            if approvers.get(j).ok_or(Error::InvalidApprovers)? == approver {
                return Err(Error::InvalidApprovers);
            }
        }
    }
    for approver in approvers.iter() {
        require_admin(env, &approver)?;
        approver.require_auth();
    }
    Ok(())
}

fn consume_recovery_quota(env: &Env, now: u64) -> Result<(), Error> {
    let month = now / RECOVERY_MONTH;
    let stored_month: u64 = env
        .storage()
        .persistent()
        .get(&DataKey::RecoveryMonth)
        .unwrap_or(month);
    let count: u32 = if stored_month == month {
        env.storage()
            .persistent()
            .get(&DataKey::MonthlyRecoveryCount)
            .unwrap_or(0)
    } else {
        0
    };
    if count >= MAX_MONTHLY_RECOVERIES {
        return Err(Error::RecoveryRateLimited);
    }
    env.storage()
        .persistent()
        .set(&DataKey::RecoveryMonth, &month);
    env.storage()
        .persistent()
        .set(&DataKey::MonthlyRecoveryCount, &(count + 1));
    mergefi_common::extend_ttl(env, &DataKey::RecoveryMonth);
    mergefi_common::extend_ttl(env, &DataKey::MonthlyRecoveryCount);
    Ok(())
}

fn load_ballot(env: &Env, ballot_id: u64) -> Result<Ballot, Error> {
    require_initialized(env)?;
    env.storage()
        .persistent()
        .get(&DataKey::Ballot(ballot_id))
        .ok_or(Error::BallotNotFound)
}

fn put_ballot(env: &Env, ballot: &Ballot) {
    let key = DataKey::Ballot(ballot.id);
    env.storage().persistent().set(&key, ballot);
    mergefi_common::extend_ttl(env, &key);
}
