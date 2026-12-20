//! Property test: member payouts always sum exactly to the cooperative's
//! share (#386, `docs/transparency-ladder.md` §7).
//!
//! Direct member payouts are the contract's most error-prone arithmetic: many
//! small floors over shares that must still conserve funds. Two layers:
//!
//! 1. **Arithmetic** (`member_share` and `allocation_remainder`), thousands of
//!    cases over 1..=200 members, shares summing to at most 10,000 bps and
//!    pools across the whole `MAX_TOTAL_AMOUNT` range.
//! 2. **The contract**, end to end, on random seasons: 1..=200 members, the
//!    total anywhere in `1..=MAX_TOTAL_AMOUNT`, random advance splits with
//!    tranches claimed or left to lapse, partial deliveries at any grade, FX
//!    outcomes from a 50% shortfall to a 50% surplus, early advance claims,
//!    members who never claim, and both payout modes: Rung 2 pull and Rung 3
//!    push (bound wallets, the cooperative fallback, and pull underneath).
//!
//! Asserted for every case:
//!
//! - **Conservation.** The members' payouts plus the cooperative's remainder
//!   (its own part of every payment, plus the sweep) equal the cooperative's
//!   side of the deal: what the buyer paid in, less what it got back. The
//!   contract ends holding nothing.
//! - **The pool balances.** Member payouts plus the sweep equal everything
//!   paid into the pool, and each payment's split follows the rung's rule.
//! - **No payout is negative**, and a member never receives more than their
//!   share.
//! - **Order independence.** Every member receives exactly
//!   `floor(funded × share_bps / total_share_bps)`, whatever order members
//!   claimed in, whether they claimed advances early, and whether they were
//!   pushed or pulled. That figure reads no other member.
//!
//! ## Running it
//!
//! CI runs a fixed seed so a pull request sees the same cases every time:
//! 16 contract cases and 2,048 arithmetic cases. The nightly workflow
//! (`.github/workflows/member-payouts-nightly.yml`) runs many more cases on a
//! fresh seed. Locally:
//!
//! ```text
//! PROPTEST_CASES=200 MEMBER_PAYOUT_SEED=$RANDOM \
//!   cargo test --locked -p harvestlock-escrow --test member_payout_conservation
//! ```
//!
//! A failing case is written to `member_payout_conservation.proptest-regressions`
//! next to this file and replayed first on every later run; commit it with
//! the fix.

#![allow(dead_code)]

#[path = "common/mod.rs"]
mod common;

use common::mock_oracle::{MockOracle, MockOracleClient};
use common::*;
use harvestlock_escrow::{
    allocation_remainder, member_share, AllocationMember, CommitmentTerms, Error, EscrowContract,
    EscrowContractClient, MemberShare, OracleConfig, PayoutRung, Status, MAX_PUSH_SHARES,
    MAX_TOTAL_AMOUNT,
};
use proptest::prelude::*;
use proptest::test_runner::{Config as ProptestConfig, RngSeed};
use soroban_sdk::testutils::{Address as _, EnvTestConfig, Ledger as _};
use soroban_sdk::{token, Address, BytesN, Env, Symbol, Vec};

/// The fixed seed CI runs, so a pull request sees the same cases each time.
const CI_SEED: u64 = 0x0386_5eed_2026_1219;

