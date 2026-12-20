//! Advance tranches paid per member (#384, `docs/transparency-ladder.md` §7a).
//!
//! With an allocation root, claiming an advance no longer sends the whole
//! tranche to the cooperative. The members' part stays in the contract, split
//! by the same rule as the settlement, and each member pulls it with the
//! same `claim_share` they use after settlement. The pool is one running
//! total, so conservation holds across the whole season.
//!
//! Every expected amount is worked out by hand in the comment beside it, from
//! the deal below, not re-derived with the contract's own helpers.

#![allow(dead_code)]

#[path = "common/mod.rs"]
mod common;

use common::*;
use harvestlock_escrow::{
    AllocationMember, DataKey, Error, MemberAdvanceFunded, MemberShare, PayoutRung, Status,
    TrancheClaimed,
};
use soroban_sdk::testutils::storage::Persistent as _;
use soroban_sdk::testutils::{Address as _, Events as _};
use soroban_sdk::{Address, BytesN, Env, Vec};

/// One million and three: every split below has a remainder.
const TOTAL: i128 = 1_000_003;
/// Each 15% tranche: floor(1,000,003 × 1,500 / 10,000) = 150,000.
const TRANCHE: i128 = 150_000;
/// Three members of 3,333 bps each: 9,999 of 10,000 bps allocated.
const SHARE: u32 = 3_333;
/// Rung 2, per tranche: the members' part is floor(150,000 × 9,999 / 10,000)
/// = 149,985 and the cooperative is paid the other 15.
const ADVANCE_PART: i128 = 149_985;
/// A member's share of one tranche: floor(149,985 × 3,333 / 9,999) = 49,995.
const ADVANCE_SHARE: i128 = 49_995;
/// The settlement, 700,003, gives the members floor(700,003 × 9,999 /
/// 10,000) = 699,932, so the pool is funded 2 × 149,985 + 699,932 = 999,902
/// and each member is owed floor(999,902 / 3) = 333,300 in all.
const MEMBER_TOTAL: i128 = 333_300;

fn hash(env: &Env, n: u8) -> BytesN<32> {
    BytesN::from_array(env, &[n; 32])
}

fn deal(rung: PayoutRung, margin_bps: u32) -> World {
    world_with_terms(Terms {
        total_amount: TOTAL,
        ..Terms::new().payout(rung, margin_bps, 0)
    })
}

fn members(w: &World) -> std::vec::Vec<MemberLeaf> {
    (1..=3u8)
        .map(|n| MemberLeaf {
            member_hash: hash(&w.env, n),
            share_bps: SHARE,
            wallet: Address::generate(&w.env),
        })
        .collect()
}

fn record(w: &World, leaves: &[MemberLeaf]) {
    let mut allocation = Vec::new(&w.env);
    for l in leaves {
        allocation.push_back(AllocationMember {
            member_hash: l.member_hash.clone(),
            share_bps: l.share_bps,
        });
    }
    w.contract.set_allocation(&allocation);
}

/// Record the allocation and commit its root.
fn commit(w: &World, leaves: &[MemberLeaf]) -> std::vec::Vec<Vec<BytesN<32>>> {
    record(w, leaves);
    let (root, proofs) = allocation_tree(&w.env, leaves);
    w.contract.set_allocation_root(&root);
    proofs
}

fn claim(w: &World, leaf: &MemberLeaf, proof: &Vec<BytesN<32>>) -> i128 {
    w.contract
        .claim_share(&leaf.member_hash, &leaf.share_bps, &leaf.wallet, proof)
}

fn try_claim(w: &World, leaf: &MemberLeaf, proof: &Vec<BytesN<32>>) -> Result<i128, Error> {
    match w
        .contract
        .try_claim_share(&leaf.member_hash, &leaf.share_bps, &leaf.wallet, proof)
    {
        Ok(Ok(amount)) => Ok(amount),
        Err(Ok(e)) => Err(e),
        other => panic!("unexpected result {other:?}"),
    }
}

fn emitted(w: &World, expected: impl soroban_sdk::Event) -> bool {
    let want = expected.to_xdr(&w.env, &w.contract.address);
    w.env
        .events()
        .all()
        .filter_by_contract(&w.contract.address)
        .events()
        .iter()
        .any(|e| e == &want)
}

fn pool_remaining(w: &World) -> i128 {
    w.contract.get_member_pool().map_or(0, |p| p.remaining)
}

