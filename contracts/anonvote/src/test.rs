#![cfg(test)]

extern crate std;

use super::*;
use soroban_sdk::{
    testutils::{Address as _, Events, Ledger},
    Address, BytesN, Env, String, Vec,
};
use std::boxed::Box;

const START: u64 = 1_000_000;

fn setup() -> (&'static Env, AnonVoteContractClient<'static>, Vec<Address>) {
    let env = Box::leak(Box::new(Env::default()));
    env.mock_all_auths();
    env.ledger().set_timestamp(START);
    let admins = Vec::from_array(
        env,
        [
            Address::generate(env),
            Address::generate(env),
            Address::generate(env),
            Address::generate(env),
            Address::generate(env),
        ],
    );
    let id = env.register(AnonVoteContract, ());
    // Tests own the Env for their duration; the generated client only borrows it.
    let client = AnonVoteContractClient::new(env, &id);
    client.initialize(&admins);
    (env, client, admins)
}

fn hash(env: &Env, byte: u8) -> BytesN<32> {
    BytesN::from_array(env, &[byte; 32])
}
fn ballot(client: &AnonVoteContractClient, id: u64) {
    client.record_ballot(&id, &(START + 100));
}
fn active(client: &AnonVoteContractClient, id: u64) {
    ballot(client, id);
    client.activate_ballot(&id);
}
fn expired(env: &Env, client: &AnonVoteContractClient, id: u64) {
    active(client, id);
    env.ledger().set_timestamp(START + 100);
    client.expire_ballot(&id);
}
fn approvals(env: &Env, admins: &Vec<Address>) -> Vec<Address> {
    Vec::from_array(
        env,
        [
            admins.get(0).unwrap(),
            admins.get(1).unwrap(),
            admins.get(2).unwrap(),
        ],
    )
}

