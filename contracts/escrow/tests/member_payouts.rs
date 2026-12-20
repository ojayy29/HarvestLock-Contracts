//! Member payouts on the transparency ladder (#376–#379), on top of the
//! Rung 2 pool and claims from #388/#389 (`docs/transparency-ladder.md`).
//!
//! - #376: the allocation root — proofs at 1, 2, 3, 200 and 1,000 members,
//!   tampering, and on-chain claims against a 200-member root.
//! - #377: the rounding remainder, disclosed by `AllocationRemainder`.
//! - #378: the rung fixed at `initialize`, Rung 3's cooperative margin, the
//!   `push_shares` crank and the cooperative fallback.
//! - #379: `bind_member_wallet`, the Rung 3 push opt-in.
//!
//! Expected amounts are literals worked out by hand from the deal below (see
//! `docs/0003-lifecycle-narrative.md` §13), not re-derived here with the
//! contract's own formulas.

#![allow(dead_code)]

#[path = "common/mod.rs"]
mod common;

use common::*;
use harvestlock_escrow::{
    allocation_leaf, allocation_root_from_proof, AllocationMember, AllocationRemainder, DataKey,
    Error, MemberPoolSwept, MemberShare, MemberWalletBound, PayoutRung, ShareClaimed, SharePushed,
    ShareToCooperative, MAX_PUSH_SHARES,
};
use soroban_sdk::testutils::{
    storage::Persistent as _, Address as _, Events as _, Ledger as _, MockAuth,
};
use soroban_sdk::{contract, contractimpl, Address, BytesN, Env, Event as _, IntoVal, String, Vec};

/// A deal whose settlement payment is odd, so every split has a remainder.
const TOTAL: i128 = 1_000_003;
/// What `settle` owes the cooperative at full delivery: `TOTAL` less the two
/// 15% advances (`150,000` each, floored) already claimed.
const SETTLEMENT: i128 = 700_003;
/// Three members of 3,333 bps each: 99.99% of the payment is allocated.
///
/// Since #384 the advances are split by the same rule as the settlement, so
/// a member's share is of all three payments. In Rung 3 with no margin the
/// members get everything, 1,000,003, and each is paid floor(1,000,003 ×
/// 3,333 / 9,999) = floor(333,334.33) = 333,334; with a 5% margin, 316,667.
const SHARE: u32 = 3_333;

/// A contract wallet (`C...`): a member's wallet may be a contract.
#[contract]
pub struct ContractWallet;

#[contractimpl]
impl ContractWallet {
    pub fn ping(_env: Env) {}
}

fn hash(env: &Env, n: u8) -> BytesN<32> {
    BytesN::from_array(env, &[n; 32])
}

fn deal(rung: PayoutRung, margin_bps: u32, cooldown: u64) -> World {
    world_with_terms(Terms {
        total_amount: TOTAL,
        ..Terms::new().payout(rung, margin_bps, cooldown)
    })
}

/// Record `leaves` as the allocation and commit their root (Rung 2/3).
fn commit(w: &World, leaves: &[MemberLeaf]) -> std::vec::Vec<Vec<BytesN<32>>> {
    let mut allocation = Vec::new(&w.env);
    for l in leaves {
        allocation.push_back(AllocationMember {
            member_hash: l.member_hash.clone(),
            share_bps: l.share_bps,
        });
    }
    w.contract.set_allocation(&allocation);
    let (root, proofs) = allocation_tree(&w.env, leaves);
    w.contract.set_allocation_root(&root);
    proofs
}

/// Three members of `SHARE` bps; member 2 has no wallet of their own, so the
/// cooperative committed its own address as theirs (the Rung 3 fallback).
fn three_members(w: &World) -> std::vec::Vec<MemberLeaf> {
    std::vec![
        MemberLeaf {
            member_hash: hash(&w.env, 1),
            share_bps: SHARE,
            wallet: Address::generate(&w.env),
        },
        MemberLeaf {
            member_hash: hash(&w.env, 2),
            share_bps: SHARE,
            wallet: w.cooperative.clone(),
        },
        MemberLeaf {
            member_hash: hash(&w.env, 3),
            share_bps: SHARE,
            wallet: Address::generate(&w.env),
        },
    ]
}