/// From `Locked` with tranche 1 claimed to `Delivered` at full grade.
fn finish_to_delivered(w: &World) {
    w.contract.mark_checkpoint();
    w.contract.release_advance_2();
    w.contract.claim_advance_2();
    w.contract.ready_for_delivery();
    w.contract.fund_remainder();
    w.contract
        .confirm_delivery(&CONTRACTED_QUANTITY, &FULL_PRICE_GRADE);
}

fn close_window(w: &World) {
    let deadline = w.contract.get_member_pool().unwrap().claim_deadline;
    w.set_time(deadline + 1);
}

// ===========================================================================
// The tranche claim itself
// ===========================================================================

/// Rung 2: claiming tranche 1 pays the cooperative 15 and keeps 149,985 for
/// the members, announced by `MemberAdvanceFunded` ahead of the unchanged
/// `TrancheClaimed`.
#[test]
fn an_advance_holds_the_members_part_and_pays_the_cooperative_the_rest() {
    let w = deal(PayoutRung::MemberClaims, 0);
    commit(&w, &members(&w));
    w.contract.lock();
    w.contract.release_advance_1();

    let coop_before = w.token.balance(&w.cooperative);
    let escrow_before = w.token.balance(&w.contract.address);
    w.contract.claim_advance_1();

    // The test host keeps only the last invocation's events: check them first.
    assert!(emitted(
        &w,
        MemberAdvanceFunded {
            tranche: 1,
            amount: ADVANCE_PART,
            pool_funded: ADVANCE_PART,
        }
    ));
    // The tranche's own event still reports the tranche, which the
    // settlement and receivable arithmetic count as claimed.
    assert!(emitted(
        &w,
        TrancheClaimed {
            tranche: 1,
            to: w.cooperative.clone(),
            amount: TRANCHE,
        }
    ));
    assert_eq!(
        w.token.balance(&w.cooperative) - coop_before,
        TRANCHE - ADVANCE_PART
    );
    assert_eq!(pool_remaining(&w), ADVANCE_PART);
    // Only the cooperative's 15 left the contract.
    assert_eq!(
        escrow_before - w.token.balance(&w.contract.address),
        TRANCHE - ADVANCE_PART
    );
    assert_eq!(w.contract.quote_share(&SHARE), ADVANCE_SHARE);
}

/// Rung 1 is untouched: the whole tranche goes to the cooperative and no
/// pool appears.
#[test]
fn rung_1_advances_still_pay_the_cooperative_the_whole_tranche() {
    let w = deal(PayoutRung::Transparent, 0);
    record(&w, &members(&w));
    w.contract.lock();
    w.contract.release_advance_1();
    let coop_before = w.token.balance(&w.cooperative);
    w.contract.claim_advance_1();
    assert_eq!(w.token.balance(&w.cooperative) - coop_before, TRANCHE);
    assert_eq!(w.contract.get_member_pool(), None);
}

/// Rung 3 with a 5% margin: the cooperative keeps floor(150,000 × 500 /
/// 10,000) = 7,500 of each tranche and the members get the other 142,500.
#[test]
fn rung_3_advances_pay_the_cooperative_only_its_margin() {
    let w = deal(PayoutRung::DirectByDefault, 500);
    commit(&w, &members(&w));
    w.contract.lock();
    w.contract.release_advance_1();
    let coop_before = w.token.balance(&w.cooperative);
    w.contract.claim_advance_1();
    assert_eq!(w.token.balance(&w.cooperative) - coop_before, 7_500);
    assert_eq!(pool_remaining(&w), 142_500);
}