#[test]
fn creates_in_created() {
    let (_e, c, _a) = setup();
    ballot(&c, 1);
    assert_eq!(c.get_ballot(&1).state, BallotState::Created);
}
#[test]
fn rejects_duplicate_ballot() {
    let (_e, c, _a) = setup();
    ballot(&c, 1);
    assert_eq!(
        c.try_record_ballot(&1, &(START + 200)),
        Err(Ok(Error::BallotAlreadyExists))
    );
}
#[test]
fn rejects_past_deadline() {
    let (_e, c, _a) = setup();
    assert_eq!(
        c.try_record_ballot(&1, &START),
        Err(Ok(Error::InvalidDeadline))
    );
}
#[test]
fn missing_ballot_rejected() {
    let (_e, c, _a) = setup();
    assert_eq!(c.try_get_ballot(&9), Err(Ok(Error::BallotNotFound)));
}
#[test]
fn created_to_active() {
    let (_e, c, _a) = setup();
    active(&c, 1);
    assert_eq!(c.get_ballot(&1).state, BallotState::Active);
}
#[test]
fn cannot_activate_twice() {
    let (_e, c, _a) = setup();
    active(&c, 1);
    assert_eq!(c.try_activate_ballot(&1), Err(Ok(Error::InvalidState)));
}
#[test]
fn cannot_activate_at_deadline() {
    let (e, c, _a) = setup();
    ballot(&c, 1);
    e.ledger().set_timestamp(START + 100);
    assert_eq!(c.try_activate_ballot(&1), Err(Ok(Error::BallotExpired)));
}
#[test]
fn records_vote_while_active() {
    let (e, c, _a) = setup();
    active(&c, 1);
    c.record_vote(&1, &hash(e, 1));
    assert_eq!(c.get_ballot(&1).vote_count, 1);
}
#[test]
fn vote_commitment_is_queryable() {
    let (e, c, _a) = setup();
    active(&c, 1);
    let h = hash(e, 2);
    c.record_vote(&1, &h);
    assert_eq!(c.get_vote(&1, &0), h);
}
#[test]
fn rejects_vote_while_created() {
    let (e, c, _a) = setup();
    ballot(&c, 1);
    assert_eq!(
        c.try_record_vote(&1, &hash(e, 1)),
        Err(Ok(Error::InvalidState))
    );
}
#[test]
fn vote_just_before_deadline_succeeds() {
    let (e, c, _a) = setup();
    active(&c, 1);
    e.ledger().set_timestamp(START + 99);
    c.record_vote(&1, &hash(e, 1));
}
#[test]
fn vote_exactly_at_deadline_fails() {
    let (e, c, _a) = setup();
    active(&c, 1);
    e.ledger().set_timestamp(START + 100);
    assert_eq!(
        c.try_record_vote(&1, &hash(e, 1)),
        Err(Ok(Error::BallotExpired))
    );
}
#[test]
fn vote_after_deadline_fails_without_expire_call() {
    let (e, c, _a) = setup();
    active(&c, 1);
    e.ledger().set_timestamp(START + 101);
    assert_eq!(
        c.try_record_vote(&1, &hash(e, 1)),
        Err(Ok(Error::BallotExpired))
    );
}
#[test]
fn cannot_expire_early() {
    let (_e, c, _a) = setup();
    active(&c, 1);
    assert_eq!(c.try_expire_ballot(&1), Err(Ok(Error::BallotNotExpired)));
}
#[test]
fn expires_at_boundary() {
    let (e, c, _a) = setup();
    expired(e, &c, 1);
    assert_eq!(c.get_ballot(&1).state, BallotState::Expired);
}
#[test]
fn cannot_expire_created() {
    let (e, c, _a) = setup();
    ballot(&c, 1);
    e.ledger().set_timestamp(START + 100);
    assert_eq!(c.try_expire_ballot(&1), Err(Ok(Error::InvalidState)));
}
#[test]
fn expired_to_result_published() {
    let (e, c, a) = setup();
    expired(e, &c, 1);
    c.record_result(&1, &hash(e, 7), &a.get(0).unwrap());
    assert_eq!(c.get_ballot(&1).state, BallotState::ResultPublished);
}
#[test]
fn result_before_expiry_rejected() {
    let (e, c, a) = setup();
    active(&c, 1);
    assert_eq!(
        c.try_record_result(&1, &hash(e, 7), &a.get(0).unwrap()),
        Err(Ok(Error::InvalidState))
    );
}
#[test]
fn result_overwrite_rejected_even_same_hash() {
    let (e, c, a) = setup();
    expired(e, &c, 1);
    let h = hash(e, 7);
    c.record_result(&1, &h, &a.get(0).unwrap());
    assert_eq!(
        c.try_record_result(&1, &h, &a.get(0).unwrap()),
        Err(Ok(Error::ResultFinalized))
    );
}
#[test]
fn non_admin_cannot_publish() {
    let (e, c, _a) = setup();
    expired(e, &c, 1);
    assert_eq!(
        c.try_record_result(&1, &hash(e, 7), &Address::generate(e)),
        Err(Ok(Error::Unauthorized))
    );
}
#[test]
fn result_event_emitted() {
    let (e, c, a) = setup();
    expired(e, &c, 1);
    c.record_result(&1, &hash(e, 7), &a.get(0).unwrap());
    assert!(!e.events().all().events().is_empty());
}
#[test]
fn recovery_moves_backward_and_audits() {
    let (e, c, a) = setup();
    expired(e, &c, 1);
    c.record_result(&1, &hash(e, 7), &a.get(0).unwrap());
    c.admin_recover(
        &1,
        &BallotState::Expired,
        &approvals(e, &a),
        &String::from_str(e, "bad tally"),
    );
    assert_eq!(c.get_ballot(&1).state, BallotState::Expired);
    assert_eq!(c.get_recovery_count(), 1);
    assert_eq!(c.get_recovery(&0).from_state, BallotState::ResultPublished);
}
#[test]
fn recovery_clears_result() {
    let (e, c, a) = setup();
    expired(e, &c, 1);
    c.record_result(&1, &hash(e, 7), &a.get(0).unwrap());
    c.admin_recover(
        &1,
        &BallotState::Expired,
        &approvals(e, &a),
        &String::from_str(e, "fix"),
    );
    assert_eq!(c.get_ballot(&1).result, None);
}
#[test]
fn recovery_cannot_move_forward() {
    let (e, c, a) = setup();
    active(&c, 1);
    assert_eq!(
        c.try_admin_recover(
            &1,
            &BallotState::Expired,
            &approvals(e, &a),
            &String::from_str(e, "no")
        ),
        Err(Ok(Error::RecoveryMustMoveBackward))
    );
}
#[test]
fn recovery_cannot_keep_state() {
    let (e, c, a) = setup();
    active(&c, 1);
    assert_eq!(
        c.try_admin_recover(
            &1,
            &BallotState::Active,
            &approvals(e, &a),
            &String::from_str(e, "no")
        ),
        Err(Ok(Error::RecoveryMustMoveBackward))
    );
}
#[test]
fn recovery_requires_three_approvers() {
    let (e, c, a) = setup();
    active(&c, 1);
    let two = Vec::from_array(e, [a.get(0).unwrap(), a.get(1).unwrap()]);
    assert_eq!(
        c.try_admin_recover(&1, &BallotState::Created, &two, &String::from_str(e, "no")),
        Err(Ok(Error::InvalidApprovers))
    );
}
#[test]
fn recovery_rejects_duplicate_approvers() {
    let (e, c, a) = setup();
    active(&c, 1);
    let x = a.get(0).unwrap();
    let dup = Vec::from_array(e, [x.clone(), x, a.get(1).unwrap()]);
    assert_eq!(
        c.try_admin_recover(&1, &BallotState::Created, &dup, &String::from_str(e, "no")),
        Err(Ok(Error::InvalidApprovers))
    );
}
#[test]
fn recovery_rejects_non_admin() {
    let (e, c, a) = setup();
    active(&c, 1);
    let bad = Vec::from_array(
        e,
        [a.get(0).unwrap(), a.get(1).unwrap(), Address::generate(e)],
    );
    assert_eq!(
        c.try_admin_recover(&1, &BallotState::Created, &bad, &String::from_str(e, "no")),
        Err(Ok(Error::Unauthorized))
    );
}
#[test]
fn recovery_requires_approver_signatures() {
    let (e, c, a) = setup();
    active(&c, 1);
    e.set_auths(&[]);
    assert!(c
        .try_admin_recover(
            &1,
            &BallotState::Created,
            &approvals(e, &a),
            &String::from_str(e, "unsigned")
        )
        .is_err());
}
#[test]
fn recovery_at_30_days_is_closed() {
    let (e, c, a) = setup();
    active(&c, 1);
    e.ledger().set_timestamp(START + RECOVERY_WINDOW);
    assert_eq!(
        c.try_admin_recover(
            &1,
            &BallotState::Created,
            &approvals(e, &a),
            &String::from_str(e, "late")
        ),
        Err(Ok(Error::RecoveryWindowClosed))
    );
}
#[test]
fn recovery_before_30_days_allowed() {
    let (e, c, a) = setup();
    active(&c, 1);
    e.ledger().set_timestamp(START + RECOVERY_WINDOW - 1);
    c.admin_recover(
        &1,
        &BallotState::Created,
        &approvals(e, &a),
        &String::from_str(e, "ok"),
    );
}
#[test]
fn recovery_rate_limit_is_ten() {
    let (e, c, a) = setup();
    let ap = approvals(e, &a);
    for id in 0..11 {
        active(&c, id);
        if id < 10 {
            c.admin_recover(&id, &BallotState::Created, &ap, &String::from_str(e, "fix"));
        }
    }
    assert_eq!(
        c.try_admin_recover(&10, &BallotState::Created, &ap, &String::from_str(e, "fix")),
        Err(Ok(Error::RecoveryRateLimited))
    );
}
#[test]
fn recovered_active_still_obeys_deadline() {
    let (e, c, a) = setup();
    expired(e, &c, 1);
    c.admin_recover(
        &1,
        &BallotState::Active,
        &approvals(e, &a),
        &String::from_str(e, "retry"),
    );
    assert_eq!(
        c.try_record_vote(&1, &hash(e, 1)),
        Err(Ok(Error::BallotExpired))
    );
}
#[test]
fn state_monitor_reports_valid() {
    let (_e, c, _a) = setup();
    ballot(&c, 1);
    assert!(c.state_is_valid(&1));
}