fn entry(leaf: &MemberLeaf, proof: &Vec<BytesN<32>>) -> MemberShare {
    MemberShare {
        member_hash: leaf.member_hash.clone(),
        share_bps: leaf.share_bps,
        wallet: leaf.wallet.clone(),
        proof: proof.clone(),
    }
}

fn entries(env: &Env, items: &[MemberShare]) -> Vec<MemberShare> {
    let mut v = Vec::new(env);
    for e in items {
        v.push_back(e.clone());
    }
    v
}

fn claim(w: &World, leaf: &MemberLeaf, proof: &Vec<BytesN<32>>) -> i128 {
    w.contract
        .claim_share(&leaf.member_hash, &leaf.share_bps, &leaf.wallet, proof)
}

fn close_window(w: &World) {
    let deadline = w.contract.get_member_pool().unwrap().claim_deadline;
    w.env.ledger().set_timestamp(deadline + 1);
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

// ===========================================================================
// #378 — the rung, fixed at initialize, on the same deal
// ===========================================================================

/// Rung 1: one lump sum, and no root can be committed.
#[test]
fn rung_1_pays_the_cooperative_its_whole_settlement() {
    let w = deal(PayoutRung::Transparent, 0, 0);
    let leaves = three_members(&w);
    let mut allocation = Vec::new(&w.env);
    for l in &leaves {
        allocation.push_back(AllocationMember {
            member_hash: l.member_hash.clone(),
            share_bps: l.share_bps,
        });
    }
    w.contract.set_allocation(&allocation);
    let (root, _) = allocation_tree(&w.env, &leaves);
    assert_eq!(
        w.contract.try_set_allocation_root(&root),
        Err(Ok(Error::PayoutRungMismatch))
    );
    w.drive_to_delivered();
    let before = w.token.balance(&w.cooperative);
    w.contract.settle();
    assert_eq!(w.token.balance(&w.cooperative) - before, SETTLEMENT);
    assert_eq!(w.contract.get_member_pool(), None);
}

/// Rung 2: the allocated 99.99% is held for the members; each pulls theirs.
#[test]
fn rung_2_holds_the_allocated_share_for_member_claims() {
    let w = deal(PayoutRung::MemberClaims, 0, 0);
    let leaves = three_members(&w);
    let proofs = commit(&w, &leaves);
    w.drive_to_delivered();
    let before = w.token.balance(&w.cooperative);
    w.contract.settle();

    // Settlement part = floor(700,003 × 9,999 / 10,000) = floor(699,932.9997);
    // each advance added floor(150,000 × 9,999 / 10,000) = 149,985 (#384).
    assert_eq!(
        w.contract.get_member_pool().unwrap().remaining,
        699_932 + 2 * 149_985
    );
    assert_eq!(w.token.balance(&w.cooperative) - before, 71);
    // Each: floor(999,902 × 3,333 / 9,999) = floor(333,300.67).
    for (i, l) in leaves.iter().enumerate() {
        assert_eq!(claim(&w, l, &proofs[i]), 333_300);
    }
    // Rung 2 is pull only.
    assert_eq!(
        w.contract
            .try_push_shares(&entries(&w.env, &[entry(&leaves[0], &proofs[0])])),
        Err(Ok(Error::PayoutRungMismatch))
    );
}

/// Rung 3: the cooperative keeps only its margin; the members split the rest
/// by share. A bound member is pushed, a member without a wallet falls back
/// to the cooperative with an event, and an unbound member stays pullable.
#[test]
fn rung_3_pays_the_margin_pushes_members_and_falls_back_to_the_cooperative() {
    let w = deal(PayoutRung::DirectByDefault, 500, 0);
    let leaves = three_members(&w);
    let proofs = commit(&w, &leaves);
    // Member 1 opts in to pushes; member 3 does not.
    w.contract
        .bind_member_wallet(&leaves[0].member_hash, &leaves[0].wallet);
    w.drive_to_delivered();

    let coop_before = w.token.balance(&w.cooperative);
    w.contract.settle();
    // margin = floor(700,003 × 500 / 10,000) = 35,000; settlement part
    // 665,003. Each advance kept its 7,500 margin and added 142,500 (#384).
    assert_eq!(w.token.balance(&w.cooperative) - coop_before, 35_000);
    assert_eq!(
        w.contract.get_member_pool().unwrap().remaining,
        665_003 + 2 * 142_500
    );

    // Each: floor(950,003 × 3,333 / 9,999) = floor(316,667.67) = 316,667.
    let page = entries(
        &w.env,
        &[
            entry(&leaves[0], &proofs[0]),
            entry(&leaves[1], &proofs[1]),
            entry(&leaves[2], &proofs[2]),
        ],
    );
    assert_eq!(w.contract.push_shares(&page), 2);
    assert!(emitted(
        &w,
        SharePushed {
            member_hash: leaves[0].member_hash.clone(),
            wallet: leaves[0].wallet.clone(),
            amount: 316_667,
        }
    ));
    assert!(emitted(
        &w,
        ShareToCooperative {
            member_hash: leaves[1].member_hash.clone(),
            amount: 316_667,
        }
    ));
    assert_eq!(w.token.balance(&leaves[0].wallet), 316_667);
    assert!(!w.contract.has_claimed(&leaves[2].member_hash));

    // The unbound member pulls instead.
    assert_eq!(claim(&w, &leaves[2], &proofs[2]), 316_667);
    // Pushing the same page again pays nobody twice.
    assert_eq!(w.contract.push_shares(&page), 0);

    close_window(&w);
    assert_eq!(w.contract.sweep_member_pool(), 2);
    assert!(emitted(
        &w,
        AllocationRemainder {
            amount: 2,
            recipient: w.cooperative.clone(),
        }
    ));
    assert_eq!(w.token.balance(&w.contract.address), 0);
    // margin + member 2's fallback + the remainder.
    assert_eq!(
        w.token.balance(&w.cooperative) - coop_before,
        35_000 + 316_667 + 2
    );
}

#[test]
fn the_margin_is_validated_at_initialize_and_only_means_something_in_rung_3() {
    for (rung, margin, ok) in [
        (PayoutRung::DirectByDefault, 10_001, false),
        (PayoutRung::DirectByDefault, 10_000, true),
        (PayoutRung::DirectByDefault, 0, true),
        (PayoutRung::MemberClaims, 1, false),
        (PayoutRung::Transparent, 1, false),
    ] {
        let w = deal(PayoutRung::Transparent, 0, 0);
        let terms = commitment_terms(
            &w.env,
            &Terms {
                total_amount: TOTAL,
                ..Terms::new().payout(rung, margin, 0)
            },
        );
        let id = w.env.register(harvestlock_escrow::EscrowContract, ());
        let fresh = harvestlock_escrow::EscrowContractClient::new(&w.env, &id);
        let result = fresh.try_initialize(
            &w.buyer,
            &w.cooperative,
            &w.warehouse,
            &w.token.address,
            &terms,
            &test_meta(&w.env),
            &None,
            &None,
        );
        assert_eq!(result.is_ok(), ok, "rung {rung:?} margin {margin}");
        if !ok {
            assert_eq!(result, Err(Ok(Error::InvalidCoopMargin)));
        }
    }
}

/// The rung, the margin and the cooldown are in the versioned view, and stay
/// what `initialize` fixed: there is no setter.
#[test]
fn the_view_reports_the_rung_margin_and_cooldown() {
    let w = deal(PayoutRung::DirectByDefault, 750, 3_600);
    commit(&w, &three_members(&w));
    w.contract.lock();
    let view = w.contract.get_commitment_view();
    assert_eq!(view.schema_version, 4);
    assert_eq!(view.terms.payout_rung, PayoutRung::DirectByDefault);
    assert_eq!(view.terms.coop_margin_bps, 750);
    assert_eq!(view.terms.wallet_rebind_cooldown_secs, 3_600);

    let w1 = deal(PayoutRung::Transparent, 0, 0);
    let view = w1.contract.get_commitment_view();
    assert_eq!(view.terms.payout_rung, PayoutRung::Transparent);
    assert_eq!(view.terms.coop_margin_bps, 0);
}

#[test]
fn rungs_2_and_3_cannot_lock_without_a_root() {
    for rung in [PayoutRung::MemberClaims, PayoutRung::DirectByDefault] {
        let w = deal(rung, 0, 0);
        assert_eq!(
            w.contract.try_lock(),
            Err(Ok(Error::AllocationRootRequired))
        );
    }
}

#[test]
fn push_shares_is_bounded_permissionless_and_settled_only() {
    let w = deal(PayoutRung::DirectByDefault, 0, 0);
    let leaves = three_members(&w);
    let proofs = commit(&w, &leaves);
    w.contract
        .bind_member_wallet(&leaves[0].member_hash, &leaves[0].wallet);
    let one = entries(&w.env, &[entry(&leaves[0], &proofs[0])]);
    w.drive_to_delivered();
    assert_eq!(
        w.contract.try_push_shares(&one),
        Err(Ok(Error::InvalidState))
    );
    w.contract.settle();

    let too_many: std::vec::Vec<MemberShare> = (0..=MAX_PUSH_SHARES)
        .map(|_| entry(&leaves[0], &proofs[0]))
        .collect();
    assert_eq!(
        w.contract.try_push_shares(&entries(&w.env, &too_many)),
        Err(Ok(Error::PushBatchTooLarge))
    );

    // No signer at all: the destination is fixed by the root.
    w.env.mock_auths(&[]);
    assert_eq!(w.contract.push_shares(&one), 1);

    close_window(&w);
    assert_eq!(
        w.contract.try_push_shares(&one),
        Err(Ok(Error::ClaimWindowClosed))
    );
}

/// A wrong proof, a tampered share or a wallet that is not the bound one is
/// skipped, never paid and never fatal to the rest of the page.
#[test]
fn a_push_skips_entries_it_cannot_verify() {
    let w = deal(PayoutRung::DirectByDefault, 0, 0);
    let leaves = three_members(&w);
    let proofs = commit(&w, &leaves);
    w.contract
        .bind_member_wallet(&leaves[0].member_hash, &leaves[0].wallet);
    w.contract
        .bind_member_wallet(&leaves[2].member_hash, &leaves[2].wallet);
    w.drive_to_delivered();
    w.contract.settle();

    let mut wrong_share = entry(&leaves[0], &proofs[0]);
    wrong_share.share_bps = 9_000;
    let wrong_proof = entry(&leaves[2], &proofs[0]);
    let mut wrong_wallet = entry(&leaves[2], &proofs[2]);
    wrong_wallet.wallet = Address::generate(&w.env);
    let good = entry(&leaves[0], &proofs[0]);
    let page = entries(&w.env, &[wrong_share, wrong_proof, wrong_wallet, good]);
    assert_eq!(w.contract.push_shares(&page), 1);
    assert_eq!(w.token.balance(&leaves[0].wallet), 333_334);
    assert!(!w.contract.has_claimed(&leaves[2].member_hash));
}

// ===========================================================================
// #379 — binding a member's wallet for Rung 3 pushes
// ===========================================================================

#[test]
fn binding_needs_rung_3() {
    for rung in [PayoutRung::Transparent, PayoutRung::MemberClaims] {
        let w = deal(rung, 0, 0);
        assert_eq!(
            w.contract
                .try_bind_member_wallet(&hash(&w.env, 1), &Address::generate(&w.env)),
            Err(Ok(Error::PayoutRungMismatch))
        );
    }
}

#[test]
fn binding_by_the_member_alone_the_cooperative_alone_or_a_stranger_is_refused() {
    let w = deal(PayoutRung::DirectByDefault, 0, 0);
    let member_hash = hash(&w.env, 1);
    let wallet = Address::generate(&w.env);
    let stranger = Address::generate(&w.env);
    let args = (member_hash.clone(), wallet.clone()).into_val(&w.env);
    let invoke = mock_invoke(&w.contract.address, "bind_member_wallet", args);

    for signers in [
        std::vec![&wallet],
        std::vec![&w.cooperative],
        std::vec![&stranger],
        std::vec![&stranger, &wallet],
        std::vec![&stranger, &w.cooperative],
    ] {
        let auths: std::vec::Vec<MockAuth> = signers
            .iter()
            .map(|a| MockAuth {
                address: a,
                invoke: &invoke,
            })
            .collect();
        w.env.mock_auths(&auths);
        assert!(
            w.contract
                .try_bind_member_wallet(&member_hash, &wallet)
                .is_err(),
            "bound with only {} signer(s)",
            signers.len()
        );
    }
    w.env.mock_auths(&[
        MockAuth {
            address: &wallet,
            invoke: &invoke,
        },
        MockAuth {
            address: &w.cooperative,
            invoke: &invoke,
        },
    ]);
    w.contract.bind_member_wallet(&member_hash, &wallet);
    assert!(emitted(
        &w,
        MemberWalletBound {
            member_hash: member_hash.clone(),
            wallet: wallet.clone(),
        }
    ));
    assert_eq!(
        w.contract.get_member_wallet(&member_hash).unwrap().wallet,
        wallet
    );
}

#[test]
fn the_cooperative_or_this_contract_cannot_be_a_bound_wallet() {
    let w = deal(PayoutRung::DirectByDefault, 0, 0);
    for wallet in [w.cooperative.clone(), w.contract.address.clone()] {
        assert_eq!(
            w.contract.try_bind_member_wallet(&hash(&w.env, 1), &wallet),
            Err(Ok(Error::InvalidMemberWallet))
        );
    }
}

#[test]
fn re_binding_inside_the_cooldown_fails_and_after_it_succeeds() {
    const COOLDOWN: u64 = 7 * 24 * 60 * 60;
    let w = deal(PayoutRung::DirectByDefault, 0, COOLDOWN);
    let member = hash(&w.env, 1);
    let first = Address::generate(&w.env);
    let second = Address::generate(&w.env);
    w.contract.bind_member_wallet(&member, &first);

    w.advance(COOLDOWN - 1);
    assert_eq!(
        w.contract.try_bind_member_wallet(&member, &second),
        Err(Ok(Error::WalletRebindTooSoon))
    );
    assert_eq!(w.contract.get_member_wallet(&member).unwrap().wallet, first);

    w.advance(1);
    w.contract.bind_member_wallet(&member, &second);
    assert_eq!(
        w.contract.get_member_wallet(&member).unwrap().wallet,
        second
    );
    // The cooldown restarts from the new binding.
    assert_eq!(
        w.contract.try_bind_member_wallet(&member, &first),
        Err(Ok(Error::WalletRebindTooSoon))
    );
}

/// Binding routes no money: re-binding to another wallet stops pushes to the
/// leaf's wallet, and the new wallet is not in the root, so nothing can be
/// pushed to it either. The member can still pull to the committed wallet.
#[test]
fn re_binding_cannot_redirect_a_share() {
    let w = deal(PayoutRung::DirectByDefault, 0, 0);
    let leaves = three_members(&w);
    let proofs = commit(&w, &leaves);
    let elsewhere = Address::generate(&w.env);
    w.contract
        .bind_member_wallet(&leaves[0].member_hash, &leaves[0].wallet);
    w.contract
        .bind_member_wallet(&leaves[0].member_hash, &elsewhere);
    w.drive_to_delivered();
    w.contract.settle();

    let mut redirected = entry(&leaves[0], &proofs[0]);
    redirected.wallet = elsewhere.clone();
    let page = entries(&w.env, &[entry(&leaves[0], &proofs[0]), redirected]);
    assert_eq!(w.contract.push_shares(&page), 0);
    assert_eq!(w.token.balance(&elsewhere), 0);
    assert_eq!(claim(&w, &leaves[0], &proofs[0]), 333_334);
}

#[test]
fn a_contract_wallet_can_be_bound_and_pushed_to() {
    let w = deal(PayoutRung::DirectByDefault, 0, 0);
    let wallet = w.env.register(ContractWallet, ());
    let mut leaves = three_members(&w);
    leaves[0].wallet = wallet.clone();
    let proofs = commit(&w, &leaves);
    w.contract
        .bind_member_wallet(&leaves[0].member_hash, &wallet);
    w.drive_to_delivered();
    w.contract.settle();
    assert_eq!(
        w.contract
            .push_shares(&entries(&w.env, &[entry(&leaves[0], &proofs[0])])),
        1
    );
    assert_eq!(w.token.balance(&wallet), 333_334);
}

// ===========================================================================
// #377 — rounding: floored, order-free, remainder disclosed
// ===========================================================================

/// Rung 2 on the fixture deal: 3 × 333,300 claimed, 2 units of remainder
/// swept to the cooperative and disclosed.
#[test]
fn the_rounding_remainder_is_swept_and_disclosed() {
    let w = deal(PayoutRung::MemberClaims, 0, 0);
    let leaves = three_members(&w);
    let proofs = commit(&w, &leaves);
    w.drive_to_delivered();
    w.contract.settle();
    for (i, l) in leaves.iter().enumerate() {
        claim(&w, l, &proofs[i]);
    }
    close_window(&w);
    assert_eq!(w.contract.sweep_member_pool(), 2);
    assert!(emitted(
        &w,
        AllocationRemainder {
            amount: 2,
            recipient: w.cooperative.clone(),
        }
    ));
    assert!(emitted(
        &w,
        MemberPoolSwept {
            amount: 2,
            unclaimed_members: 0,
        }
    ));
}

/// A sweep with unclaimed members discloses the remainder apart from the
/// unclaimed shares: here one member never claims.
#[test]
fn the_remainder_is_disclosed_apart_from_unclaimed_shares() {
    let w = deal(PayoutRung::MemberClaims, 0, 0);
    let leaves = three_members(&w);
    let proofs = commit(&w, &leaves);
    w.drive_to_delivered();
    w.contract.settle();
    claim(&w, &leaves[0], &proofs[0]);
    claim(&w, &leaves[1], &proofs[1]);
    close_window(&w);
    assert_eq!(w.contract.sweep_member_pool(), 333_300 + 2);
    assert!(emitted(
        &w,
        AllocationRemainder {
            amount: 2,
            recipient: w.cooperative.clone(),
        }
    ));
}

/// Listing the members in another order commits the same root and pays every
/// member exactly the same amount.
#[test]
fn reordering_the_member_list_changes_no_payout() {
    let shares = [1_234u32, 5_001, 3_765];
    let mut paid: std::vec::Vec<std::vec::Vec<i128>> = std::vec::Vec::new();
    let mut roots: std::vec::Vec<[u8; 32]> = std::vec::Vec::new();
    for order in [[0usize, 1, 2], [2, 0, 1], [1, 2, 0]] {
        let w = deal(PayoutRung::MemberClaims, 0, 0);
        let wallets: std::vec::Vec<Address> = (0..3).map(|_| Address::generate(&w.env)).collect();
        let leaves: std::vec::Vec<MemberLeaf> = order
            .iter()
            .map(|&i| MemberLeaf {
                member_hash: hash(&w.env, i as u8 + 1),
                share_bps: shares[i],
                wallet: wallets[i].clone(),
            })
            .collect();
        let proofs = commit(&w, &leaves);
        w.drive_to_delivered();
        w.contract.settle();
        let mut amounts = std::vec![0i128; 3];
        for (k, &i) in order.iter().enumerate() {
            amounts[i] = claim(&w, &leaves[k], &proofs[k]);
        }
        paid.push(amounts);
        // Wallets differ per world, so compare the order-independence of the
        // root on a fixed wallet set instead.
        let fixed: std::vec::Vec<MemberLeaf> = order
            .iter()
            .map(|&i| MemberLeaf {
                member_hash: hash(&w.env, i as u8 + 1),
                share_bps: shares[i],
                wallet: w.cooperative.clone(),
            })
            .collect();
        roots.push(allocation_tree(&w.env, &fixed).0.to_array());
    }
    // pool = 1,000,003, the two advances and the settlement (all 10,000 bps
    // allocated, #384); floor(1,000,003 × s / 10,000) for s = 1,234 / 5,001
    // / 3,765.
    let expected = std::vec![123_400i128, 500_101, 376_501];
    for amounts in &paid {
        assert_eq!(amounts, &expected);
    }
    assert!(roots.windows(2).all(|p| p[0] == p[1]));
}

// ===========================================================================
// #376 — proofs at every size, and tampering
// ===========================================================================

fn members_n(env: &Env, n: u32) -> std::vec::Vec<MemberLeaf> {
    (0..n)
        .map(|i| {
            let mut bytes = [0u8; 32];
            bytes[..4].copy_from_slice(&i.to_be_bytes());
            bytes[31] = 0xAA;
            MemberLeaf {
                member_hash: BytesN::from_array(env, &bytes),
                share_bps: 1 + (i % 7),
                wallet: Address::generate(env),
            }
        })
        .collect()
}

#[test]
fn proofs_verify_for_1_2_3_200_and_1000_members() {
    let env = Env::default();
    env.cost_estimate().budget().reset_unlimited();
    for n in [1u32, 2, 3, 200, 1_000] {
        let leaves = members_n(&env, n);
        let (root, proofs) = allocation_tree(&env, &leaves);
        // Sorted-pair trees are at most ceil(log2 n) levels deep.
        let depth = 32 - (n - 1).leading_zeros();
        for (i, l) in leaves.iter().enumerate() {
            assert!(proofs[i].len() <= depth, "n={n} i={i}");
            let leaf = allocation_leaf(&env, &l.member_hash, l.share_bps, &l.wallet);
            assert_eq!(allocation_root_from_proof(&env, &leaf, &proofs[i]), root);
        }
    }
}

#[test]
fn tampered_proofs_and_wrong_shares_fail() {
    let env = Env::default();
    env.cost_estimate().budget().reset_unlimited();
    for n in [2u32, 3, 200, 1_000] {
        let leaves = members_n(&env, n);
        let (root, proofs) = allocation_tree(&env, &leaves);
        for i in [0usize, (n / 2) as usize, n as usize - 1] {
            let l = &leaves[i];
            let leaf = allocation_leaf(&env, &l.member_hash, l.share_bps, &l.wallet);
            // A wrong share or wallet is a different leaf.
            let wrong = allocation_leaf(&env, &l.member_hash, l.share_bps + 1, &l.wallet);
            assert_ne!(allocation_root_from_proof(&env, &wrong, &proofs[i]), root);
            let other = Address::generate(&env);
            let wrong = allocation_leaf(&env, &l.member_hash, l.share_bps, &other);
            assert_ne!(allocation_root_from_proof(&env, &wrong, &proofs[i]), root);
            // Flipping one bit of any sibling breaks the path.
            for j in 0..proofs[i].len() {
                let mut tampered = proofs[i].clone();
                let mut bytes = tampered.get(j).unwrap().to_array();
                bytes[0] ^= 1;
                tampered.set(j, BytesN::from_array(&env, &bytes));
                assert_ne!(allocation_root_from_proof(&env, &leaf, &tampered), root);
            }
            // Dropping the last sibling stops short of the root.
            if !proofs[i].is_empty() {
                let mut short = proofs[i].clone();
                short.pop_back();
                assert_ne!(allocation_root_from_proof(&env, &leaf, &short), root);
            }
        }
    }
}

/// The largest allocation the contract records (`MAX_ALLOCATION_MEMBERS`):
/// the first and the last member claim against the committed root.
#[test]
fn members_claim_against_a_200_member_root() {
    let w = deal(PayoutRung::MemberClaims, 0, 0);
    w.env.cost_estimate().budget().reset_unlimited();
    let leaves: std::vec::Vec<MemberLeaf> = (0..200u32)
        .map(|i| {
            let mut bytes = [0u8; 32];
            bytes[..4].copy_from_slice(&i.to_be_bytes());
            MemberLeaf {
                member_hash: BytesN::from_array(&w.env, &bytes),
                share_bps: 50,
                wallet: Address::generate(&w.env),
            }
        })
        .collect();
    let proofs = commit(&w, &leaves);
    w.drive_to_delivered();
    w.contract.settle();
    // pool = 1,000,003 (advances and settlement, #384); each =
    // floor(1,000,003 × 50 / 10,000) = 5,000.
    assert_eq!(claim(&w, &leaves[0], &proofs[0]), 5_000);
    assert_eq!(claim(&w, &leaves[199], &proofs[199]), 5_000);
    assert!(emitted(
        &w,
        ShareClaimed {
            member_hash: leaves[199].member_hash.clone(),
            wallet: leaves[199].wallet.clone(),
            amount: 5_000,
            pool_remaining: 1_000_003 - 10_000,
        }
    ));
}

/// Exactly `MAX_PUSH_SHARES` entries is a legal page; one more is not
/// (`push_shares_is_bounded_permissionless_and_settled_only`).
#[test]
fn a_page_of_exactly_max_push_shares_is_accepted() {
    let w = deal(PayoutRung::DirectByDefault, 0, 0);
    let leaves = three_members(&w);
    let proofs = commit(&w, &leaves);
    w.contract
        .bind_member_wallet(&leaves[0].member_hash, &leaves[0].wallet);
    w.drive_to_delivered();
    w.contract.settle();
    let full: std::vec::Vec<MemberShare> = (0..MAX_PUSH_SHARES)
        .map(|_| entry(&leaves[0], &proofs[0]))
        .collect();
    // The first copy pays; the other nineteen are already-paid skips.
    assert_eq!(w.contract.push_shares(&entries(&w.env, &full)), 1);
}

/// A member whose share floors to nothing is marked paid without a transfer:
/// the push does not even call the token, so a wallet the token could not
/// pay (here an account that does not exist on this ledger) costs nothing.
#[test]
fn a_zero_share_is_marked_paid_without_a_transfer() {
    let w = deal(PayoutRung::DirectByDefault, 0, 0);
    let mut leaves = three_members(&w);
    let absent = Address::from_string(&String::from_str(
        &w.env,
        "GAAZI4TCR3TY5OJHCTJC2A4QSY6CJWJH5IAJTGKIN2ER7LBNVKOCCWN7",
    ));
    leaves[2].share_bps = 0;
    leaves[2].wallet = absent.clone();
    let proofs = commit(&w, &leaves);
    w.contract
        .bind_member_wallet(&leaves[2].member_hash, &absent);
    w.drive_to_delivered();
    w.contract.settle();
    assert_eq!(
        w.contract
            .push_shares(&entries(&w.env, &[entry(&leaves[2], &proofs[2])])),
        1
    );
    assert!(w.contract.has_claimed(&leaves[2].member_hash));
}

/// The entries binding and pushing write are extended to the network's
/// maximum TTL on write (`docs/storage-ttl.md`), so neither a binding nor a
/// paid marker can expire before the claim window ends.
#[test]
fn bound_wallets_and_paid_markers_live_as_long_as_the_network_allows() {
    let w = deal(PayoutRung::DirectByDefault, 0, 0);
    let leaves = three_members(&w);
    let proofs = commit(&w, &leaves);
    w.contract
        .bind_member_wallet(&leaves[0].member_hash, &leaves[0].wallet);
    let ttl = |key: DataKey| {
        w.env.as_contract(&w.contract.address, || {
            let storage = w.env.storage();
            (storage.persistent().get_ttl(&key), storage.max_ttl())
        })
    };
    let (bound, max_ttl) = ttl(DataKey::MemberWallet(leaves[0].member_hash.clone()));
    assert_eq!(bound, max_ttl);

    w.drive_to_delivered();
    w.contract.settle();
    w.contract
        .push_shares(&entries(&w.env, &[entry(&leaves[0], &proofs[0])]));
    let (paid, max_ttl) = ttl(DataKey::MemberClaimed(leaves[0].member_hash.clone()));
    assert_eq!(paid, max_ttl);
}
