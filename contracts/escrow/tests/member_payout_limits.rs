//! #387 — the worst-case member payout paths against Soroban's real
//! per-transaction limits.
//!
//! `tests/resource_limits.rs` covers `initialize`, `set_allocation` and a Rung
//! 1 `settle`. Direct member payouts add new worst cases: a settlement with
//! 200 opted-in members, a full push page, a claim against a 1,000-member
//! root, the sweep (which reads the whole member list to disclose the
//! rounding remainder), and, since #384, an advance paid into the member pool
//! and a member's claim before settlement. Each is driven to its largest
//! legal input, metered by the host, and asserted to stay within
//! [`PAYOUT_LIMIT_PERCENT`] of every limit. The figures are printed on every
//! run (`-- --nocapture`) and recorded in `docs/gas-costs.md`.
//!
//! **Amendments.** The issue also names an amendment. This contract has no
//! amendment path (`docs/authorization-matrix.md` §3.2); #380 proposes one.
//! When it lands it needs a row here, and the test list below is where it
//! goes.
//!
//! ## The limits
//!
//! The values are the ones `tests/resource_limits.rs` reads from testnet's
//! `ConfigSetting` entries (2026-11-24), plus the event-size limit:
//! `ConfigSettingContractEventsV0.txMaxContractEventsSizeBytes`, 16,384
//! bytes, which is also what `soroban-sdk` 30.0.0 enforces in
//! `InvocationResourceLimits::mainnet()` (`src/testutils/cost_estimate.rs`)
//! and what Stellar Lab's network-limits page shows. They are restated here
//! so a network change has to update them deliberately.
//!
//! ## What is measured, and what is modelled
//!
//! CPU, memory, entries, bytes and event size are the host's own metering of
//! the native contract under the test host (see `docs/gas-costs.md` for why
//! that understates WASM execution somewhat). Live state is in memory under
//! the test host, so disk-read bytes are 0; the instance entry the
//! transaction would have to restore is used as their floor, as in
//! `resource_limits.rs`. Transaction size is modelled: the exact XDR of the
//! invocation's arguments plus a 1 KiB envelope allowance.

#![allow(dead_code)]

#[path = "common/mod.rs"]
mod common;

use common::*;
use harvestlock_escrow::{AllocationMember, MemberShare, PayoutRung, MAX_PUSH_SHARES};
use soroban_sdk::testutils::{Address as _, EnvTestConfig};
use soroban_sdk::xdr::{Limits, WriteXdr};
use soroban_sdk::{Address, BytesN, Env, IntoVal, Val, Vec};

// ---------- network limits ----------

const TX_MAX_INSTRUCTIONS: u64 = 400_000_000;
const TX_MEMORY_LIMIT_BYTES: u64 = 41_943_040;
const TX_MAX_DISK_READ_ENTRIES: u64 = 200;
const TX_MAX_DISK_READ_BYTES: u64 = 200_000;
const TX_MAX_WRITE_ENTRIES: u64 = 200;
const TX_MAX_WRITE_BYTES: u64 = 132_096;
const TX_MAX_SIZE_BYTES: u64 = 132_096;
const MAX_CONTRACT_DATA_ENTRY_SIZE_BYTES: u64 = 65_536;
const TX_MAX_FOOTPRINT_ENTRIES: u64 = 400;
/// `ConfigSettingContractEventsV0.txMaxContractEventsSizeBytes`.
const TX_MAX_CONTRACT_EVENTS_SIZE_BYTES: u64 = 16_384;

/// Every member payout path must stay within this share of every limit;
/// anything over it fails CI (#387). Looser than `resource_limits.rs`'s 50%
/// because these paths are already at their designed maxima — 200 members, a
/// full page of `MAX_PUSH_SHARES`, a 1,000-member proof — rather than at a
/// scale a future field could double.
const PAYOUT_LIMIT_PERCENT: u64 = 80;

const TX_ENVELOPE_ALLOWANCE_BYTES: u64 = 1_024;
const MAX_ALLOCATION_MEMBERS: u32 = 200;

// ---------- measurement ----------