/// The two fixed tranches split exactly alike (`tranche_differential.rs`'s
/// property, for the member split), and so do `claim_all_open_tranches` and
/// a consented extra tranche claimed with `claim_advance(3)`.
#[test]
fn every_way_of_claiming_a_tranche_splits_it_the_same() {
    // Both fixed tranches, claimed one at a time.
    let one_at_a_time = deal(PayoutRung::MemberClaims, 0);
    commit(&one_at_a_time, &members(&one_at_a_time));
    one_at_a_time.contract.lock();
    one_at_a_time.contract.release_advance_1();
    let before = one_at_a_time.token.balance(&one_at_a_time.cooperative);
    one_at_a_time.contract.claim_advance_1();
    let first = one_at_a_time.token.balance(&one_at_a_time.cooperative) - before;
    one_at_a_time.contract.mark_checkpoint();
    one_at_a_time.contract.release_advance_2();
    let before = one_at_a_time.token.balance(&one_at_a_time.cooperative);
    one_at_a_time.contract.claim_advance_2();
    assert!(emitted(
        &one_at_a_time,
        MemberAdvanceFunded {
            tranche: 2,
            amount: ADVANCE_PART,
            pool_funded: 2 * ADVANCE_PART,
        }
    ));
    let second = one_at_a_time.token.balance(&one_at_a_time.cooperative) - before;
    assert_eq!(first, second);

    // Both at once.
    let batched = deal(PayoutRung::MemberClaims, 0);
    commit(&batched, &members(&batched));
    batched.contract.lock();
    batched.contract.release_advance_1();
    batched.contract.mark_checkpoint();
    batched.contract.release_advance_2();
    let before = batched.token.balance(&batched.cooperative);
    batched.contract.claim_all_open_tranches();
    assert_eq!(
        batched.token.balance(&batched.cooperative) - before,
        first + second
    );
    assert_eq!(pool_remaining(&batched), pool_remaining(&one_at_a_time));

    // A consented 10% tranche: floor(1,000,003 × 1,000 / 10,000) = 100,000,
    // of which floor(100,000 × 9,999 / 10,000) = 99,990 stays for members.
    let extra = deal(PayoutRung::MemberClaims, 0);
    commit(&extra, &members(&extra));
    extra.contract.lock();
    let n = extra.contract.add_tranche(&1_000, &WINDOW);
    let before = extra.token.balance(&extra.cooperative);
    extra.contract.claim_advance(&n);
    assert!(emitted(
        &extra,
        MemberAdvanceFunded {
            tranche: n,
            amount: 99_990,
            pool_funded: 99_990,
        }
    ));
    assert_eq!(extra.token.balance(&extra.cooperative) - before, 10);
}

// ===========================================================================
// Claiming advance shares
// ===========================================================================

/// A member claims their share of each advance as it is funded and the rest
/// after settlement, and ends with exactly what a member who waited gets.
/// Members, cooperative and the final sweep account for every unit.
#[test]
fn a_member_claims_each_advance_as_it_is_funded_and_the_rest_after_settlement() {
    let w = deal(PayoutRung::MemberClaims, 0);
    let leaves = members(&w);
    let proofs = commit(&w, &leaves);
    let coop_start = w.token.balance(&w.cooperative);
    w.contract.lock();

    // Nothing is funded yet.
    assert_eq!(
        try_claim(&w, &leaves[0], &proofs[0]),
        Err(Error::InvalidState)
    );

    w.contract.release_advance_1();
    w.contract.claim_advance_1();
    assert_eq!(claim(&w, &leaves[0], &proofs[0]), ADVANCE_SHARE);
    // Nothing new since: refused, and the member is not marked as done.
    assert_eq!(
        try_claim(&w, &leaves[0], &proofs[0]),
        Err(Error::NothingToClaim)
    );
    assert!(!w.contract.has_claimed(&leaves[0].member_hash));

    w.contract.mark_checkpoint();
    w.contract.release_advance_2();
    w.contract.claim_advance_2();
    // floor(299,970 / 3) = 99,990, less the 49,995 already paid.
    assert_eq!(claim(&w, &leaves[0], &proofs[0]), ADVANCE_SHARE);

    w.contract.ready_for_delivery();
    w.contract.fund_remainder();
    w.contract
        .confirm_delivery(&CONTRACTED_QUANTITY, &FULL_PRICE_GRADE);
    w.contract.settle();

    // The early claimer gets the rest; the others claim once.
    assert_eq!(
        claim(&w, &leaves[0], &proofs[0]),
        MEMBER_TOTAL - 2 * ADVANCE_SHARE
    );
    assert!(w.contract.has_claimed(&leaves[0].member_hash));
    assert_eq!(
        try_claim(&w, &leaves[0], &proofs[0]),
        Err(Error::MemberAlreadyClaimed)
    );
    assert_eq!(claim(&w, &leaves[1], &proofs[1]), MEMBER_TOTAL);
    assert_eq!(claim(&w, &leaves[2], &proofs[2]), MEMBER_TOTAL);
    for l in &leaves {
        assert_eq!(w.token.balance(&l.wallet), MEMBER_TOTAL);
    }

    close_window(&w);
    // 999,902 - 3 × 333,300 = 2 units of rounding remainder.
    assert_eq!(w.contract.sweep_member_pool(), 2);
    assert_eq!(w.token.balance(&w.contract.address), 0);
    // 15 + 15 from the advances, 71 from the settlement, 2 swept.
    assert_eq!(
        w.token.balance(&w.cooperative) - coop_start,
        15 + 15 + 71 + 2
    );
    assert_eq!(3 * MEMBER_TOTAL + 15 + 15 + 71 + 2, TOTAL);
}