fn config(default_cases: u32) -> ProptestConfig {
    let mut cfg = ProptestConfig::default();
    if std::env::var("PROPTEST_CASES").is_err() {
        cfg.cases = default_cases;
    }
    let seed = std::env::var("MEMBER_PAYOUT_SEED")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(CI_SEED);
    cfg.rng_seed = RngSeed::Fixed(seed);
    // A contract-level case runs a whole season, so shrinking a failure can
    // take minutes. Bound it: the failing case is still reported and saved,
    // and a broken change fails fast (mutation testing gives each run 120 s).
    // The nightly run can lift it with MEMBER_PAYOUT_SHRINK_SECS.
    let shrink_secs = std::env::var("MEMBER_PAYOUT_SHRINK_SECS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(10u32);
    cfg.max_shrink_time = shrink_secs * 1_000;
    cfg
}

/// `floor(a × b / d)` for `b <= d`, without forming `a × b`. Written out here
/// rather than borrowed from the contract, so the two agreeing means
/// something; the identity is exact because `a = q·d + r`.
fn floor_mul_div(a: i128, b: i128, d: i128) -> i128 {
    (a / d) * b + (a % d) * b / d
}

/// The members' part of one payment, by the rule in §7 and #378.
fn members_part(payment: i128, rung: PayoutRung, margin_bps: u32, total_bps: u32) -> i128 {
    if payment <= 0 || total_bps == 0 {
        return 0;
    }
    match rung {
        PayoutRung::DirectByDefault => payment - floor_mul_div(payment, margin_bps as i128, 10_000),
        _ => floor_mul_div(payment, total_bps as i128, 10_000),
    }
}

/// `n` shares of at least 1 bps each, summing to at most `total_bps`, from
/// `weights`.
fn shares_from(weights: &[u32], total_bps: u32) -> std::vec::Vec<u32> {
    let n = weights.len() as u64;
    let spare = (total_bps as u64).saturating_sub(n);
    let sum: u64 = weights.iter().map(|w| *w as u64).sum::<u64>().max(1);
    weights
        .iter()
        .map(|w| 1 + (spare * *w as u64 / sum) as u32)
        .collect()
}

/// An amount anywhere in `1..=max`, spread over every order of magnitude.
fn amount_in(mantissa: u64, exponent: u32, max: i128) -> i128 {
    let scaled = (mantissa.max(1) as i128).saturating_mul(10i128.saturating_pow(exponent));
    scaled.clamp(1, max)
}

/// A deterministic permutation of `0..n` from `seed` (Fisher–Yates on a
/// 64-bit LCG), so the claim order is part of the reproducible case.
fn permutation(n: usize, mut seed: u64) -> std::vec::Vec<usize> {
    let mut out: std::vec::Vec<usize> = (0..n).collect();
    for i in (1..n).rev() {
        seed = seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        let j = (seed >> 33) as usize % (i + 1);
        out.swap(i, j);
    }
    out
}

fn bit(mask: u64, i: usize) -> bool {
    (mask.rotate_left(i as u32 % 64) ^ (i as u64 / 64)) & 1 == 1
}

// ===========================================================================
// 1. Arithmetic
// ===========================================================================

proptest! {
    #![proptest_config(config(2_048))]

    /// The floors never overpay, leave less than one unit per member, and
    /// equal the plain formula wherever that does not overflow.
    #[test]
    fn member_shares_never_exceed_the_pool(
        weights in prop::collection::vec(1u32..1_000, 1..=200),
        total_bps in 200u32..=10_000,
        mantissa in 1u64..=u64::MAX,
        exponent in 0u32..=34,
        // Pools above `MAX_TOTAL_AMOUNT`: FX and floor top-ups can fund more
        // than the commitment's own total.
        boost in 1i128..=10_000,
    ) {
        let shares = shares_from(&weights, total_bps);
        let total: u32 = shares.iter().sum();
        prop_assert!(total <= 10_000);
        let funded = amount_in(mantissa, exponent, MAX_TOTAL_AMOUNT).saturating_mul(boost);

        let env = Env::default();
        let mut members = Vec::new(&env);
        let mut paid: i128 = 0;
        for (i, s) in shares.iter().enumerate() {
            let share = member_share(funded, *s, total);
            prop_assert!(share >= 0);
            prop_assert_eq!(share, floor_mul_div(funded, *s as i128, total as i128));
            if let Some(product) = funded.checked_mul(*s as i128) {
                prop_assert_eq!(share, product / total as i128);
            }
            paid += share;
            let mut hash = [0u8; 32];
            hash[..4].copy_from_slice(&(i as u32).to_be_bytes());
            members.push_back(AllocationMember {
                member_hash: BytesN::from_array(&env, &hash),
                share_bps: *s,
            });
        }
        prop_assert!(paid <= funded);
        let remainder = funded - paid;
        prop_assert!(remainder < shares.len() as i128);
        prop_assert_eq!(allocation_remainder(funded, &members, total), remainder);
    }

    /// Splitting a season into payments never pays the members more than
    /// their share of the total, and loses at most one unit per payment.
    #[test]
    fn a_running_pool_conserves_across_payments(
        payments in prop::collection::vec((1u64..=u64::MAX, 0u32..=30), 1..=8),
        share in 1u32..=10_000,
        total_bps in 1u32..=10_000,
        margin in 0u32..=10_000,
        direct in any::<bool>(),
    ) {
        let total_bps = total_bps.max(share);
        let rung = if direct { PayoutRung::DirectByDefault } else { PayoutRung::MemberClaims };
        let mut funded: i128 = 0;
        let mut whole: i128 = 0;
        for (mantissa, exponent) in &payments {
            let p = amount_in(*mantissa, *exponent, MAX_TOTAL_AMOUNT / 16);
            let part = members_part(p, rung, margin, total_bps);
            prop_assert!(part >= 0 && part <= p);
            funded += part;
            whole += p;
        }
        let one_payment = members_part(whole, rung, margin, total_bps);
        let gap = (one_payment - funded).abs();
        prop_assert!(gap <= payments.len() as i128);
        prop_assert!(member_share(funded, share, total_bps) <= funded);
    }
}

// ===========================================================================
// 2. The contract, end to end
// ===========================================================================

/// One random season.
#[derive(Clone, Debug)]
struct Season {
    weights: std::vec::Vec<u32>,
    total_bps: u32,
    mantissa: u64,
    exponent: u32,
    advance1_bps: u32,
    advance2_bps: u32,
    claim_tranche_1: bool,
    claim_tranche_2: bool,
    quantity: u32,
    grade: u32,
    /// `Some(bps)`: an FX-denominated deal settling at `bps` / 10,000 of the
    /// escrowed value — a shortfall below 10,000, a surplus above.
    fx_bps: Option<u32>,
    /// `None`: Rung 2, pull only. `Some(margin)`: Rung 3 with that margin.
    push_margin: Option<u32>,
    early_mask: u64,
    bound_mask: u64,
    fallback_mask: u64,
    never_mask: u64,
    order_seed: u64,
}

fn season() -> impl Strategy<Value = Season> {
    (
        (
            prop::collection::vec(1u32..1_000, 1..=200),
            0u32..=10_000,
            (1u64..=u64::MAX, 0u32..=34),
            (0u32..=4_000, 0u32..=4_000),
            (any::<bool>(), any::<bool>()),
        ),
        (
            1u32..=CONTRACTED_QUANTITY,
            0u32..GRADE_SCHEDULE_LEN as u32,
            prop::option::weighted(0.35, 5_000u32..=15_000),
            prop::option::of(0u32..=10_000),
        ),
        (
            any::<u64>(),
            any::<u64>(),
            any::<u64>(),
            any::<u64>(),
            any::<u64>(),
        ),
    )
        .prop_map(
            |(
                (weights, spare_bps, (mantissa, exponent), (a1, a2), (c1, c2)),
                (quantity, grade, fx_bps, push_margin),
                (early_mask, bound_mask, fallback_mask, never_mask, order_seed),
            )| {
                let n = weights.len() as u32;
                Season {
                    total_bps: n.max(spare_bps),
                    weights,
                    mantissa,
                    exponent,
                    advance1_bps: a1,
                    advance2_bps: a2,
                    claim_tranche_1: c1,
                    claim_tranche_2: c2,
                    quantity,
                    grade,
                    fx_bps,
                    push_margin,
                    early_mask,
                    bound_mask,
                    fallback_mask,
                    never_mask,
                    order_seed,
                }
            },
        )
}

/// The FX deal's price scale: the mock oracle quotes 14 decimals.
const ORACLE_SCALE: i128 = 100_000_000_000_000;
/// An FX deal's total stays where `denominated × price` fits an i128.
const FX_MAX_TOTAL: i128 = 1_000_000_000_000_000_000_000_000;

struct Run {
    w: World,
    oracle: Option<MockOracleClient<'static>>,
    rung: PayoutRung,
    margin: u32,
}

fn start(s: &Season, total: i128) -> Run {
    // Hundreds of random cases: no ledger snapshot per case.
    let env = Env::new_with_config(EnvTestConfig {
        capture_snapshot_at_drop: false,
    });
    env.mock_all_auths();
    env.cost_estimate().budget().reset_unlimited();
    let buyer = Address::generate(&env);
    let cooperative = Address::generate(&env);
    let warehouse = Address::generate(&env);
    let sac = env.register_stellar_asset_contract_v2(Address::generate(&env));
    let token_address = sac.address();
    let token = token::Client::new(&env, &token_address);
    let mint = token::StellarAssetClient::new(&env, &token_address);
    // Enough for the deal and an FX top-up of up to half of it again.
    mint.mint(&buyer, &(total + total / 2 + 1));

    let (rung, margin) = match s.push_margin {
        Some(m) => (PayoutRung::DirectByDefault, m),
        None => (PayoutRung::MemberClaims, 0),
    };
    let (oracle, oracle_config) = match s.fx_bps {
        Some(_) => {
            let id = env.register(MockOracle, ());
            let config = OracleConfig {
                oracle_contract: id.clone(),
                price_asset: Some(Symbol::new(&env, "NGN")),
                stellar_asset: None,
                max_age_secs: 3_600,
                denominated_amount: total,
                fx_floor: None,
                fx_cap: None,
                secondary_oracle: None,
                secondary_price_asset: None,
                secondary_stellar_asset: None,
                max_divergence_bps: None,
                twap_records: None,
                twap_window_secs: None,
            };
            (Some(MockOracleClient::new(&env, &id)), Some(config))
        }
        None => (None, None),
    };
    let contract_id = env.register(EscrowContract, ());
    let contract = EscrowContractClient::new(&env, &contract_id);
    contract.initialize(
        &buyer,
        &cooperative,
        &warehouse,
        &token_address,
        &CommitmentTerms {
            total_amount: total,
            advance1_bps: s.advance1_bps,
            advance2_bps: s.advance2_bps,
            claim_window_secs: WINDOW,
            remainder_window_secs: REMAINDER_WINDOW,
            delivery_window_secs: DELIVERY_WINDOW,
            contracted_quantity: CONTRACTED_QUANTITY,
            grade_price_bps: Vec::from_array(&env, GRADE_PRICE_BPS),
            floor_price_per_unit: 0,
            caller_bounty_bps: 0,
            draft_expiry_secs: 0,
            payout_rung: rung,
            coop_margin_bps: margin,
            wallet_rebind_cooldown_secs: 0,
        },
        &test_meta(&env),
        &oracle_config,
        &None,
    );
    Run {
        w: World {
            env: env.clone(),
            contract,
            token,
            token_admin: mint,
            buyer,
            cooperative,
            warehouse,
            total_amount: total,
            issuer: None,
        },
        oracle,
        rung,
        margin,
    }
}

/// Everything the season observed, for the assertions.
struct Ledger {
    /// Every payment into the pool, as `(payment, members' part)`.
    fundings: std::vec::Vec<(i128, i128)>,
    paid: std::vec::Vec<i128>,
}

fn pool(w: &World) -> i128 {
    w.contract.get_member_pool().map_or(0, |p| p.remaining)
}

/// Claim one tranche and record the payment's split. `pay` is the tranche's
/// amount, computed independently of the contract.
fn claim_tranche(run: &Run, n: u32, pay: i128, ledger: &mut Ledger) {
    let w = &run.w;
    let coop_before = w.token.balance(&w.cooperative);
    let pool_before = pool(w);
    w.contract.claim_advance(&n);
    let to_coop = w.token.balance(&w.cooperative) - coop_before;
    let part = pool(w) - pool_before;
    assert!(to_coop >= 0 && part >= 0);
    assert_eq!(to_coop + part, pay, "tranche {n} must pay out exactly");
    ledger.fundings.push((pay, part));
}

fn early_claims(
    run: &Run,
    s: &Season,
    leaves: &[MemberLeaf],
    proofs: &[Vec<BytesN<32>>],
    ledger: &mut Ledger,
) {
    if run.w.contract.get_member_pool().is_none() {
        return;
    }
    for i in permutation(leaves.len(), s.order_seed ^ 0xea71) {
        if !bit(s.early_mask, i) {
            continue;
        }
        let l = &leaves[i];
        match run
            .w
            .contract
            .try_claim_share(&l.member_hash, &l.share_bps, &l.wallet, &proofs[i])
        {
            Ok(Ok(amount)) => {
                assert!(amount > 0, "an early claim pays something or is refused");
                ledger.paid[i] += amount;
            }
            Err(Ok(Error::NothingToClaim)) => {}
            other => panic!("early claim by member {i}: {other:?}"),
        }
    }
}

fn run_season(s: &Season) {
    let fx_max = if s.fx_bps.is_some() {
        FX_MAX_TOTAL
    } else {
        MAX_TOTAL_AMOUNT
    };
    let total = amount_in(s.mantissa, s.exponent, fx_max);
    let run = start(s, total);
    let w = &run.w;
    let buyer_start = w.token.balance(&w.buyer);
    let shares = shares_from(&s.weights, s.total_bps);
    let total_bps: u32 = shares.iter().sum();

    // The members: in Rung 3 some have no wallet, so the cooperative
    // committed its own address in their leaf (the fallback, #378).
    let leaves: std::vec::Vec<MemberLeaf> = shares
        .iter()
        .enumerate()
        .map(|(i, bps)| {
            let mut hash = [0u8; 32];
            hash[..4].copy_from_slice(&(i as u32).to_be_bytes());
            hash[31] = 0x86;
            let fallback = run.rung == PayoutRung::DirectByDefault && bit(s.fallback_mask, i);
            MemberLeaf {
                member_hash: BytesN::from_array(&w.env, &hash),
                share_bps: *bps,
                wallet: if fallback {
                    w.cooperative.clone()
                } else {
                    Address::generate(&w.env)
                },
            }
        })
        .collect();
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
    let bound: std::vec::Vec<bool> = leaves
        .iter()
        .enumerate()
        .map(|(i, l)| {
            run.rung == PayoutRung::DirectByDefault
                && l.wallet != w.cooperative
                && bit(s.bound_mask, i)
        })
        .collect();
    for (i, l) in leaves.iter().enumerate() {
        if bound[i] {
            w.contract.bind_member_wallet(&l.member_hash, &l.wallet);
        }
    }
    let mut ledger = Ledger {
        fundings: std::vec::Vec::new(),
        paid: std::vec![0; leaves.len()],
    };

    // Advances: each tranche is claimed, or left to lapse and reclaimed.
    let tranche = |bps: u32| total * bps as i128 / 10_000;
    w.contract.lock();
    w.contract.release_advance_1();
    if s.claim_tranche_1 {
        claim_tranche(&run, 1, tranche(s.advance1_bps), &mut ledger);
        early_claims(&run, s, &leaves, &proofs, &mut ledger);
    }
    w.contract.mark_checkpoint();
    w.contract.release_advance_2();
    if s.claim_tranche_2 {
        claim_tranche(&run, 2, tranche(s.advance2_bps), &mut ledger);
        early_claims(&run, s, &leaves, &proofs, &mut ledger);
    }
    if !(s.claim_tranche_1 && s.claim_tranche_2) {
        w.advance(WINDOW + 1);
        if !s.claim_tranche_1 {
            w.contract.reclaim_advance_1();
        }
        if !s.claim_tranche_2 {
            w.contract.reclaim_advance_2();
        }
    }

    // Delivery, at any quantity and grade, and FX if the deal has it.
    w.contract.ready_for_delivery();
    if !w.contract.get_commitment().remainder_funded {
        w.contract.fund_remainder();
    }
    w.contract.confirm_delivery(&s.quantity, &s.grade);
    if let (Some(oracle), Some(fx_bps)) = (&run.oracle, s.fx_bps) {
        // Price so that the denominated total converts to `fx_bps` of itself.
        oracle.set_price(&(ORACLE_SCALE / 10_000 * fx_bps as i128), &w.now());
        w.contract.resolve_fx_shortfall();
        if w.contract.get_commitment().fx_shortfall_amount > 0 {
            w.contract.fund_fx_shortfall();
        }
    }

    // Settlement: the cooperative's payment is split by the same rule.
    let coop_before = w.token.balance(&w.cooperative);
    let pool_before = pool(w);
    w.contract.settle();
    assert_eq!(w.status(), Status::Settled);
    let to_coop = w.token.balance(&w.cooperative) - coop_before;
    let part = pool(w) - pool_before;
    assert!(to_coop >= 0 && part >= 0);
    ledger.fundings.push((to_coop + part, part));

    // Each payment's split follows the rung's rule.
    for (payment, part) in &ledger.fundings {
        assert_eq!(
            *part,
            members_part(*payment, run.rung, run.margin, total_bps),
            "split of a payment of {payment}"
        );
    }
    let funded: i128 = ledger.fundings.iter().map(|(_, part)| part).sum();

    // A Rung 3 margin of 100% leaves the members nothing: no pool is ever
    // opened, and there is nothing to claim, push or sweep.
    if funded == 0 {
        assert_eq!(w.contract.get_member_pool(), None);
        let l = &leaves[0];
        assert_eq!(
            w.contract
                .try_claim_share(&l.member_hash, &l.share_bps, &l.wallet, &proofs[0]),
            Err(Ok(Error::ClaimWindowClosed))
        );
        assert_eq!(w.token.balance(&w.contract.address), 0);
        assert_eq!(
            w.token.balance(&w.cooperative),
            buyer_start - w.token.balance(&w.buyer)
        );
        return;
    }

    // Rung 3: push the bound and fallback members in pages, in random order.
    let order = permutation(leaves.len(), s.order_seed);
    if run.rung == PayoutRung::DirectByDefault {
        let pushable: std::vec::Vec<usize> = order
            .iter()
            .copied()
            .filter(|&i| (bound[i] || leaves[i].wallet == w.cooperative) && !bit(s.never_mask, i))
            .collect();
        for page in pushable.chunks(MAX_PUSH_SHARES as usize) {
            let mut entries = Vec::new(&w.env);
            for &i in page {
                entries.push_back(MemberShare {
                    member_hash: leaves[i].member_hash.clone(),
                    share_bps: leaves[i].share_bps,
                    wallet: leaves[i].wallet.clone(),
                    proof: proofs[i].clone(),
                });
            }
            let before: std::vec::Vec<i128> = page
                .iter()
                .map(|&i| w.token.balance(&leaves[i].wallet))
                .collect();
            assert_eq!(w.contract.push_shares(&entries), page.len() as u32);
            for (k, &i) in page.iter().enumerate() {
                if leaves[i].wallet != w.cooperative {
                    ledger.paid[i] += w.token.balance(&leaves[i].wallet) - before[k];
                } else {
                    ledger.paid[i] = member_share(funded, leaves[i].share_bps, total_bps);
                }
            }
        }
    }

    // Everyone else pulls, in random order, except those who never claim.
    for &i in &order {
        let l = &leaves[i];
        if bit(s.never_mask, i) || w.contract.has_claimed(&l.member_hash) {
            continue;
        }
        let amount = w
            .contract
            .claim_share(&l.member_hash, &l.share_bps, &l.wallet, &proofs[i]);
        assert!(amount >= 0);
        if l.wallet == w.cooperative {
            ledger.paid[i] = member_share(funded, l.share_bps, total_bps);
        } else {
            ledger.paid[i] += amount;
        }
    }

    // Order independence: each member got exactly their share of the pool.
    let mut owed_unclaimed: i128 = 0;
    let mut members_paid: i128 = 0;
    for (i, l) in leaves.iter().enumerate() {
        let share = floor_mul_div(funded, l.share_bps as i128, total_bps as i128);
        if bit(s.never_mask, i) {
            // Their advance claims stand; the rest is swept.
            owed_unclaimed += share - ledger.paid[i];
            assert!(ledger.paid[i] <= share);
        } else {
            assert_eq!(ledger.paid[i], share, "member {i} of {}", leaves.len());
        }
        if l.wallet != w.cooperative {
            assert_eq!(w.token.balance(&l.wallet), ledger.paid[i]);
            members_paid += ledger.paid[i];
        }
    }

    // The sweep: the unclaimed shares plus a remainder below one unit each.
    let deadline = w.contract.get_member_pool().map(|p| p.claim_deadline);
    if let Some(deadline) = deadline {
        w.env.ledger().set_timestamp(deadline + 1);
        let swept = w.contract.sweep_member_pool();
        let remainder = swept - owed_unclaimed;
        assert!(remainder >= 0 && remainder < leaves.len() as i128);
        let all_shares: i128 = leaves
            .iter()
            .map(|l| floor_mul_div(funded, l.share_bps as i128, total_bps as i128))
            .sum();
        assert_eq!(remainder, funded - all_shares);
    }

    // Conservation: the cooperative's side is exactly what the buyer parted
    // with, and it went to members and the cooperative, nowhere else.
    assert_eq!(w.token.balance(&w.contract.address), 0);
    let buyer_net = buyer_start - w.token.balance(&w.buyer);
    let coop_total = w.token.balance(&w.cooperative);
    assert!(buyer_net >= 0 && coop_total >= 0);
    assert_eq!(members_paid + coop_total, buyer_net);
}

proptest! {
    #![proptest_config(config(16))]

    #[test]
    fn member_payouts_conserve_the_cooperatives_share(s in season()) {
        run_season(&s);
    }
}

/// The two extremes the random cases rarely hit exactly: a single member
/// with every basis point, and 200 members of 50 bps at `MAX_TOTAL_AMOUNT`,
/// in both payout modes.
#[test]
fn the_extremes_conserve() {
    for push_margin in [None, Some(0), Some(10_000)] {
        let one = Season {
            weights: std::vec![1],
            total_bps: 10_000,
            mantissa: 1,
            exponent: 0,
            advance1_bps: 4_000,
            advance2_bps: 4_000,
            claim_tranche_1: true,
            claim_tranche_2: true,
            quantity: CONTRACTED_QUANTITY,
            grade: 0,
            fx_bps: None,
            push_margin,
            early_mask: u64::MAX,
            bound_mask: u64::MAX,
            fallback_mask: 0,
            never_mask: 0,
            order_seed: 1,
        };
        run_season(&Season {
            mantissa: 3,
            exponent: 7,
            ..one.clone()
        });
        run_season(&Season {
            weights: std::vec![1; 200],
            mantissa: u64::MAX,
            exponent: 34,
            early_mask: 0x5555_5555_5555_5555,
            bound_mask: 0x3333_3333_3333_3333,
            fallback_mask: 0x0f0f_0f0f_0f0f_0f0f,
            never_mask: 0x0101_0101_0101_0101,
            ..one
        });
    }
}