#[derive(Clone, Copy, Debug, Default)]
struct Sample {
    cpu: u64,
    mem: u64,
    read_entries: u64,
    write_entries: u64,
    read_bytes: u64,
    write_bytes: u64,
    entry_bytes: u64,
    event_bytes: u64,
    tx_bytes: u64,
}

impl Sample {
    fn rows(&self) -> [(&'static str, u64, u64); 10] {
        [
            ("instructions", self.cpu, TX_MAX_INSTRUCTIONS),
            ("memory bytes", self.mem, TX_MEMORY_LIMIT_BYTES),
            ("read entries", self.read_entries, TX_MAX_DISK_READ_ENTRIES),
            (
                "read bytes (restore floor)",
                self.read_bytes.max(self.entry_bytes),
                TX_MAX_DISK_READ_BYTES,
            ),
            ("write entries", self.write_entries, TX_MAX_WRITE_ENTRIES),
            ("write bytes", self.write_bytes, TX_MAX_WRITE_BYTES),
            (
                "ledger entry bytes",
                self.entry_bytes,
                MAX_CONTRACT_DATA_ENTRY_SIZE_BYTES,
            ),
            (
                "event bytes",
                self.event_bytes,
                TX_MAX_CONTRACT_EVENTS_SIZE_BYTES,
            ),
            (
                "transaction bytes (modelled)",
                self.tx_bytes,
                TX_MAX_SIZE_BYTES,
            ),
            (
                "footprint entries",
                self.read_entries + self.write_entries,
                TX_MAX_FOOTPRINT_ENTRIES,
            ),
        ]
    }
}

/// The largest contract-data entry the commitment holds after the call: the
/// instance entry, or the persistent member list.
fn largest_entry(env: &Env) -> u64 {
    env.to_ledger_snapshot()
        .entries()
        .into_iter()
        .filter_map(|(key, (entry, _))| match key.as_ref() {
            soroban_sdk::xdr::LedgerKey::ContractData(_) => {
                Some(entry.to_xdr(Limits::none()).unwrap().len() as u64)
            }
            _ => None,
        })
        .max()
        .unwrap_or(0)
}

fn args_size(contract: &Address, fn_name: &str, args: Vec<Val>) -> u64 {
    let xdr_args: soroban_sdk::xdr::VecM<soroban_sdk::xdr::ScVal> =
        args.try_into().expect("arguments must convert to ScVal");
    let invoke = soroban_sdk::xdr::InvokeContractArgs {
        contract_address: contract.clone().try_into().unwrap(),
        function_name: fn_name.try_into().unwrap(),
        args: xdr_args,
    };
    invoke.to_xdr(Limits::none()).unwrap().len() as u64 + TX_ENVELOPE_ALLOWANCE_BYTES
}

/// Meter exactly one top-level call. The call is made with no budget limit
/// so a path that would exceed the default test budget is measured rather
/// than aborted; the 80% assertion is what bounds it.
fn measure(env: &Env, tx_bytes: u64, call: impl FnOnce()) -> Sample {
    env.cost_estimate().budget().reset_unlimited();
    call();
    let budget = env.cost_estimate().budget();
    let used = env.cost_estimate().resources();
    Sample {
        cpu: budget.cpu_instruction_cost(),
        mem: budget.memory_bytes_cost(),
        read_entries: u64::from(used.memory_read_entries),
        write_entries: u64::from(used.write_entries),
        read_bytes: u64::from(used.disk_read_bytes),
        write_bytes: u64::from(used.write_bytes),
        entry_bytes: largest_entry(env),
        event_bytes: u64::from(used.contract_events_size_bytes),
        tx_bytes,
    }
}

fn check(path: &str, s: &Sample) {
    std::println!("\n{path} (bound: {PAYOUT_LIMIT_PERCENT}% of each network limit)");
    std::println!("metric | used | network limit | used %");
    for (metric, used, limit) in s.rows() {
        std::println!(
            "{metric} | {used} | {limit} | {:.2}%",
            used as f64 / limit as f64 * 100.0
        );
    }
    for (metric, used, limit) in s.rows() {
        let bound = limit * PAYOUT_LIMIT_PERCENT / 100;
        assert!(
            used <= bound,
            "{path}: {metric} used {used}, over {bound} \
             ({PAYOUT_LIMIT_PERCENT}% of the network limit {limit})"
        );
    }
}

// ---------- the deal ----------

fn env() -> Env {
    let env = Env::new_with_config(EnvTestConfig {
        capture_snapshot_at_drop: false,
    });
    env.mock_all_auths();
    env.cost_estimate().budget().reset_unlimited();
    env
}

fn deal(env: &Env, rung: PayoutRung, margin_bps: u32) -> World {
    world_in_with_terms(
        env,
        Address::generate(env),
        Address::generate(env),
        Address::generate(env),
        Terms::new()
            .advances(1_500, 2_000)
            .payout(rung, margin_bps, 0),
    )
}

/// `n` members of `share_bps` each, every one with a wallet of its own.
fn leaves(env: &Env, n: u32, share_bps: u32) -> std::vec::Vec<MemberLeaf> {
    (0..n)
        .map(|i| {
            let mut bytes = [0u8; 32];
            bytes[..4].copy_from_slice(&i.to_be_bytes());
            bytes[31] = 0x87;
            MemberLeaf {
                member_hash: BytesN::from_array(env, &bytes),
                share_bps,
                wallet: Address::generate(env),
            }
        })
        .collect()
}

fn record(w: &World, leaves: &[MemberLeaf]) {
    let mut allocation = Vec::new(&w.env);
    for l in leaves.iter().take(MAX_ALLOCATION_MEMBERS as usize) {
        allocation.push_back(AllocationMember {
            member_hash: l.member_hash.clone(),
            share_bps: l.share_bps,
        });
    }
    w.contract.set_allocation(&allocation);
}

fn entry(l: &MemberLeaf, proof: &Vec<BytesN<32>>) -> MemberShare {
    MemberShare {
        member_hash: l.member_hash.clone(),
        share_bps: l.share_bps,
        wallet: l.wallet.clone(),
        proof: proof.clone(),
    }
}

/// A Rung 3 deal with all 200 members opted in to pushes, both advances
/// claimed into the pool and settled: the largest settlement and push the
/// contract can be asked for.
fn rung_3_with_200_opted_in() -> (
    World,
    std::vec::Vec<MemberLeaf>,
    std::vec::Vec<Vec<BytesN<32>>>,
) {
    let env = env();
    let w = deal(&env, PayoutRung::DirectByDefault, 500);
    let leaves = leaves(&env, MAX_ALLOCATION_MEMBERS, 50);
    record(&w, &leaves);
    let (root, proofs) = allocation_tree(&env, &leaves);
    w.contract.set_allocation_root(&root);
    for l in &leaves {
        w.contract.bind_member_wallet(&l.member_hash, &l.wallet);
    }
    (w, leaves, proofs)
}

// ---------- the paths ----------

/// An advance claimed into the member pool (#384), then the first member's
/// claim of it before settlement — the claim that writes the member's paid
/// total and switches on the early-claims flag.
#[test]
fn advances_into_the_pool_and_an_early_claim_fit() {
    let (w, leaves, proofs) = rung_3_with_200_opted_in();
    let c = &w.contract;
    c.lock();
    c.release_advance_1();
    let s = measure(
        &w.env,
        args_size(&c.address, "claim_advance_1", Vec::new(&w.env)),
        || {
            c.claim_advance_1();
        },
    );
    check("claim_advance_1 into the member pool", &s);

    let l = &leaves[199];
    let args = (
        l.member_hash.clone(),
        l.share_bps,
        l.wallet.clone(),
        proofs[199].clone(),
    );
    let s = measure(
        &w.env,
        args_size(&c.address, "claim_share", args.into_val(&w.env)),
        || {
            c.claim_share(&l.member_hash, &l.share_bps, &l.wallet, &proofs[199]);
        },
    );
    check("claim_share before settlement (first early claim)", &s);
}

/// `settle` on a Rung 3 deal whose 200 members are all opted in, then a full
/// push page after early claims, so every entry also reads the member's paid
/// total. The page emits `MAX_PUSH_SHARES` events.
#[test]
fn settling_200_opted_in_members_and_a_full_push_page_fit() {
    let (w, leaves, proofs) = rung_3_with_200_opted_in();
    let c = &w.contract;
    c.lock();
    c.release_advance_1();
    c.claim_advance_1();
    // A handful of early claims, so pushes take the paid-total read.
    for i in 0..5 {
        let l = &leaves[i];
        c.claim_share(&l.member_hash, &l.share_bps, &l.wallet, &proofs[i]);
    }
    c.mark_checkpoint();
    c.release_advance_2();
    c.claim_advance_2();
    c.ready_for_delivery();
    c.fund_remainder();
    c.confirm_delivery(&CONTRACTED_QUANTITY, &FULL_PRICE_GRADE);

    let s = measure(
        &w.env,
        args_size(&c.address, "settle", Vec::new(&w.env)),
        || {
            c.settle();
        },
    );
    check("settle, Rung 3, 200 opted-in members", &s);

    let mut page = Vec::new(&w.env);
    for i in 0..MAX_PUSH_SHARES as usize {
        page.push_back(entry(&leaves[i], &proofs[i]));
    }
    let args = (page.clone(),);
    let s = measure(
        &w.env,
        args_size(&c.address, "push_shares", args.into_val(&w.env)),
        || {
            assert_eq!(c.push_shares(&page), MAX_PUSH_SHARES);
        },
    );
    check("push_shares, a full page of 20 at 200 members", &s);
}

/// A claim against a root over 1,000 members: a 10-sibling proof. The
/// contract never enumerates the tree, so only the depth matters, and a
/// longer proof costs only the member who sends it.
#[test]
fn a_claim_with_a_1000_member_proof_fits() {
    let env = env();
    let w = deal(&env, PayoutRung::MemberClaims, 0);
    let leaves = leaves(&env, 1_000, 10);
    // The recorded list is capped at 200; its 200 × 10 bps is what shares
    // divide by. The root commits to all 1,000 wallets.
    record(&w, &leaves);
    let (root, proofs) = allocation_tree(&env, &leaves);
    w.contract.set_allocation_root(&root);
    w.drive_to_delivered();
    w.contract.settle();
    let i = 999;
    assert_eq!(proofs[i].len(), 10);
    let l = &leaves[i];
    let args = (
        l.member_hash.clone(),
        l.share_bps,
        l.wallet.clone(),
        proofs[i].clone(),
    );
    let s = measure(
        &env,
        args_size(&w.contract.address, "claim_share", args.into_val(&env)),
        || {
            w.contract
                .claim_share(&l.member_hash, &l.share_bps, &l.wallet, &proofs[i]);
        },
    );
    check("claim_share, 1,000-member root (10-deep proof)", &s);
}

/// The sweep reads the whole 200-member list to disclose the rounding
/// remainder (#377), so it grows with the allocation.
#[test]
fn the_sweep_at_200_members_fits() {
    let env = env();
    let w = deal(&env, PayoutRung::MemberClaims, 0);
    let leaves = leaves(&env, MAX_ALLOCATION_MEMBERS, 50);
    record(&w, &leaves);
    let (root, _) = allocation_tree(&env, &leaves);
    w.contract.set_allocation_root(&root);
    w.drive_to_delivered();
    w.contract.settle();
    w.set_time(w.contract.get_member_pool().unwrap().claim_deadline + 1);
    let s = measure(
        &env,
        args_size(&w.contract.address, "sweep_member_pool", Vec::new(&env)),
        || {
            w.contract.sweep_member_pool();
        },
    );
    check("sweep_member_pool, 200 members", &s);
}

/// The entitlement view (#385) scans the member list too. It is a read, run
/// by simulation, but a client still pays for it in the simulated budget.
#[test]
fn the_entitlement_view_at_200_members_fits() {
    let env = env();
    let w = deal(&env, PayoutRung::MemberClaims, 0);
    let leaves = leaves(&env, MAX_ALLOCATION_MEMBERS, 50);
    record(&w, &leaves);
    let (root, _) = allocation_tree(&env, &leaves);
    w.contract.set_allocation_root(&root);
    w.drive_to_remainder_funded();
    let last = leaves[199].member_hash.clone();
    let args = (last.clone(),);
    let s = measure(
        &env,
        args_size(
            &w.contract.address,
            "get_member_entitlement",
            args.into_val(&env),
        ),
        || {
            w.contract.get_member_entitlement(&last);
        },
    );
    check("get_member_entitlement, 200 members", &s);
}