/// A member's advance share does not depend on whether, or in what order,
/// the others claimed theirs early.
#[test]
fn early_claims_change_no_member_total() {
    let mut totals: std::vec::Vec<std::vec::Vec<i128>> = std::vec::Vec::new();
    for early in [
        [false, false, false],
        [true, false, true],
        [false, true, false],
    ] {
        let w = deal(PayoutRung::MemberClaims, 0);
        let leaves = members(&w);
        let proofs = commit(&w, &leaves);
        w.contract.lock();
        w.contract.release_advance_1();
        w.contract.claim_advance_1();
        for (i, l) in leaves.iter().enumerate().rev() {
            if early[i] {
                claim(&w, l, &proofs[i]);
            }
        }
        finish_to_delivered(&w);
        w.contract.settle();
        for (i, l) in leaves.iter().enumerate() {
            claim(&w, l, &proofs[i]);
        }
        totals.push(leaves.iter().map(|l| w.token.balance(&l.wallet)).collect());
    }
    for t in &totals {
        assert_eq!(t, &std::vec![MEMBER_TOTAL; 3]);
    }
}

/// Rung 3: a push after an early claim pays only the rest. No margin, so the
/// members get all 1,000,003: floor(1,000,003 / 3) = 333,334 each, of which
/// floor(150,000 / 3) = 50,000 came from tranche 1.
#[test]
fn a_push_pays_a_member_who_claimed_early_only_the_rest() {
    let w = deal(PayoutRung::DirectByDefault, 0);
    let leaves = members(&w);
    let proofs = commit(&w, &leaves);
    w.contract
        .bind_member_wallet(&leaves[0].member_hash, &leaves[0].wallet);
    w.contract.lock();
    w.contract.release_advance_1();
    w.contract.claim_advance_1();
    assert_eq!(claim(&w, &leaves[0], &proofs[0]), 50_000);
    finish_to_delivered(&w);
    w.contract.settle();

    let mut page = Vec::new(&w.env);
    page.push_back(MemberShare {
        member_hash: leaves[0].member_hash.clone(),
        share_bps: SHARE,
        wallet: leaves[0].wallet.clone(),
        proof: proofs[0].clone(),
    });
    assert_eq!(w.contract.push_shares(&page), 1);
    assert_eq!(w.token.balance(&leaves[0].wallet), 333_334);
    // Pushing again pays nothing more.
    assert_eq!(w.contract.push_shares(&page), 0);
}

// ===========================================================================
// A commitment that ends without settling
// ===========================================================================

/// A default after an advance: the default sweep pays the cooperative the
/// deal's principal and leaves the members' part of the advance where it is.
/// The members keep a full claim window from the default, and the sweep of
/// what they leave works in any ended status.
#[test]
fn a_default_after_an_advance_leaves_the_members_part_claimable() {
    let w = deal(PayoutRung::MemberClaims, 0);
    let leaves = members(&w);
    let proofs = commit(&w, &leaves);
    w.contract.lock();
    w.contract.release_advance_1();
    w.contract.claim_advance_1();
    // Members may not sweep or be swept while the deal is live.
    assert_eq!(
        w.contract.try_sweep_member_pool(),
        Err(Ok(Error::InvalidState))
    );
    w.contract.mark_checkpoint();
    w.contract.release_advance_2();
    w.contract.ready_for_delivery();

    // Long after tranche 1's own window, the buyer never funds the remainder.
    let deadline = w.contract.get_commitment().remainder_deadline;
    w.set_time(deadline + 1);
    let coop_before = w.token.balance(&w.cooperative);
    w.contract.expire_remainder_window();
    assert_eq!(w.status(), Status::Defaulted);

    // The deposit was 300,000; tranche 1 paid the cooperative 15 and kept
    // 149,985 for members. The sweep pays the other 150,000, not the pool.
    assert_eq!(w.token.balance(&w.cooperative) - coop_before, TRANCHE);
    assert_eq!(w.token.balance(&w.contract.address), ADVANCE_PART);
    let pool = w.contract.get_member_pool().unwrap();
    assert_eq!(pool.claim_deadline, w.now() + WINDOW);

    // A claim in an ended commitment is final.
    assert_eq!(claim(&w, &leaves[0], &proofs[0]), ADVANCE_SHARE);
    assert!(w.contract.has_claimed(&leaves[0].member_hash));
    assert_eq!(claim(&w, &leaves[1], &proofs[1]), ADVANCE_SHARE);

    assert_eq!(
        w.contract.try_sweep_member_pool(),
        Err(Ok(Error::ClaimWindowOpen))
    );
    close_window(&w);
    assert_eq!(
        try_claim(&w, &leaves[2], &proofs[2]),
        Err(Error::ClaimWindowClosed)
    );
    // 149,985 / 3 divides exactly, so the sweep is the unclaimed share.
    assert_eq!(w.contract.sweep_member_pool(), ADVANCE_SHARE);
    assert_eq!(w.token.balance(&w.contract.address), 0);
}

