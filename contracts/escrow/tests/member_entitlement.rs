//! `get_member_entitlement` (#385): a member's entitlement computed live from
//! the commitment's state, checked in every status and against what the
//! contract actually pays.
//!
//! The deal is `member_advances.rs`'s: 1,000,003 with two 15% tranches of
//! 150,000 and a 700,003 settlement, three members of 3,333 bps. At Rung 2
//! a member is owed floor(149,985 / 3) = 49,995 per tranche and 333,300 in
//! all; the settlement part is 333,300 - 2 × 49,995 = 233,310.

#![allow(dead_code)]

#[path = "common/mod.rs"]
mod common;

use common::*;
use harvestlock_escrow::{AllocationMember, Error, MemberEntitlement, PayoutRung, Status};
use soroban_sdk::testutils::{Address as _, EnvTestConfig};
use soroban_sdk::{Address, BytesN, Env, Vec};

const TOTAL: i128 = 1_000_003;
const SHARE: u32 = 3_333;
const ADVANCE_SHARE: i128 = 49_995;
const MEMBER_TOTAL: i128 = 333_300;
const SETTLEMENT_SHARE: i128 = MEMBER_TOTAL - 2 * ADVANCE_SHARE;

fn hash(env: &Env, n: u8) -> BytesN<32> {
    BytesN::from_array(env, &[n; 32])
}