/// Forfeiture refunds the buyer the principal, never the members' part.
#[test]
fn a_forfeiture_refunds_the_buyer_without_touching_the_members_part() {
    let w = deal(PayoutRung::MemberClaims, 0);
    let leaves = members(&w);
    let proofs = commit(&w, &leaves);
    w.contract.lock();
    w.contract.release_advance_1();
    w.contract.claim_advance_1();
    w.advance(DELIVERY_WINDOW + 1);
    let buyer_before = w.token.balance(&w.buyer);
    w.contract.reclaim_on_nondelivery();
    assert_eq!(w.status(), Status::Forfeited);
    // 300,000 deposited, 150,000 claimed as tranche 1: the buyer gets 150,000.
    assert_eq!(w.token.balance(&w.buyer) - buyer_before, TRANCHE);
    assert_eq!(pool_remaining(&w), ADVANCE_PART);
    assert_eq!(claim(&w, &leaves[2], &proofs[2]), ADVANCE_SHARE);
}

// ===========================================================================
// Boundaries and storage
// ===========================================================================

/// After the end, `claim_deadline` itself is the last instant a claim is
/// accepted; one second later it is refused.
#[test]
fn the_claim_deadline_is_inclusive() {
    let w = deal(PayoutRung::MemberClaims, 0);
    let leaves = members(&w);
    let proofs = commit(&w, &leaves);
    w.contract.lock();
    w.contract.release_advance_1();
    w.contract.claim_advance_1();
    finish_to_delivered(&w);
    w.contract.settle();
    let deadline = w.contract.get_member_pool().unwrap().claim_deadline;
    w.set_time(deadline);
    assert_eq!(claim(&w, &leaves[0], &proofs[0]), MEMBER_TOTAL);
    w.set_time(deadline + 1);
    assert_eq!(
        try_claim(&w, &leaves[1], &proofs[1]),
        Err(Error::ClaimWindowClosed)
    );
}

/// What a claim writes lives as long as the network allows
/// (`docs/storage-ttl.md`): the paid total of an early claim and the marker
/// of a final one.
#[test]
fn claim_records_live_as_long_as_the_network_allows() {
    let w = deal(PayoutRung::MemberClaims, 0);
    let leaves = members(&w);
    let proofs = commit(&w, &leaves);
    let ttl = |key: DataKey| {
        w.env.as_contract(&w.contract.address, || {
            let storage = w.env.storage();
            (storage.persistent().get_ttl(&key), storage.max_ttl())
        })
    };
    w.contract.lock();
    w.contract.release_advance_1();
    w.contract.claim_advance_1();
    claim(&w, &leaves[0], &proofs[0]);
    let (paid, max_ttl) = ttl(DataKey::MemberPaid(leaves[0].member_hash.clone()));
    assert_eq!(paid, max_ttl);

    finish_to_delivered(&w);
    w.contract.settle();
    claim(&w, &leaves[1], &proofs[1]);
    let (claimed, max_ttl) = ttl(DataKey::MemberClaimed(leaves[1].member_hash.clone()));
    assert_eq!(claimed, max_ttl);
}

/// An allocation whose shares are all zero leaves the members nothing to
/// hold, even at Rung 3 where the cooperative keeps only its margin: the
/// whole tranche goes to the cooperative and no pool is opened.
#[test]
fn a_zero_share_allocation_holds_nothing_back() {
    let w = deal(PayoutRung::DirectByDefault, 500);
    let leaves: std::vec::Vec<MemberLeaf> = (1..=2u8)
        .map(|n| MemberLeaf {
            member_hash: hash(&w.env, n),
            share_bps: 0,
            wallet: Address::generate(&w.env),
        })
        .collect();
    commit(&w, &leaves);
    w.contract.lock();
    w.contract.release_advance_1();
    let coop_before = w.token.balance(&w.cooperative);
    w.contract.claim_advance_1();
    assert_eq!(w.token.balance(&w.cooperative) - coop_before, TRANCHE);
    assert_eq!(w.contract.get_member_pool(), None);
}