/// A read-only view checked in many states: no ledger snapshot per world.
fn deal(rung: PayoutRung, margin_bps: u32) -> World {
    let env = Env::new_with_config(EnvTestConfig {
        capture_snapshot_at_drop: false,
    });
    env.mock_all_auths();
    world_in_with_terms(
        &env,
        Address::generate(&env),
        Address::generate(&env),
        Address::generate(&env),
        Terms {
            total_amount: TOTAL,
            ..Terms::new().payout(rung, margin_bps, 0)
        },
    )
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

/// Record the allocation, and at Rungs 2/3 commit its root.
fn setup(
    rung: PayoutRung,
) -> (
    World,
    std::vec::Vec<MemberLeaf>,
    std::vec::Vec<Vec<BytesN<32>>>,
) {
    let w = deal(rung, 0);
    let leaves = members(&w);
    let mut allocation = Vec::new(&w.env);
    for l in &leaves {
        allocation.push_back(AllocationMember {
            member_hash: l.member_hash.clone(),
            share_bps: l.share_bps,
        });
    }
    w.contract.set_allocation(&allocation);
    let (root, proofs) = allocation_tree(&w.env, &leaves);
    if rung != PayoutRung::Transparent {
        w.contract.set_allocation_root(&root);
    }
    (w, leaves, proofs)
}

fn view(w: &World, leaf: &MemberLeaf) -> MemberEntitlement {
    w.contract.get_member_entitlement(&leaf.member_hash)
}

fn claim(w: &World, leaf: &MemberLeaf, proof: &Vec<BytesN<32>>) -> i128 {
    w.contract
        .claim_share(&leaf.member_hash, &leaf.share_bps, &leaf.wallet, proof)
}

/// The properties every answer must have, whatever the status.
fn assert_consistent(e: &MemberEntitlement, at: &str) {
    assert!(e.advance_received >= 0, "{at}: advance {e:?}");
    assert!(e.projected_settlement_min >= 0, "{at}: min {e:?}");
    if let Some(max) = e.projected_settlement_max {
        assert!(max >= e.projected_settlement_min, "{at}: range {e:?}");
    }
    assert!(e.claimed >= 0, "{at}: claimed {e:?}");
    assert_eq!(e.share_bps, SHARE, "{at}");
}

// ===========================================================================
// Every status
// ===========================================================================

/// Drive a fresh commitment of `rung` to `target` and read the view there.
fn entitlement_in(rung: PayoutRung, target: Status) -> MemberEntitlement {
    let (w, leaves, _) = setup(rung);
    let c = &w.contract;
    match target {
        Status::Draft => {}
        Status::Locked => c.lock(),
        Status::Advance1Released => {
            c.lock();
            c.release_advance_1();
            c.claim_advance_1();
        }
        Status::CheckpointPassed => {
            c.lock();
            c.release_advance_1();
            c.claim_advance_1();
            c.mark_checkpoint();
        }
        Status::Advance2Released => {
            c.lock();
            c.release_advance_1();
            c.mark_checkpoint();
            c.release_advance_2();
        }
        Status::ReadyForDelivery => {
            w.drive_to_remainder_funded();
        }
        Status::Delivered => w.drive_to_delivered(),
        Status::Settled => {
            w.drive_to_delivered();
            c.settle();
        }
        Status::Cancelled => {
            c.lock();
            c.cancel();
        }
        Status::Defaulted => {
            c.lock();
            c.release_advance_1();
            c.claim_advance_1();
            c.mark_checkpoint();
            c.release_advance_2();
            c.ready_for_delivery();
            w.set_time(c.get_commitment().remainder_deadline + 1);
            c.expire_remainder_window();
        }
        Status::Forfeited => {
            c.lock();
            c.release_advance_1();
            c.claim_advance_1();
            w.advance(DELIVERY_WINDOW + 1);
            c.reclaim_on_nondelivery();
        }
        Status::Disputed => {
            w.drive_to_delivered();
            c.flag_dispute(&w.buyer, &None, &None);
        }
        Status::SettledBySplit => {
            w.drive_to_delivered();
            c.flag_dispute(&w.buyer, &None, &None);
            c.resolve_dispute_split(&5_000);
        }
    }
    assert_eq!(w.status(), target);
    view(&w, &leaves[0])
}

const EVERY_STATUS: [Status; 13] = [
    Status::Draft,
    Status::Locked,
    Status::Advance1Released,
    Status::CheckpointPassed,
    Status::Advance2Released,
    Status::ReadyForDelivery,
    Status::Delivered,
    Status::Settled,
    Status::Cancelled,
    Status::Defaulted,
    Status::Forfeited,
    Status::Disputed,
    Status::SettledBySplit,
];

#[test]
fn the_view_answers_in_every_status_at_every_rung() {
    for rung in [
        PayoutRung::Transparent,
        PayoutRung::MemberClaims,
        PayoutRung::DirectByDefault,
    ] {
        for status in EVERY_STATUS {
            let e = entitlement_in(rung, status);
            assert_consistent(&e, &std::format!("{rung:?} {status:?}"));
            assert_eq!(e.payout_rung, rung);
        }
    }
}

/// Once the commitment has ended the answer is a single figure, and before
/// that the range always has a known minimum.
#[test]
fn an_ended_commitment_has_an_exact_figure() {
    for status in [
        Status::Settled,
        Status::Cancelled,
        Status::Defaulted,
        Status::Forfeited,
        Status::SettledBySplit,
    ] {
        let e = entitlement_in(PayoutRung::MemberClaims, status);
        assert_eq!(
            e.projected_settlement_max,
            Some(e.projected_settlement_min),
            "{status:?}"
        );
    }
}

// ===========================================================================
// Figures against payouts
// ===========================================================================

/// Rung 2 through a whole season: each figure is what the contract then pays.
#[test]
fn the_figures_match_what_the_member_is_paid() {
    let (w, leaves, proofs) = setup(PayoutRung::MemberClaims);
    let c = &w.contract;

    // Draft: nothing received; the range covers everything from a lapsed
    // deal to the best grade. Best: 1,000,003 paid as one payment would give
    // floor(999,902 / 3) = 333,300, plus one unit of rounding per tranche.
    let e = view(&w, &leaves[0]);
    assert_eq!(e.advance_received, 0);
    assert_eq!(e.projected_settlement_min, 0);
    assert_eq!(e.projected_settlement_max, Some(MEMBER_TOTAL + 2));

    c.lock();
    c.release_advance_1();
    c.claim_advance_1();
    let e = view(&w, &leaves[0]);
    assert_eq!(e.advance_received, ADVANCE_SHARE);
    // Tranche 2 is still to come: the rest, 850,003, paid as one payment
    // would give floor((149,985 + 849,917) / 3) - 49,995 = 283,305, plus one
    // unit of rounding for the one advance still claimable.
    assert_eq!(e.projected_settlement_max, Some(283_306));
    assert_eq!(claim(&w, &leaves[0], &proofs[0]), e.advance_received);
    assert_eq!(view(&w, &leaves[0]).claimed, ADVANCE_SHARE);

    c.mark_checkpoint();
    c.release_advance_2();
    c.claim_advance_2();
    c.ready_for_delivery();
    c.fund_remainder();
    let before = view(&w, &leaves[1]);
    assert_eq!(before.advance_received, 2 * ADVANCE_SHARE);
    c.confirm_delivery(&CONTRACTED_QUANTITY, &FULL_PRICE_GRADE);

    // Delivered, every tranche resolved: exact, and inside the range above.
    let e = view(&w, &leaves[1]);
    assert_eq!(e.projected_settlement_min, SETTLEMENT_SHARE);
    assert_eq!(e.projected_settlement_max, Some(SETTLEMENT_SHARE));
    assert!(before.projected_settlement_min <= SETTLEMENT_SHARE);
    assert!(before.projected_settlement_max.unwrap() >= SETTLEMENT_SHARE);

    c.settle();
    let e = view(&w, &leaves[1]);
    assert_eq!(e.projected_settlement_min, SETTLEMENT_SHARE);
    assert_eq!(e.claimed, 0);
    assert_eq!(
        claim(&w, &leaves[1], &proofs[1]),
        e.advance_received + e.projected_settlement_min
    );
    assert_eq!(view(&w, &leaves[1]).claimed, MEMBER_TOTAL);

    // The early claimer is owed the rest.
    let e = view(&w, &leaves[0]);
    assert_eq!(
        claim(&w, &leaves[0], &proofs[0]),
        e.advance_received + e.projected_settlement_min - e.claimed
    );
}

/// Before delivery the range is bounded by the grade schedule: the best grade
/// gives the maximum, and a delivery at a lower grade lands inside it.
#[test]
fn the_range_before_delivery_is_bounded_by_the_grade_schedule() {
    // Grade 2 pays 75%: the cooperative's side gets floor(1,000,003 × 7,500 /
    // 10,000) = 750,002 in all, 450,002 of it at settlement. The members'
    // part of that is floor(450,002 × 9,999 / 10,000) = 449,956, so the
    // pool totals 299,970 + 449,956 = 749,926 and a member is owed
    // floor(749,926 / 3) = 249,975, of which 249,975 - 99,990 = 149,985 is
    // the settlement part.
    let (w, leaves, _) = setup(PayoutRung::MemberClaims);
    w.drive_to_remainder_funded();
    let before = view(&w, &leaves[0]);
    assert_eq!(before.projected_settlement_max, Some(SETTLEMENT_SHARE));
    w.contract.confirm_delivery(&CONTRACTED_QUANTITY, &2);
    let after = view(&w, &leaves[0]);
    assert_eq!(after.projected_settlement_min, 149_985);
    assert_eq!(after.projected_settlement_max, Some(149_985));
    assert!(before.projected_settlement_min <= 149_985);
    w.contract.settle();
    let settled = view(&w, &leaves[0]);
    assert_eq!(settled.projected_settlement_min, 149_985);
    assert_eq!(
        settled.advance_received + settled.projected_settlement_min,
        249_975
    );
}

/// Rung 1 pays nothing on chain: the figures are what the cooperative owes
/// the member off chain, and `claimed` stays 0.
#[test]
fn rung_1_reports_what_the_cooperative_owes() {
    let (w, leaves, _) = setup(PayoutRung::Transparent);
    w.drive_to_delivered();
    w.contract.settle();
    let e = view(&w, &leaves[0]);
    assert_eq!(e.payout_rung, PayoutRung::Transparent);
    assert_eq!(e.advance_received, 2 * ADVANCE_SHARE);
    assert_eq!(e.projected_settlement_min, SETTLEMENT_SHARE);
    assert_eq!(e.projected_settlement_max, Some(SETTLEMENT_SHARE));
    assert_eq!(e.claimed, 0);
}

/// Rung 3 with a 5% margin matches what a push or claim pays: each tranche
/// leaves the members 142,500 and the settlement 665,003, so a member is
/// owed floor(950,003 / 3) = 316,667, of which floor(285,000 / 3) = 95,000
/// came from the advances.
#[test]
fn rung_3_figures_follow_the_margin() {
    let w = deal(PayoutRung::DirectByDefault, 500);
    let leaves = members(&w);
    let mut allocation = Vec::new(&w.env);
    for l in &leaves {
        allocation.push_back(AllocationMember {
            member_hash: l.member_hash.clone(),
            share_bps: l.share_bps,
        });
    }
    w.contract.set_allocation(&allocation);
    let (root, proofs) = allocation_tree(&w.env, &leaves);
    w.contract.set_allocation_root(&root);
    w.drive_to_delivered();
    w.contract.settle();
    let e = view(&w, &leaves[2]);
    assert_eq!(e.advance_received, 95_000);
    assert_eq!(e.projected_settlement_min, 316_667 - 95_000);
    assert_eq!(claim(&w, &leaves[2], &proofs[2]), 316_667);
}

/// An advance is claimable up to and including its deadline, so at that
/// instant it still counts towards the rounding allowance: the best case is
/// all 1,000,003 paid to the cooperative's side, floor(999,902 / 3) =
/// 333,300 for the member, plus a unit for each of the two tranches.
#[test]
fn an_advance_at_its_deadline_is_still_to_come() {
    let (w, leaves, _) = setup(PayoutRung::MemberClaims);
    w.contract.lock();
    w.contract.release_advance_1();
    w.set_time(w.contract.get_commitment().advance1_deadline);
    let e = view(&w, &leaves[0]);
    assert_eq!(e.advance_received, 0);
    assert_eq!(e.projected_settlement_max, Some(MEMBER_TOTAL + 2));
}

/// A second later the unclaimed advance has lapsed: it is no longer a
/// payment still to come. The best case is now the other 850,003 paid to the
/// cooperative's side, floor(849,917 / 3) = 283,305 for the member, plus a
/// unit for the second tranche alone.
#[test]
fn an_advance_past_its_deadline_no_longer_counts() {
    let (w, leaves, _) = setup(PayoutRung::MemberClaims);
    w.contract.lock();
    w.contract.release_advance_1();
    w.set_time(w.contract.get_commitment().advance1_deadline + 1);
    let e = view(&w, &leaves[0]);
    assert_eq!(e.advance_received, 0);
    assert_eq!(e.projected_settlement_max, Some(283_305 + 1));
}

#[test]
fn an_unknown_member_or_a_missing_allocation_is_an_error_not_a_panic() {
    let (w, _, _) = setup(PayoutRung::MemberClaims);
    assert_eq!(
        w.contract.try_get_member_entitlement(&hash(&w.env, 99)),
        Err(Ok(Error::MemberNotInAllocation))
    );
    let bare = deal(PayoutRung::Transparent, 0);
    assert_eq!(
        bare.contract
            .try_get_member_entitlement(&hash(&bare.env, 1)),
        Err(Ok(Error::AllocationNotSet))
    );
}
