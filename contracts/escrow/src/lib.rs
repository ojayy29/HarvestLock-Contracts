//! HarvestLock escrow contract.
//!
//! One instance per commitment (PRD §4.8). Implements the state machine:
//!
//!   Draft -> Locked -> Advance1Released -> CheckpointPassed
//!         -> Advance2Released -> ReadyForDelivery -> Delivered -> Settled
//!
//! **Two-phase funding**, not one: `lock` escrows only the deposit
//! (`advance1_bps + advance2_bps` of `total_amount`) — not the whole
//! amount the way earlier versions of this contract did. The remainder
//! is escrowed later, at `fund_remainder`, once the cooperative signals
//! `ready_for_delivery`. This is a deliberate redesign, not a bug fix:
//! it's what makes "buyer default" a clean, contract-enforceable
//! deadline (`expire_remainder_window`) instead of something that has to
//! be asserted by a person. The mirror case — the cooperative never
//! delivering at all — gets its own deadline (`reclaim_on_nondelivery`),
//! since a contract can't detect "nobody showed up" the way it can
//! detect "nobody paid by the deadline."
//!
//! `cancel` is a mutual-consent unwind (PRD §7) reachable from any state
//! up through `ReadyForDelivery` — see its doc comment. `reassign_buyer`
//! (PRD §4.8) transfers the buyer position, three-party-consented, over
//! the same range. `Defaulted` and `Forfeited` cover the *uncontested*,
//! deadline-triggered failure cases only.
//!
//! `flag_dispute` (PRD's must-have "dispute flagging with defined
//! escalation") lets any one of the three named parties freeze a
//! commitment into `Disputed` from `Locked` through `Delivered`, which
//! blocks every other state-changing call for free (none of them ever
//! accept `Disputed` as a required status). `resolve_dispute` (unanimous
//! three-party consent) or `expire_dispute_window` (permissionless, once
//! `dispute_deadline` passes) both restore the exact pre-dispute status —
//! this still isn't arbitration of *who was right*, just a bounded pause,
//! same non-goal as before; see `flag_dispute`'s own doc comment for the
//! full reasoning and its one known limitation (other deadlines on the
//! commitment don't pause while a dispute is open).
//!
//! All absolute deadlines here follow one boundary rule: the recorded
//! deadline timestamp is the *last* second on which the original window
//! is still open, and every deadline-triggered failure path opens
//! strictly after it. So at `now == deadline`, `lock`, `fund_remainder`,
//! `fund_fx_shortfall` and `resolve_dispute` still succeed, while
//! `expire_remainder_window`, `expire_fx_shortfall_window`,
//! `reclaim_on_nondelivery` and `expire_dispute_window` still refuse — a
//! payment and a default can never both be legal in the same second.
//! Each of those four boundaries is pinned at the exact timestamp by its
//! own test (#112–#115), not just by a clearly-before/clearly-after pair.
//!
//! Advance tranches use claimable-balance-equivalent semantics, built
//! natively in this contract rather than via classic Stellar
//! `ClaimableBalanceEntry` interop (HANDOFF.md explains why): opening a
//! tranche starts a claim window; the cooperative can `claim_*` within it;
//! the buyer can `reclaim_*` once it's passed and nobody claimed. Both
//! tranches must be resolved (claimed or expired) before `settle` will
//! run — see `settle`'s doc comment for why that's required rather than
//! `settle` inferring an outcome for whatever's left unresolved.
//!
//! `set_allocation` records each member farmer's entitlement share as a
//! salted hash — PRD's allocation ledger, record-only in v1 (Transparency
//! Ladder Rung 1, PRD §4.9's own stated default): `settle` doesn't
//! pro-rate a payout across members, it stays a lump sum to the
//! cooperative wallet, with the ledger providing on-chain transparency
//! into what each member is owed off-chain. See its doc comment for the
//! NDPA-erasability reasoning behind the salted-hash design.
//!
//! `oracle_rate` reads a live FX rate from a [Reflector](https://reflector.network)
//! SEP-40 oracle (`reflector.rs`), with a caller-configured staleness
//! bound (PRD §16.3) — a stale or missing quote is a hard error, never a
//! silently-old number. `initialize`'s `oracle_config` is `Option`al:
//! `None` for a plain deal that needs no conversion, `Some` for a deal
//! denominated in a currency the settlement token doesn't natively track
//! (PRD §4.2's NGN-unit-of-account design). Reflector's live testnet
//! fiat-rate oracle does not currently quote NGN at all (verified via a
//! real `stellar contract invoke ... -- assets` call — see
//! `reflector.rs`) — the same category of gap PRD §4.4 already named
//! for commodity prices, just discovered here for the currency-
//! conversion half too; `price_asset` works with anything Reflector
//! does quote today (this session's tests use GBP), and activates for
//! NGN the day Reflector adds it, no code change needed.
//!
//! **PRD §4.2's option (b) — buyer tops up or is refunded at
//! settlement — is now wired in**, a product decision made explicitly
//! rather than assumed (the PRD names three options and leaves the
//! choice to pilot partners). `resolve_fx_shortfall` — permissionless,
//! reachable once `Delivered` with both advance tranches already
//! resolved, so the comparison uses final, settled figures rather than
//! a snapshot that could still change — reads a fresh oracle rate,
//! converts `oracle_config.denominated_amount` (the deal's true value
//! in the selected asset, adjusted by `confirm_delivery`'s `settlement_bps`)
//! into the settlement token, and compares it against what's actually
//! escrowed. A shortfall (the settlement currency strengthened enough
//! since funding that the escrowed amount no longer covers the
//! obligation) has to be paid in by the buyer via `fund_fx_shortfall`
//! before `settle` will run; missing that deadline is
//! `expire_fx_shortfall_window`, which reuses `Status::Defaulted` —
//! the *same* immediate-permanent-bar consequence
//! `expire_remainder_window`'s buyer-default already carries, by
//! product decision, not by accident, and for free at the API layer
//! since the existing reputation machinery already reacts to any fresh
//! transition into `Defaulted`. One-time and computed exactly once per
//! commitment: re-resolving later against a different rate would let
//! either side game the number by choosing when to call it.
//!
//! **The "waiting on a fresh quote" signal (#1)**: a stale quote still
//! refuses `resolve_fx_shortfall` outright (`Error::OracleStale`) — and
//! because a Soroban invocation that returns `Err` rolls back every state
//! write it made, that refusal can't itself record *why* settlement is
//! stuck. `refresh_fx_quote_status` — permissionless, same reasoning as
//! `resolve_fx_shortfall` — is the write that refusal can't be: it runs
//! the same staleness check and records the answer in
//! `Commitment::fx_quote_stale`, which `get_commitment` surfaces so the
//! API/indexers/UI can show "waiting on a fresh quote" instead of a
//! caller having to infer that from a failed `resolve_fx_shortfall` call.
//! Deliberately a boolean flag alongside `fx_resolved`, not a new
//! `Status` variant: this is a condition on one sub-step of settlement,
//! not a position in the deal's lifecycle (the commitment is still
//! `Delivered`), and a new variant would force every status-matching
//! guard, `StatusChanged` consumer, and off-chain reputation mapping to
//! learn about an oracle-side delay none of them act on. The flag gates
//! nothing — `resolve_fx_shortfall` still enforces staleness itself — so
//! its worst-case failure is a misleading display, never a wrong payout.
//!
//! **Storage lifetime (#98)**: every persistent fact this contract keeps —
//! the `Commitment` struct, the allocation ledger, the oracle config, and
//! the dispute fields (which live *inside* `Commitment`, not under
//! separate keys) — is instance storage, i.e. one `ContractData` ledger
//! entry with one TTL, and nothing here uses `env.storage().persistent()`
//! or `temporary()`. Soroban does **not** extend a contract instance's
//! TTL merely because the contract was called, and a commitment can
//! legitimately sit in `Draft` or `Locked` with no deadline forcing
//! anyone to act; so every read path funnels through `load`, which
//! re-rents the entry when its remaining lifetime has decayed below half
//! the network maximum (see `bump_instance_ttl`'s doc comment). The full
//! key-by-key audit, the residual expiry risk, and the operational
//! mitigations live in `docs/storage-ttl.md`.
//!
//! **The state machine is declared once, not once per function (#227)**:
//! every status guard on a state-changing call is a single
//! `require_status(&c, Method::X)` lookup into the one const transition
//! table below (`Method` + `Method::allowed_from`). Read that table top to
//! bottom and you have the whole machine: which method each status admits,
//! and — via its `None` rows — which two calls are deliberately not
//! status-gated at all (`claim_advance_*`/`reclaim_advance_*`, whose
//! windows stay actionable while a dispute is open; see `Method`'s doc).
//! Nothing in this file may re-state a source-status list by hand: a new
//! guard is a new table row, so the "Disputed blocks everything" property
//! and the "pre-delivery range" are each written once instead of a dozen
//! times. The guard *order* (status first, then flags, then deadlines) is
//! untouched by that centralization, which is what keeps the existing
//! error-ordering expectations valid.
//!
//! **Yield-bearing escrow and receivable financing (#429–#432)**:
//! `configure_yield` (Draft-only, buyer + cooperative consent) lets the idle
//! part of the deposit earn yield in a lending pool between `lock` and the
//! tranche/terminal payouts that need it; the yield is distributed per an
//! agreed `YieldRecipient`, a pool that cannot pay leaves a
//! `PendingWithdrawal` for `retry_withdrawal` instead of failing the call, and
//! an insolvent pool's loss is written off per an agreed `LossBearer`.
//! `assign_receivable` routes the cooperative's terminal payouts to a lender
//! first, up to a cap. Off by default: with neither configured, every path
//! moves exactly the amounts it did before. Full design, accounting rules and
//! threat analysis: `docs/yield-and-receivables.md`.
//!
//! Those items keep their `///` docs to a short summary and carry the longer
//! rationale in `//` comments: every `///` line on a contract type, event or
//! entry point is embedded in the WASM's `contractspecv0` section, and the
//! contract is close to the network's 128 KiB code-size cap.
//!
//! **Test builds assert the same invariants on every write (#225)**:
//! `save` calls `Commitment::check_invariants` under
//! `cfg(any(test, feature = "testutils"))`, so the field doc comments that
//! state things like "0 = not yet opened" or "`Draft` whenever `status`
//! isn't `Disputed`" are checked by every test that writes state, not only
//! by whoever rereads them. It compiles out of the release WASM entirely.
//!
//! **#455–#458 batch**: `initialize` also takes an immutable
//! `CommitmentMeta` (#456, stored on `Commitment.meta`, returned by
//! `get_metadata` and in `get_commitment_view`, and published in the
//! `CommitmentCreated` event; `COMMITMENT_VIEW_SCHEMA_VERSION` is 3) and an
//! optional `PriceIndexConfig` (#455, index-linked adjustment within an
//! agreed band: `lock` snapshots the index base, `settle` applies the
//! participated move clamped to `band_bps`, and a stale/missing quote falls
//! back to the fixed price). `claim_all_open_tranches` (#457) claims every
//! open tranche in one cooperative-auth call. `settle_and_distribute` from
//! #457 is not built: Rung 1's allocation ledger holds salted hashes, not
//! payable addresses.

#![no_std]
#![warn(missing_docs)]

#[cfg(test)]
extern crate std;

mod reflector;

/// The shared test harness (#274): one copy of the fixtures, constants and
/// clock helpers behind every suite — the in-crate unit tests in
/// `src/test.rs` and the integration suites in `tests/`. Declared here rather
/// than duplicated so the two can't drift; see the module's own docs for how
/// each suite reaches it and why the integration suites need the `testutils`
/// feature (which `Cargo.toml`'s self dev-dependency turns on for them).
#[cfg(any(test, feature = "testutils"))]
pub mod testutils;

use reflector::{Asset as ReflectorAsset, PriceData, ReflectorPulseClient};
use soroban_sdk::auth::{ContractContext, InvokerContractAuthEntry, SubContractInvocation};
use soroban_sdk::{
    contract, contracterror, contractevent, contractimpl, contracttype, symbol_short, token,
    xdr::ToXdr, Address, Bytes, BytesN, Env, IntoVal, Symbol, Val, Vec,
};

// Build metadata embedded in the WASM's `contractmetav0` custom section (#246),
// so a deployed contract can say which version and source it came from without
// a lookup in CHANGELOG.md. Read it back with:
//
//   stellar contract info meta --wasm target/wasm32v1-none/release/harvestlock_escrow.wasm
//
// Both values come from Cargo, so there is one place to change each:
// `version` from `contracts/escrow/Cargo.toml`'s `version` (kept in step with
// the deployment line per docs/versioning.md §5), `repository` from the
// workspace `[workspace.package] repository`. Deliberately no timestamp, git
// hash or other build-environment value: those would differ between two clean
// builds of the same commit and break the `build-wasm` reproducibility check.
// See docs/versioning.md §6.
soroban_sdk::contractmeta!(
    key = "version",
    val = concat!("escrow-v", env!("CARGO_PKG_VERSION"))
);
soroban_sdk::contractmeta!(key = "repository", val = env!("CARGO_PKG_REPOSITORY"));

/// Maximum number of entries `initialize` accepts in `grade_price_bps`.
/// Deliberately generous — the PRD's grading examples are 3 tiers (A/B/C),
/// so 16 leaves headroom for any realistic refinement while keeping the
/// schedule's per-call iteration and storage cost bounded. See the
/// `GradeScheduleTooLong` error.
pub const MAX_GRADE_ENTRIES: u32 = 16;

/// Maximum number of members `set_allocation` accepts. Anchored to PRD
/// §16.3, which sizes the disbursement design against a 200-farmer
/// cooperative ("200 payments of ~$50", "across 200 members") — the
/// largest real membership this product is specified for. A list meaningfully
/// longer than that is a caller mistake, not a bigger cooperative. See the
/// `AllocationTooLarge` error.
pub const MAX_ALLOCATION_MEMBERS: u32 = 200;

/// Maximum number of advance tranches, including the two fixed tranches
/// (tranche 1 and tranche 2). Caps consented extra tranches (#440) at two
/// mid-season top-ups while keeping every per-tranche loop in `settle`,
/// `resolve_fx_shortfall`, `available_actions` and `get_commitment_view`
/// bounded and cheap. See `Error::TrancheCapReached`.
pub const MAX_TRANCHES: u32 = 4;

/// Largest `OracleConfig::denominated_amount` `initialize` accepts (#247):
/// the biggest value for which `bps_amount(denominated_amount, 10_000)` —
/// `denominated_amount * 10_000`, the largest multiply `resolve_fx_shortfall`
/// performs on it, since `settlement_bps` never exceeds 10_000 — still fits
/// in an `i128`. Anything above would make settlement trap on overflow
/// rather than be refused up front with `InvalidOracleConfig`.
///
/// This bounds only the `bps_amount` step. The later
/// `ngn_owed * rate.price` multiply depends on a live oracle value that
/// `initialize` cannot know, and is the F4 finding pinned in
/// `tests/oracle_fault_injection.rs`.
pub const MAX_DENOMINATED_AMOUNT: i128 = i128::MAX / 10_000;

/// Most records a TWAP may request (#420). Cost at this bound is measured in
/// `tests/reflector_oracle_costs.rs` and recorded in `docs/gas-costs.md`.
const MAX_TWAP_RECORDS: u32 = 12;

/// Scale every rate is normalised to when two oracle sources are configured
/// (#419), so neither source's availability decides how the result is read.
const DUAL_SOURCE_DECIMALS: u32 = 14;

/// Largest `total_amount` `initialize` accepts.
///
/// `bps_amount` computes `total * bps / 10_000`, and every bps value it is
/// ever called with is bounded by 10_000 (`advance1_bps + advance2_bps` is
/// checked at `initialize`; a single tranche is one of those two). With
/// `overflow-checks = true` in the release profile, a `total_amount` above
/// `i128::MAX / 10_000` makes that multiplication trap in `lock`,
/// `claim_advance_*`, `deposit_amount` and `settle` — long after the call
/// that supplied the bad value. Rejecting it at `initialize` keeps the
/// failure at the call that took the input, and makes every `bps_amount`
/// call site overflow-free by construction. See `Error::AmountTooLarge`.
pub const MAX_TOTAL_AMOUNT: i128 = i128::MAX / 10_000;

/// Maximum number of times `flag_dispute` may be called per commitment.
/// Only a lapsed dispute window (resolved by `expire_dispute_window`) counts
/// against the cap; a unanimous `resolve_dispute` does not.
/// Three covers any realistic round of parallel good-faith attempts and
/// closes the stalling attack documented in `docs/dispute-stalling.md`.
/// See `Error::DisputeCapReached`.
pub const MAX_DISPUTE_FLAGS: u32 = 3;

/// Maximum caller bounty in basis points allowed on permissionless terminal
/// expiry calls (#453). Capped at 100 bps (1.00% of the swept balance) so a
/// keeper can cover transaction fees without materially reducing the
/// beneficiary's recovery or encouraging predatory extraction. Default is `0`
/// (disabled). See `Error::InvalidCallerBounty`.
pub const MAX_CALLER_BOUNTY_BPS: u32 = 100;

/// Maximum number of dispute evidence digests that may be anchored on chain
/// per commitment (#445). Bounds instance storage and iteration cost while
/// giving all three parties ample room for receipts, inspection reports, and
/// rebuttals. See `Error::EvidenceCapReached`.
pub const MAX_DISPUTE_EVIDENCE: u32 = 16;

/// Most arbiters a panel may hold (#442). Bounds the per-dispute ballot list
/// and the pairwise tally.
pub const MAX_PANEL_ARBITERS: u32 = 7;

/// Longest negotiation, commit, or reveal window a panel may be configured
/// with (#442): 30 days each, so the panel's own windows add at most 90 days
/// to a dispute.
pub const MAX_PANEL_WINDOW_SECS: u64 = 30 * 24 * 60 * 60;

/// The lifecycle state of a commitment. Advances monotonically through the
/// main sequence; `Disputed` is a re-entrant pause; `Settled`, `Cancelled`,
/// `Defaulted`, and `Forfeited` are terminal states from which no further
/// state-changing call will succeed.
#[contracttype]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Status {
    /// Initial state after `initialize`. No funds have been escrowed yet.
    Draft,
    /// Deposit (`advance1_bps + advance2_bps` of `total_amount`) escrowed.
    /// Set by `lock`.
    Locked,
    /// Tranche 1 claim window open. Set by `release_advance_1`.
    Advance1Released,
    /// Mid-season checkpoint attested by the warehouse operator. Set by
    /// `mark_checkpoint`.
    CheckpointPassed,
    /// Tranche 2 claim window open. Set by `release_advance_2`.
    Advance2Released,
    /// The cooperative has signaled intent to deliver — opens the
    /// remainder-payment window. See module docs.
    ReadyForDelivery,
    /// Delivery confirmed by the warehouse operator. Set by
    /// `confirm_delivery`. Advance tranches must still be resolved before
    /// `settle` will run.
    Delivered,
    /// Final settlement paid out. Terminal success state. Set by `settle`.
    Settled,
    /// Mutual cancellation (buyer + cooperative consent). Remaining escrow
    /// returned to the buyer. Set by `cancel`.
    Cancelled,
    /// Buyer failed to fund the remainder before its deadline. Uncontested
    /// by construction — the deadline either passed or it didn't.
    Defaulted,
    /// Cooperative never reached `Delivered` before the overall delivery
    /// deadline. Also uncontested by construction. Deliberately a
    /// separate variant from `Defaulted`, not a reuse of it — the two
    /// represent opposite parties' failure, and collapsing them into one
    /// status would make an already-settled commitment's history
    /// ambiguous about who actually failed to perform.
    Forfeited,
    /// Commitment frozen by `flag_dispute`. Blocks every other
    /// state-changing call by construction (none of them accept `Disputed`
    /// as a required status). Lifted by `resolve_dispute` (unanimous
    /// three-party consent), `expire_dispute_window` (timeout), or terminated
    /// by `resolve_dispute_split` / `arbiter_rule_split` into `SettledBySplit`.
    Disputed,
    /// Dispute terminated by an agreed or arbitrated partial split of the
    /// remaining escrow balance (#443). Terminal state — no further
    /// state-changing calls are accepted. Set by `resolve_dispute_split`
    /// (buyer + cooperative consent) or `arbiter_rule_split` (arbiter ruling).
    SettledBySplit,
}

/// Whose authorization a callable action needs, as advertised by
/// [`Self::available_actions`].
#[contracttype]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AuthParty {
    /// No `require_auth()` at all — anyone may submit the call.
    Anyone,
    /// The commitment's current `buyer`.
    Buyer,
    /// The commitment's `cooperative`.
    Cooperative,
    /// The commitment's `warehouse_operator`.
    WarehouseOperator,
    /// Both the buyer and the cooperative (deduplicated by address).
    BuyerAndCooperative,
    /// All three named parties (buyer, cooperative, warehouse operator),
    /// deduplicated by address.
    AllParties,
    /// Any one of the three named parties, authenticating as the `flagger`
    /// it passes. Strangers are refused with `Error::NotAParty`.
    AnyNamedParty,
    /// Current buyer, cooperative, **and** the incoming buyer supplied as
    /// `new_buyer` — the three signatures `reassign_buyer` requires.
    BuyerCooperativeAndNewBuyer,
    /// Current buyer, cooperative, **and** the incoming operator supplied as
    /// `new_operator` — the three signatures `reassign_operator` requires.
    BuyerCooperativeAndNewOperator,
    /// Current buyer **and** the incoming buyer supplied as `new_buyer` — the
    /// two signatures `transfer_buyer` requires. The cooperative's consent is
    /// the approval it recorded earlier.
    BuyerAndNewBuyer,
    /// Either the buyer or the cooperative, authenticating as the `payer` it
    /// passes to `fund_arbiter_fee`. Strangers are refused with `Error::NotAParty`.
    BuyerOrCooperative,
    /// The commitment's configured `arbiter` (from `DataKey::ArbiterConfig` or
    /// `DataKey::EscalationConfig`).
    Arbiter,
    /// The cooperative **and** the lender supplied as `lender` (or, for
    /// `revoke_receivable`, the lender already on record) — the two
    /// signatures `assign_receivable` / `revoke_receivable` require (#432).
    CooperativeAndLender,
    /// Any member of the configured arbiter panel, authenticating as the
    /// `arbiter` it passes. Others are refused with `Error::NotAPanelArbiter`.
    PanelArbiter,
}

/// The timestamp, if any, that bounds a callable action. The variant says
/// which side of the boundary the action lives on, so a client can tell
/// "claim closes at T" from "expiry opens just after T" without knowing
/// each function's guard by heart.
#[contracttype]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActionDeadline {
    /// No deadline gates this action in the current state.
    None,
    /// Legal while `env.ledger().timestamp() <= T`.
    Inclusive(u64),
    /// Legal once `env.ledger().timestamp() > T`.
    Exclusive(u64),
}

/// One state-changing call that the current commitment permits.
#[contracttype]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Action {
    /// The public entry-point to invoke, as a Soroban `Symbol` (e.g.
    /// `"claim_advance_1"`).
    pub function: Symbol,
    /// Which party (or parties) must authorize the call.
    pub auth: AuthParty,
    /// The timestamp boundary that gates this action, if any.
    pub deadline: ActionDeadline,
}

/// Errors returned by contract entry points. Each variant is encoded as a
/// fixed `u32` discriminant (`#[contracterror]`) so the generated host value
/// is stable across builds and can be matched by off-chain clients without
/// inspecting source.
#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq, PartialOrd, Ord)]
#[repr(u32)]
pub enum Error {
    AlreadyInitialized = 1,
    NotInitialized = 2,
    InvalidState = 3,
    InvalidBps = 4,
    ZeroAmount = 5,
    InvalidWindow = 6,
    NotYetOpened = 7,
    AlreadyClaimed = 8,
    AlreadyExpired = 9,
    ClaimWindowPassed = 10,
    ClaimWindowNotPassed = 11,
    /// A tranche is neither claimed nor expired yet — `settle` refuses to
    /// run until someone resolves it via `claim_advance_*` or
    /// `reclaim_advance_*`.
    // See `settle`'s doc comment for why this is a hard requirement, not
    // just a nicety.
    TrancheUnresolved = 12,
    RemainderAlreadyFunded = 13,
    /// `fund_remainder` called after `remainder_deadline` has *strictly*
    /// passed — the deadline second itself is still in time.
    RemainderWindowPassed = 14,
    /// `expire_remainder_window` called at or before
    /// `remainder_deadline` — the deadline second itself still belongs to
    /// the buyer's funding window, so expiry needs strictly more than the
    /// deadline, not merely the deadline.
    RemainderWindowNotPassed = 15,
    /// `confirm_delivery` called while `ReadyForDelivery` but the buyer
    /// hasn't funded the remainder yet.
    RemainderNotFunded = 16,
    /// `reclaim_on_nondelivery` called at or before `delivery_deadline` —
    /// the deadline second itself still belongs to the cooperative.
    DeliveryDeadlineNotPassed = 17,
    /// `contracted_quantity` was zero at `initialize`.
    InvalidQuantity = 18,
    /// `grade_price_bps` was empty, or contained an entry over 10_000
    /// (a grade worth more than the pre-agreed full unit price) at
    /// `initialize`.
    InvalidGradeSchedule = 19,
    /// `confirm_delivery`'s `grade_index` didn't land inside
    /// `grade_price_bps`.
    InvalidGradeIndex = 20,
    /// `set_allocation` called a second time — the allocation ledger is
    /// one-time and immutable once recorded.
    AllocationAlreadySet = 21,
    /// `set_allocation`'s `members` was empty, or the sum of every
    /// entry's `share_bps` exceeded 10_000.
    InvalidAllocation = 22,
    /// `get_allocation` called before `set_allocation` ever ran.
    AllocationNotSet = 23,
    /// The supplied oracle config has one of these problems:
    /// - both asset fields are present or both are missing;
    /// - `max_age_secs == 0`: a zero staleness bound would reject every
    ///   real quote, which is never what a caller actually wants (that's
    ///   what leaving `oracle_config` as `None` is for); or
    /// - `denominated_amount <= 0` or `> MAX_DENOMINATED_AMOUNT` (#247):
    ///   a non-positive value would make `resolve_fx_shortfall` owe the
    ///   cooperative nothing after a full delivery, and an oversized one
    ///   would overflow `bps_amount` and trap at settlement.
    InvalidOracleConfig = 24,
    /// `oracle_rate` or `resolve_fx_shortfall` called but `initialize`
    /// never set an `oracle_config` for this commitment — the only two
    /// functions that read the oracle at all (#124).
    OracleNotConfigured = 25,
    /// The configured Reflector oracle returned `None` for
    /// the configured asset — it doesn't quote that asset at all
    /// (call the oracle's own `assets()` to check what it does quote).
    OraclePriceUnavailable = 26,
    /// The most recent quote is older than `oracle_config.max_age_secs`
    /// allows (PRD §16.3's staleness bound) — refused rather than
    /// returned, since a caller silently getting a too-old rate is worse
    /// than getting no rate at all.
    OracleStale = 27,
    /// `resolve_fx_shortfall` called a second time — one-time and
    /// immutable, same reasoning as `set_allocation`: re-resolving later
    /// against a different rate would let either side game the number
    /// by choosing when to call it.
    FxAlreadyResolved = 28,
    /// `fund_fx_shortfall`/`expire_fx_shortfall_window`/`settle` called
    /// before `resolve_fx_shortfall` has run for an oracle-configured
    /// commitment.
    FxNotResolved = 29,
    /// `settle` called while a resolved FX shortfall is still unfunded.
    FxShortfallUnfunded = 30,
    /// `fund_fx_shortfall`/`expire_fx_shortfall_window` called but
    /// `resolve_fx_shortfall` found no shortfall at all (the escrowed
    /// amount already covered the fresh-rate-converted obligation) —
    /// there's nothing to fund or expire.
    NoFxShortfall = 31,
    /// `fund_fx_shortfall` called a second time.
    FxShortfallAlreadyFunded = 32,
    /// `fund_fx_shortfall` called after `fx_shortfall_deadline` has
    /// *strictly* passed — too late to cure, though the deadline second
    /// itself is still in time.
    // `expire_fx_shortfall_window` is the only path left from here.
    FxShortfallWindowPassed = 33,
    /// `expire_fx_shortfall_window` called at or before
    /// `fx_shortfall_deadline` — the deadline second itself still belongs
    /// to the buyer's funding window, matching `fund_fx_shortfall`'s own
    /// inclusive cut-off (`now > deadline`).
    FxShortfallWindowNotPassed = 34,
    /// `flag_dispute`'s `flagger` argument wasn't the buyer, cooperative,
    /// or warehouse operator — only a named party to the deal can flag
    /// one, not an arbitrary third address.
    NotAParty = 35,
    /// `expire_dispute_window` called at or before `dispute_deadline` — the
    /// deadline second itself is still inside the freeze.
    // Only that timeout path can produce this: `resolve_dispute` has no
    // deadline gate at all. (Either call made while `status` isn't
    // `Disputed` is covered by the same `InvalidState` every other
    // status-gated call already uses.)
    DisputeWindowNotPassed = 36,
    /// `initialize`'s `grade_price_bps` held more than
    /// `MAX_GRADE_ENTRIES` entries — longer than any real grading
    /// schedule needs, and unbounded work the contract shouldn't accept.
    GradeScheduleTooLong = 37,
    /// `set_allocation`'s `members` held more than
    /// `MAX_ALLOCATION_MEMBERS` entries — beyond the PRD's specified
    /// cooperative scale, and unbounded storage the contract shouldn't
    /// accept.
    AllocationTooLarge = 38,
    /// `initialize`'s `total_amount` exceeded `MAX_TOTAL_AMOUNT`
    /// (`i128::MAX / 10_000`) — a commitment whose `bps_amount` arithmetic
    /// would overflow, and therefore one that could never be locked or
    /// settled.
    // Refused at the call that supplied the value (#249).
    AmountTooLarge = 39,
    /// The configured Reflector oracle returned a zero or negative price;
    /// non-positive exchange rates cannot produce a valid settlement amount.
    OraclePriceInvalid = 40,
    /// `expire_delivery_window` called before `delivery_deadline +
    /// remainder_window_secs` has strictly passed.
    // The permissionless fallback is intentionally delayed past the buyer's
    // own reclaim window to give the buyer time to act first.
    DeliveryGraceWindowNotPassed = 41,
    /// `flag_dispute` called after the per-commitment `MAX_DISPUTE_FLAGS`
    /// cap has been reached.
    // Only `expire_dispute_window` lapsals count against the cap;
    // `resolve_dispute` (unanimous consent) does not.
    DisputeCapReached = 42,
    /// `confirm_delivery` called after `delivery_deadline` has *strictly*
    /// passed (`now > delivery_deadline`).
    // The deadline second itself still belongs to the operator's
    // confirmation window; strictly after it, only `reclaim_on_nondelivery`
    // is legal (#199).
    DeliveryDeadlinePassed = 43,
    /// The oracle conversion's numerator or decimal divisor cannot be
    /// represented as an `i128`; settlement must not trap on unusable oracle
    /// values.
    OracleConversionOutOfRange = 44,
    /// The configured Reflector oracle returned a quote timestamp later than
    /// the current ledger timestamp; future quotes cannot satisfy freshness.
    OracleTimestampInFuture = 45,
    /// The configured oracle contract could not answer at all (#245): the
    /// cross-contract `lastprice` or `decimals` call failed in a way the
    /// host lets the caller recover from.
    // That covers an `oracle_config.oracle_contract` with no contract
    // deployed behind it, a callee that panics or traps, and a callee whose
    // reply doesn't decode as the expected type. Distinct from
    // `OraclePriceUnavailable`, which means the oracle *did* answer and
    // quotes no such asset.
    //
    // Not every failure can become this error: the host still aborts the
    // whole invocation, with no contract error to return, when the callee
    // uses up the transaction's shared CPU/memory budget. See the header of
    // `tests/oracle_fault_injection.rs` for which failures are recoverable
    // and which still abort.
    OracleUnavailable = 46,
    /// `lock` called after `delivery_deadline` has *strictly* passed (`now
    /// > delivery_deadline`) — the deadline second itself is still in time,
    /// matching every other deadline here.
    // The delivery window is the cooperative's time to perform and it
    // starts at `initialize` (see `Commitment::delivery_deadline`), so a
    // lock that lands after it would hand the buyer an immediate
    // `reclaim_on_nondelivery` — a `Forfeited` strike against a cooperative
    // that never had a window to deliver in (#277).
    LockAfterDeliveryDeadline = 47,
    /// `extend_delivery_deadline` was asked to move the deadline backwards
    /// or leave it unchanged.
    DeliveryDeadlineNotExtended = 48,
    /// `flag_dispute` (with an `evidence_hash`) or `add_evidence` would exceed
    /// `MAX_DISPUTE_EVIDENCE` anchored hashes for this commitment (#445).
    EvidenceCapReached = 49,
    /// `configure_arbitration` or `configure_arbiter` called a second time —
    /// terms are one-time and immutable once fixed (#444, #446).
    ArbiterAlreadyConfigured = 50,
    /// An arbitration or escalation method was called with no arbiter
    /// configured (#444, #446).
    ArbiterNotConfigured = 51,
    /// `configure_arbitration` received invalid parameters: negative or
    /// oversized `fee_amount` / `bond_amount` (`> MAX_TOTAL_AMOUNT`),
    /// `buyer_fee_bps > 10_000`, `ruling_window_secs == 0`, or `arbiter`
    /// equal to `buyer` or `cooperative` (#446). Also returned by
    /// `configure_arbiter` / `configure_arbiter_panel` for an arbiter who is a
    /// party, a panel that is empty, too large or has duplicates, or a
    /// threshold outside `1..=arbiters.len()`; and by `reassign_buyer` /
    /// `reassign_operator` when the incoming party is an arbiter (#441, #442).
    InvalidArbiterConfig = 52,
    /// `fund_arbiter_fee` called by a party whose share is already funded, or
    /// after the full arbitration fee has already been escrowed (#446).
    ArbiterFeeAlreadyFunded = 53,
    /// `accept_arbitration` called before both parties' shares of the arbiter
    /// fee have been funded (#446).
    ArbiterFeeNotFunded = 54,
    /// `accept_arbitration` called when the arbiter has already accepted and
    /// posted the no-show bond (#446).
    ArbitrationAlreadyAccepted = 55,
    /// `arbiter_rule_split` or `forfeit_arbiter_bond` called when no arbiter
    /// has accepted the dispute (#446).
    ArbitrationNotAccepted = 56,
    /// `arbiter_rule_split` called strictly after `ruling_deadline` — the
    /// arbiter's ruling window has closed and the bond is subject to
    /// `forfeit_arbiter_bond` (#446).
    RulingWindowPassed = 57,
    /// `forfeit_arbiter_bond` called at or before `ruling_deadline` — the
    /// deadline second itself still belongs to the arbiter's ruling window (#446).
    RulingWindowNotPassed = 58,
    /// `expire_dispute_window` called while an accepted arbitration holds an
    /// active arbiter bond — the arbitration must conclude via
    /// `arbiter_rule_split`, party settlement (`resolve_dispute` /
    /// `resolve_dispute_split`), or `forfeit_arbiter_bond` first (#446).
    ArbitrationActive = 59,
    /// `configure_yield` called a second time — the yield strategy, its
    /// distribution policy and its loss-bearer rule are one-time and immutable
    /// once agreed in `Draft` (#429, #430, #431).
    YieldAlreadyConfigured = 60,
    /// A yield-only method (`retry_withdrawal`) was called on a commitment
    /// with no `YieldConfig` (#431).
    YieldNotConfigured = 61,
    /// `configure_yield` received invalid parameters: `max_utilisation_bps`
    /// outside `1..=10_000`, a `YieldRecipient::Split` share over 10_000 bps,
    /// or a `pool` equal to the settlement token or to this contract (#429).
    InvalidYieldConfig = 62,
    /// `retry_withdrawal` called with nothing to retry: no pending payout is
    /// queued and no funds of a terminal commitment remain in the pool (#431).
    NoPendingWithdrawal = 63,
    /// `assign_receivable` called while an assignment is already on record —
    /// revoke it (with the lender's consent) before assigning again (#432).
    ReceivableAlreadyAssigned = 64,
    /// `revoke_receivable` called with no receivable assignment on record (#432).
    ReceivableNotAssigned = 65,
    /// `assign_receivable` received an `amount_cap` outside
    /// `1..=MAX_TOTAL_AMOUNT`, or a `lender` equal to the cooperative (#432).
    InvalidReceivable = 66,
    /// `initialize`'s `price_index_config` was `Some` with
    /// `max_age_secs == 0` or a `participation_bps`/`band_bps` over
    /// 10_000.
    InvalidPriceIndexConfig = 67,
    /// `escalate_dispute` or `arbiter_rule` called at or before
    /// `escalation_deadline` (`now <= escalation_deadline`): the negotiation
    /// window is still open and arbiter authority opens strictly after it
    /// (#444).
    NegotiationWindowNotPassed = 68,
    /// `escalate_dispute` called when the active dispute has already been
    /// escalated to the arbiter (#444).
    DisputeAlreadyEscalated = 69,
    /// `flag_dispute_with_reason` called with `DisputeReason::Grade`: per
    /// `docs/dispute-scope.md`, grade disputes are adjudicated exclusively
    /// through the warehouse operator's grading appeals process, not on-chain
    /// escrow arbitration (#449).
    GradeDisputeUseOperatorAppeals = 70,
    /// `arbiter_rule` requested a `RulingOutcome` that is not permitted for
    /// the active dispute's `DisputeReason` (#449).
    DisallowedDisputeOutcome = 71,
    /// `initialize_rollover` called with a `previous_escrow` that is
    /// self-referential, uninitialized, unreachable, or not in terminal
    /// `Status::Settled` (#450).
    PredecessorNotSettled = 72,
    /// `initialize_rollover` called with a `buyer` or `cooperative` that does
    /// not match the settled predecessor commitment's parties (#450).
    RolloverPartyMismatch = 73,
    /// `initialize`'s `floor_price_per_unit` was negative or exceeded
    /// `total_amount` (#451).
    InvalidFloorPrice = 74,
    /// `settle` called while a computed floor-price top-up has not been
    /// funded by the buyer (#451).
    FloorTopupUnfunded = 75,
    /// `fund_floor_topup` or `expire_floor_topup_window` called when no
    /// floor-price top-up is required (`floor_topup_amount == 0`) (#451).
    NoFloorTopup = 76,
    /// `fund_floor_topup` or `expire_floor_topup_window` called after the
    /// floor-price top-up has already been funded (#451).
    FloorTopupAlreadyFunded = 77,
    /// `fund_floor_topup` called strictly after `floor_topup_deadline`
    /// (`now > floor_topup_deadline`) (#451).
    FloorTopupWindowPassed = 78,
    /// `expire_floor_topup_window` called at or before `floor_topup_deadline`
    /// (`now <= floor_topup_deadline`) (#451).
    FloorTopupWindowNotPassed = 79,
    /// `cancel_with_unwind` received invalid unwind terms — e.g.
    /// `RepaidByDate` not strictly in the future (`date <= now`), or
    /// `OffsetAgainstSuccessor` pointing at this escrow contract itself (#452).
    InvalidUnwindTerms = 80,
    /// `initialize`'s `caller_bounty_bps` exceeded `MAX_CALLER_BOUNTY_BPS`
    /// (#453).
    InvalidCallerBounty = 81,
    /// A bounty-enabled expiry call was passed this escrow contract's own
    /// address as the bounty recipient (#453).
    InvalidBountyRecipient = 82,
    /// `expire_draft` called on a commitment initialized without a draft
    /// expiry (`draft_expiry_secs == 0`) (#454).
    DraftExpiryNotSet = 83,
    /// `expire_draft` called at or before `draft_deadline`
    /// (`now <= draft_deadline`) (#454).
    DraftNotExpired = 84,
    /// `lock` called strictly after `draft_deadline` (`now > draft_deadline`
    /// when a draft expiry is configured) (#454).
    DraftExpired = 85,
    /// `transfer_buyer` was asked to move the position to an address the
    /// cooperative has not approved with `set_buyer_approval`, or whose
    /// approval it has revoked.
    BuyerNotApproved = 86,
    /// `lock` could not put the attached cover in force: its provider has not
    /// funded it, its season is over, or the premium transfer failed.
    CoverNotActivated = 87,
    /// `add_tranche` called when the commitment already has [`MAX_TRANCHES`]
    /// tranches (the two fixed tranches plus the extra ones) (#440).
    TrancheCapReached = 88,
    /// A tranche index passed to `add_tranche`'s downstream callers or to
    /// `claim_advance`/`reclaim_advance` does not exist (#440).
    InvalidTranche = 89,
    /// `configure_depeg_breaker` called a second time — the depeg circuit
    /// breaker is agreed once, in `Draft`, and never changed (#417).
    DepegAlreadyConfigured = 90,
    /// `configure_depeg_breaker` received invalid parameters: not exactly
    /// one asset selector, `max_age_secs == 0`, `peg_price <= 0`,
    /// `depeg_threshold_bps` outside `1..=10_000`, `max_hold_secs` outside
    /// `1..=MAX_PEG_HOLD_SECS`, or `buyer_loss_share_bps > 10_000`, or an
    /// oracle address that is the settlement token or this escrow (#417).
    InvalidDepegConfig = 91,
    /// `check_peg` called on a commitment with no depeg circuit breaker
    /// configured (#417).
    DepegNotConfigured = 92,
    /// `settle` called while a peg hold is open (`now <= expires_at`): the
    /// settlement token is off its peg and the agreed hold has not yet run
    /// out. Wait for `check_peg` to record a recovery, or for the hold to
    /// expire (#417).
    PegHoldActive = 93,
    /// `settle` read the settlement token's price outside the agreed depeg
    /// band and no peg hold has been opened yet. Call `check_peg` to open
    /// the hold; this error cannot record it itself, since a failed call
    /// writes nothing (#417).
    DepegDetected = 94,
    /// A `RulingOutcome::SettleAsAttested` was requested for a dispute flagged
    /// before `Delivered`: there is no attestation to settle on (#441).
    DeliveryNotAttested = 95,
    /// `commit_panel_vote` or `reveal_panel_vote` called by an address that is
    /// not on the configured panel (#442).
    NotAPanelArbiter = 96,
    /// `commit_panel_vote` called after `commit_deadline` (#442).
    PanelCommitClosed = 97,
    /// The arbiter has already committed (or already revealed) its vote for
    /// this dispute (#442).
    PanelVoteAlreadyCast = 98,
    /// `reveal_panel_vote` called at or before `commit_deadline` (#442).
    PanelRevealNotOpen = 99,
    /// `reveal_panel_vote` called after `reveal_deadline` (#442).
    PanelRevealClosed = 100,
    /// `reveal_panel_vote` called by an arbiter that never committed (#442).
    PanelVoteNotCommitted = 101,
    /// The revealed vote and salt do not hash to the arbiter's commitment
    /// (#442).
    PanelCommitmentMismatch = 102,
    /// `tally_panel` called while a vote can still be cast or revealed (#442).
    PanelVotingOpen = 103,
    /// `tally_panel` found no single outcome with enough votes (a tie, a split
    /// vote, or too few reveals). The dispute ends through `resolve_dispute`,
    /// `resolve_dispute_split`, or `expire_dispute_window` instead (#442).
    PanelNoRuling = 104,
    /// `expire_dispute_window` refused because the panel reached a ruling that
    /// `tally_panel` has not applied yet (#442).
    PanelRulingPending = 105,
    /// The two oracle sources differ by more than `max_divergence_bps` (#419).
    // Nothing resolves until they agree.
    OraclePricesDiverged = 106,
    /// Oracle records cover under half of the TWAP window (#420).
    OracleHistoryTooThin = 107,
    /// `set_member_registry` called when one is already configured (#391).
    /// The registry is immutable once agreed: repointing it mid-commitment
    /// would strand every member already registered under the old one.
    MemberRegistryAlreadySet = 108,
    /// A member-uniqueness call was made on a commitment with no registry
    /// configured (#391).
    MemberRegistryNotSet = 109,
    /// `set_allocation` was refused because the configured registry reports a
    /// member as already counted by another live commitment (#391, PRD
    /// §16.3). The cooperatives can agree an explicit two-party override for
    /// legitimate multi-crop membership.
    MemberAlreadyCommitted = 110,
    /// `release_members` was called before the commitment reached a terminal
    /// status (#391). A live commitment's members stay counted.
    MemberReleaseNotTerminal = 111,
    /// `set_allocation_root` called when one is already set (#388). The root
    /// is immutable: a root that can change after `lock` is one the buyer
    /// never agreed to.
    AllocationRootAlreadySet = 112,
    /// A Rung 2 claim was made on a commitment with no allocation root (#388).
    AllocationRootNotSet = 113,
    /// `claim_share`'s proof does not reconstruct the committed root (#388).
    InvalidProof = 114,
    /// This member has already claimed their share (#388).
    MemberAlreadyClaimed = 115,
    /// The claim window has closed, or the pool has already been swept (#388).
    ClaimWindowClosed = 116,
    /// `sweep_member_pool` called while the claim window is still open (#388).
    ClaimWindowOpen = 117,
    /// `coop_margin_bps` is over 10_000, or non-zero in a rung other than
    /// `DirectByDefault` (#378).
    InvalidCoopMargin = 118,
    /// The call needs a different `payout_rung` than the one agreed at
    /// `initialize` (#378, #379): an allocation root on a Rung 1 commitment,
    /// or a push or wallet binding outside Rung 3.
    PayoutRungMismatch = 119,
    /// `lock` in Rung 2 or 3 without an allocation root (#378). Those rungs
    /// pay members from the root, and it cannot be committed after `lock`.
    AllocationRootRequired = 120,
    /// The member's wallet was bound less than
    /// `wallet_rebind_cooldown_secs` ago (#379).
    WalletRebindTooSoon = 121,
    /// The wallet to bind is this contract or the cooperative itself (#379).
    InvalidMemberWallet = 122,
    /// `push_shares` was given more than `MAX_PUSH_SHARES` entries (#378).
    PushBatchTooLarge = 123,
    /// `agree_fallback_rate` called before the fallback grace period has
    /// strictly passed since the last failed oracle probe (#422).
    FallbackGraceNotPassed = 124,
    /// `agree_fallback_rate` or `settle` attempted to use a fallback rate
    /// while a fresh oracle quote is still available (#422).
    FreshOracleAvailable = 125,
    /// `agree_fallback_rate` called when a fallback rate has already been
    /// agreed for this commitment — the rate is one-time and immutable (#422).
    FallbackRateAlreadySet = 126,
    /// `settle` asked to use the fallback rate but none has been agreed yet (#422).
    FallbackRateNotSet = 127,
    /// `settle` received a `max_slippage_bps` over 10_000 (#423).
    InvalidSlippageBps = 128,
    /// The on-chain swap returned less than `min_out`, breaching the slippage
    /// bound; `settle` fell back to paying the cooperative in the escrow token
    /// instead (#423).
    SwapSlippageBreached = 129,
    /// `settle` requested a swap but no router is configured for this
    /// commitment (#423).
    SwapNotConfigured = 130,
    /// The router contract could not answer at all (unreachable, panicking, or
    /// undecodable reply) (#423).
    RouterUnavailable = 131,
    /// `claim_share` before settlement found nothing new to pay this member:
    /// every advance funded so far has already been claimed (#384). Their
    /// settlement share becomes claimable when `settle` funds it.
    NothingToClaim = 132,
    /// `get_member_entitlement` was asked about a member hash that is not
    /// in the recorded allocation (#385).
    MemberNotInAllocation = 133,
    /// `confirm_delivery_with_evidence` received a [`DeliveryEvidence`] out of
    /// bounds: `moisture_bp` over 10_000, `aflatoxin_ppb` over 1_000_000_000,
    /// or an all-zero `evidence_hash` (#411).
    InvalidDeliveryEvidence = 134,
}

/// Instance-storage keys. All persistent state for a commitment lives under
/// exactly these keys in a single `ContractData` instance-storage entry —
/// see the module doc's storage section and `docs/storage-ttl.md`.
#[contracttype]
pub enum DataKey {
    /// The `Commitment` struct — the main lifecycle record. Present once
    /// `initialize` has run.
    Commitment,
    /// Present only once `set_allocation` has run — absence, not an
    /// empty `Vec`, is how `get_allocation` distinguishes "never set"
    /// from a (rejected-at-write-time, so never actually reachable)
    /// empty list.
    Allocation,
    /// Present only when `initialize`'s `oracle_config` was `Some` —
    /// absence means this commitment needs no currency conversion.
    OracleConfig,
    /// Present while the cooperative approves this address to become the
    /// buyer through `transfer_buyer`. Persistent storage, one entry per
    /// address, so the list never adds to the instance entry every call loads.
    ApprovedBuyer(Address),
    /// Present only while `set_cover` has a parametric cover attached.
    Cover,
    /// Present only once `configure_arbiter` has run (#444) — absence means
    /// no arbiter escalation path is configured for this commitment.
    EscalationConfig,
    /// Present only while `status == Status::Disputed` (#444, #449) — stores
    /// the active dispute's categorized reason, escalation deadline, and
    /// escalation flag. Cleared whenever the dispute ends.
    DisputeContext,
    /// Present only when `cancel_with_unwind` has run (#452) — records the
    /// mutually agreed treatment of already-claimed advances.
    UnwindTerms,
    /// On-chain anchored dispute evidence digests (`Vec<DisputeEvidence>`),
    /// bounded by `MAX_DISPUTE_EVIDENCE` (#445).
    DisputeEvidence,
    /// Optional arbitration configuration (`ArbiterConfig`) set once in
    /// `Draft` by buyer + cooperative consent (#446).
    ArbiterConfig,
    /// Active arbitration accounting (`ArbitrationState`) while arbitration
    /// fees or an arbiter no-show bond are held during a dispute (#446).
    Arbitration,
    /// What a split paid the cooperative (`i128`), for `get_receivable_view`.
    /// Present only after an agreed split or a `SplitFunds` ruling.
    SplitPaid,
    /// Optional yield strategy (`YieldConfig`) agreed once in `Draft` by buyer
    /// + cooperative consent (#429, #430, #431). Absence means the deposit is
    /// never supplied anywhere — Rung 1 behaviour, unchanged.
    YieldConfig,
    /// Yield accounting (`YieldState`): principal currently in the pool, yield
    /// withdrawn but not yet distributed, and the pending-withdrawal queue.
    /// Present only once a yield-configured commitment has moved funds.
    YieldState,
    /// The cooperative's receivable assignment (`ReceivableAssignment`), if
    /// any (#432).
    Receivable,
    /// Consented extra advance tranches beyond the two fixed tranches (#440).
    /// Stores a `Vec<ExtraTranche>` in the same instance entry as
    /// `Commitment`, so it shares the instance TTL. Absence means the
    /// commitment has only its two fixed tranches.
    ExtraTranches,
    /// Present only when `initialize`'s `price_index_config` was `Some` —
    /// absence means settlement uses a fixed price.
    PriceIndexConfig,
    /// The index value captured when `lock` ran — the base an
    /// index-linked adjustment is measured against. Absent if no index is
    /// configured or the feed was stale/missing at lock time, in which
    /// case `settle` falls back to the fixed price.
    PriceIndexBase,
    /// The one-time fallback FX rate agreed by the three parties when every
    /// oracle is unavailable (#422). Absent until `agree_fallback_rate` runs.
    FallbackRate,
    /// Optional on-chain swap router configuration for `settle` (#423).
    /// Absent means `settle` always pays the cooperative in the escrow token.
    RouterConfig,
    /// Ledger timestamp when `fx_quote_stale` was last flipped to `true` by
    /// `refresh_fx_quote_status` — anchors the fallback grace window for
    /// `agree_fallback_rate` (#422). Absent until the first stale probe.
    FallbackGraceStarted,
    /// Optional arbiter panel (`PanelConfig`), set once in `Draft` (#442).
    PanelConfig,
    /// The active dispute's panel windows and ballots (`PanelState`). Present
    /// only while `Disputed` with a panel configured (#442).
    PanelState,
    /// Optional depeg circuit breaker (`DepegConfig`) agreed once in `Draft`
    /// by buyer + cooperative consent (#417). Absence means `settle` never
    /// checks the settlement token's peg.
    DepegConfig,
    /// The commitment's one peg hold (`PegHold`), present once `check_peg`
    /// has seen the settlement token off its peg (#417).
    PegHold,
    /// Optional member-uniqueness registry (`Address`), agreed once in
    /// `Draft` by buyer + cooperative consent (#391). Absence means this
    /// commitment makes no cross-contract uniqueness check — Rung 1
    /// behaviour, unchanged.
    MemberRegistry,
    /// Optional `AllocationCommitment` (Rung 2, #388). Absence means this
    /// commitment settles Rung 1: one lump sum to the cooperative.
    AllocationRoot,
    /// The claimable `MemberPool`, present from the first payment into it —
    /// an advance claim (#384) or `settle` — until it is swept (Rung 2, #388).
    MemberPool,
    /// `bool` marker that one member has claimed. One persistent entry per
    /// claimant, written by the claimant: a bitmap in the instance entry
    /// would be a hot value every claim rewrites and every call loads.
    MemberClaimed(BytesN<32>),
    /// `i128` — everything ever paid into the member pool: the members'
    /// part of each advance tranche the cooperative claimed (#384) plus the
    /// members' part of the settlement. Each share is a fraction of this,
    /// not of what is left, so a claim amount does not depend on how many
    /// others have already claimed.
    MemberPoolFunded,
    /// `PayoutTerms` agreed at `initialize` (#378, #379). Absent means the
    /// Rung 1 defaults (`Transparent`, no margin, no cooldown), so a
    /// commitment that agreed nothing new stores nothing new.
    PayoutTerms,
    /// `MemberWallet` a member bound for Rung 3 pushes (#379). One
    /// persistent entry per bound member.
    MemberWallet(BytesN<32>),
    /// `i128` — what one member has been paid by claims made before the
    /// commitment ended (#384), so a later claim pays only the difference.
    /// One persistent entry per member who claimed an advance share early;
    /// a member who only ever claims once, after `settle`, never gets one.
    MemberPaid(BytesN<32>),
    /// `bool`, present once any member has claimed before the commitment
    /// ended (#384). Until then no `MemberPaid` entry can exist, so a final
    /// claim or a push skips reading one: a commitment whose members only
    /// claim after `settle` pays exactly what it did before.
    MemberEarlyClaims,
    /// `DeliveryEvidence` the operator committed with
    /// `confirm_delivery_with_evidence` (#411). Absent when delivery was
    /// confirmed without evidence, so a commitment that records none stores
    /// nothing new. Written once, at the `ReadyForDelivery → Delivered`
    /// transition, and never rewritten.
    DeliveryEvidence,
}

/// Arbiter escalation configuration for a commitment (#444).
///
/// Configured once by mutual buyer + cooperative consent via
/// `configure_arbiter`. The arbiter gains authority to rule on an active
/// dispute only strictly after `negotiation_window_secs` has elapsed from
/// `flag_dispute` / `flag_dispute_with_reason` (`now > escalation_deadline`).
#[contracttype]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EscalationConfig {
    /// Address authorized to issue a binding ruling via `arbiter_rule` once
    /// the negotiation window has strictly passed.
    pub arbiter: Address,
    /// Duration, in seconds, after a dispute is flagged during which only the
    /// named parties may resolve via `resolve_dispute` and arbiter calls are
    /// rejected (`now <= escalation_deadline`). Must be `> 0`.
    pub negotiation_window_secs: u64,
}

/// Categorized reason code for flagging a dispute (#449).
///
/// Each valid reason maps to an explicit allowlist of [`RulingOutcome`]s
/// enforced on-chain by `arbiter_rule`. [`Self::Grade`] is deliberately
/// rejected at flag time with [`Error::GradeDisputeUseOperatorAppeals`] so
/// callers are pointed directly to the warehouse operator's grading appeals
/// process (`docs/dispute-scope.md`).
#[contracttype]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DisputeReason {
    /// Alleged failure by the cooperative to deliver as contracted.
    NonDelivery,
    /// Contested delivered quantity or shortfall outside standard attestation.
    Quantity,
    /// Alleged bad-faith conduct or contract breach by a counterparty.
    CounterpartyConduct,
    /// Contested remainder, FX top-up, or settlement payment obligation.
    Payment,
    /// General dispute reason not covered by a narrower category (also the
    /// default recorded by legacy `flag_dispute`).
    Other,
    /// Contested crop quality grade — rejected on-chain with
    /// [`Error::GradeDisputeUseOperatorAppeals`]; must go through the
    /// warehouse operator's grading appeals process per `docs/dispute-scope.md`.
    Grade,
}

/// Binding resolution outcome an arbiter (`arbiter_rule`) or an arbiter panel
/// (`tally_panel`) may order once the negotiation window has strictly passed
/// (#444, #449, #442).
#[contracttype]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RulingOutcome {
    /// Lift the dispute freeze and restore `dispute_pre_status`; no funds move.
    Resume,
    /// Unwind the commitment (`Status::Cancelled`) and refund the current
    /// escrow balance to `buyer`.
    CancelAndRefund,
    /// Record cooperative non-delivery (`Status::Forfeited`) and refund the
    /// current escrow balance to `buyer`.
    ForfeitToBuyer,
    /// Record buyer default (`Status::Defaulted`) and sweep the current escrow
    /// balance to `cooperative`.
    DefaultToCooperative,
    /// Settle the dispute (`Status::Settled`) by splitting the current escrow
    /// balance between `cooperative` (`coop_bps / 10_000`) and `buyer` (the
    /// remainder).
    SplitFunds,
    /// Uphold the operator's attestation: pay exactly what `settle` would pay
    /// and enter `Status::Settled` (#441). Only for a dispute flagged from
    /// `Delivered`, with everything `settle` requires already resolved.
    SettleAsAttested,
}

impl DisputeReason {
    /// Returns `true` iff `outcome` is permitted for a dispute flagged under
    /// `self` (#449).
    ///
    /// Enforced on-chain by `arbiter_rule` and pinned exhaustively across the
    /// full `DisputeReason × RulingOutcome` matrix:
    /// - `Grade`: no on-chain outcomes (rejected at flag time).
    /// - `NonDelivery`: `Resume`, `CancelAndRefund`, `ForfeitToBuyer`.
    /// - `Quantity`: `Resume`, `SplitFunds`, `SettleAsAttested`.
    /// - `Payment`: `Resume`, `DefaultToCooperative`, `SplitFunds`,
    ///   `SettleAsAttested`.
    /// - `CounterpartyConduct`: all six outcomes.
    /// - `Other`: `Resume`, `CancelAndRefund`, `SplitFunds`, `SettleAsAttested`.
    ///
    /// Pure helper — no auth required.
    pub fn allows_outcome(self, outcome: RulingOutcome) -> bool {
        match self {
            DisputeReason::Grade => false,
            DisputeReason::NonDelivery => matches!(
                outcome,
                RulingOutcome::Resume
                    | RulingOutcome::CancelAndRefund
                    | RulingOutcome::ForfeitToBuyer
            ),
            DisputeReason::Quantity => matches!(
                outcome,
                RulingOutcome::Resume | RulingOutcome::SplitFunds | RulingOutcome::SettleAsAttested
            ),
            DisputeReason::Payment => matches!(
                outcome,
                RulingOutcome::Resume
                    | RulingOutcome::DefaultToCooperative
                    | RulingOutcome::SplitFunds
                    | RulingOutcome::SettleAsAttested
            ),
            DisputeReason::CounterpartyConduct => true,
            DisputeReason::Other => matches!(
                outcome,
                RulingOutcome::Resume
                    | RulingOutcome::CancelAndRefund
                    | RulingOutcome::SplitFunds
                    | RulingOutcome::SettleAsAttested
            ),
        }
    }
}

/// Active dispute metadata persisted while `status == Status::Disputed`
/// (#444, #449). Cleared whenever the dispute ends.
#[contracttype]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DisputeContext {
    /// Categorized reason the active dispute was flagged under.
    pub reason: DisputeReason,
    /// Ledger timestamp after which arbiter escalation opens
    /// (`now > escalation_deadline`), or `0` if no arbiter was configured.
    pub escalation_deadline: u64,
    /// `true` once `escalate_dispute` has recorded escalation for the active
    /// dispute window.
    pub escalated: bool,
}

/// A k-of-n arbiter panel with commit-reveal voting (#442). Agreed once, in
/// `Draft`, by buyer + cooperative via `configure_arbiter_panel`; mutually
/// exclusive with the single-arbiter configurations.
#[contracttype]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PanelConfig {
    /// The panel: `1..=MAX_PANEL_ARBITERS` distinct addresses, none of them a
    /// named party.
    pub arbiters: Vec<Address>,
    /// Matching votes an outcome needs, in `1..=arbiters.len()`.
    pub threshold: u32,
    /// Seconds after a dispute is flagged before votes may be committed.
    pub negotiation_window_secs: u64,
    /// Seconds the commit phase lasts after the negotiation window.
    pub commit_window_secs: u64,
    /// Seconds the reveal phase lasts after the commit phase.
    pub reveal_window_secs: u64,
}

/// One revealed panel vote (#442). Two votes match only if both fields match.
#[contracttype]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PanelVote {
    /// The outcome voted for.
    pub outcome: RulingOutcome,
    /// The cooperative's share for `SplitFunds`; `0` for any other outcome.
    pub coop_bps: u32,
}

/// One arbiter's ballot for the active dispute (#442).
#[contracttype]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PanelBallot {
    /// The arbiter that committed.
    pub arbiter: Address,
    /// The hash it committed to; see [`panel_commitment`].
    pub commitment: BytesN<32>,
    /// The vote once revealed, empty until then. (A list of at most one:
    /// `Option` of a contract struct is not supported by `#[contracttype]`.)
    pub vote: Vec<PanelVote>,
}

/// The panel's phases and ballots for the active dispute (#442).
#[contracttype]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PanelState {
    /// Votes may be committed while `commit_opens < now <= commit_deadline`.
    pub commit_opens: u64,
    /// Votes may be revealed while `commit_deadline < now <= reveal_deadline`.
    /// Also identifies the dispute round inside the vote hash.
    pub commit_deadline: u64,
    /// Last second a vote may be revealed.
    pub reveal_deadline: u64,
    /// Ballots in commit order, at most one per arbiter.
    pub ballots: Vec<PanelBallot>,
}

/// The hash an arbiter commits to with `commit_panel_vote` (#442).
///
/// `sha256("HLPANEL1" || xdr(escrow) || xdr(arbiter) || commit_deadline ||
/// outcome || coop_bps || salt)`, where the addresses are XDR `ScVal`s, the
/// integers are big-endian (8, 4 and 4 bytes), `outcome` is the variant's
/// position in [`RulingOutcome`] and `salt` is 32 random bytes.
///
/// The arbiter's own address is part of the hash, so copying another
/// arbiter's commitment yields one the copier can never reveal. Compute this
/// off-chain: an entry point would send the secret vote to an RPC node.
///
/// Pure helper — no auth required.
pub fn panel_commitment(
    env: &Env,
    escrow: &Address,
    arbiter: &Address,
    commit_deadline: u64,
    vote: PanelVote,
    salt: &BytesN<32>,
) -> BytesN<32> {
    let mut preimage = Bytes::from_slice(env, b"HLPANEL1");
    preimage.append(&escrow.to_xdr(env));
    preimage.append(&arbiter.to_xdr(env));
    preimage.extend_from_array(&commit_deadline.to_be_bytes());
    preimage.extend_from_array(&(vote.outcome as u32).to_be_bytes());
    preimage.extend_from_array(&vote.coop_bps.to_be_bytes());
    preimage.extend_from_array(&salt.to_array());
    env.crypto().sha256(&preimage).into()
}

/// One member's leaf in the allocation commitment (Transparency Ladder Rung 2;
/// see `docs/transparency-ladder.md` §5).
///
/// `sha256(0x00 || member_hash || be32(share_bps) || wallet_xdr)`. The `0x00`
/// prefix is domain separation against [`allocation_node`]'s `0x01`: without
/// it a 64-byte leaf preimage could be presented as an interior node, which is
/// the second-preimage attack every Merkle distribution has to defend against.
///
/// Pure helper — no auth required, callable by anyone, so a client can build
/// the same leaf the contract will.
pub fn allocation_leaf(
    env: &Env,
    member_hash: &BytesN<32>,
    share_bps: u32,
    wallet: &Address,
) -> BytesN<32> {
    let mut preimage = Bytes::from_slice(env, &[0u8]);
    preimage.extend_from_array(&member_hash.to_array());
    preimage.extend_from_array(&share_bps.to_be_bytes());
    preimage.append(&wallet.to_xdr(env));
    env.crypto().sha256(&preimage).into()
}

/// One interior node of the allocation commitment: `sha256(0x01 || lo || hi)`,
/// where `lo`/`hi` are the two children in ascending byte order.
///
/// Pure helper — no auth required.
///
/// Hashing the sorted pair is what removes the leaf index from a proof: the
/// verifier does not need to know whether a sibling was on the left or the
/// right. See `docs/transparency-ladder.md` §5.
pub fn allocation_node(env: &Env, a: &BytesN<32>, b: &BytesN<32>) -> BytesN<32> {
    let (lo, hi) = if a.to_array() <= b.to_array() {
        (a, b)
    } else {
        (b, a)
    };
    let mut preimage = Bytes::from_slice(env, &[1u8]);
    preimage.extend_from_array(&lo.to_array());
    preimage.extend_from_array(&hi.to_array());
    env.crypto().sha256(&preimage).into()
}

/// Recompute an allocation root from a leaf and its bottom-up sibling path.
///
/// Pure helper — no auth required. A client can call this to check a proof
/// before paying for a transaction that would fail.
pub fn allocation_root_from_proof(
    env: &Env,
    leaf: &BytesN<32>,
    proof: &Vec<BytesN<32>>,
) -> BytesN<32> {
    let mut node = leaf.clone();
    for sibling in proof.iter() {
        node = allocation_node(env, &node, &sibling);
    }
    node
}

/// One member's share of a funded member pool (`docs/transparency-ladder.md`
/// §7): `funded * share_bps / total_share_bps`, floored.
///
/// Pure helper — no auth required. The contract pays exactly this from
/// `claim_share` and `push_shares`; a client can call it to show a member
/// what they will receive. It reads no other member, so no member's payout
/// depends on the order the list is in or on who claims first (#377).
pub fn member_share(funded: i128, share_bps: u32, total_share_bps: u32) -> i128 {
    if total_share_bps == 0 || share_bps == 0 || funded <= 0 {
        return 0;
    }
    // A leaf can claim at most the whole pool, whatever share it names.
    let capped = share_bps.min(total_share_bps);
    // `floor(funded * capped / total)`, computed without the product: a pool
    // near `MAX_TOTAL_AMOUNT` times 10_000 bps would overflow i128 (#386).
    // Since `capped <= total`, neither term below can overflow.
    let total = total_share_bps as i128;
    let capped = capped as i128;
    (funded / total) * capped + (funded % total) * capped / total
}

/// The rounding remainder of a funded member pool (#377): what is left after
/// every member in `members` is paid their [`member_share`].
///
/// Pure helper — no auth required. Always `0 <= remainder < members.len()`
/// smallest units, because each member loses less than one unit to the floor.
/// `sweep_member_pool` pays it to the cooperative and discloses it in
/// [`AllocationRemainder`].
pub fn allocation_remainder(
    funded: i128,
    members: &Vec<AllocationMember>,
    total_share_bps: u32,
) -> i128 {
    let mut paid: i128 = 0;
    for m in members.iter() {
        paid += member_share(funded, m.share_bps, total_share_bps);
    }
    if paid >= funded {
        0
    } else {
        funded - paid
    }
}

/// Most entries one `push_shares` call accepts (#378). Each entry is a proof
/// walk, one persistent write and one token transfer, so the cap keeps a page
/// well inside the per-transaction entry and CPU limits (`docs/gas-costs.md`).
pub const MAX_PUSH_SHARES: u32 = 20;

/// How already-claimed advances are treated when a commitment is mutually
/// cancelled via [`EscrowContract::cancel_with_unwind`] (PRD §7, #452).
///
/// Remaining unclaimed escrow still held by the contract always returns to the
/// buyer immediately; this schedule records the agreed disposition of advances
/// that already left escrow, with **no reputation penalty** to either party.
#[contracttype]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UnwindTerms {
    /// Already-claimed advances are forgiven; the cooperative retains them
    /// with no further obligation.
    Forgiven,
    /// Already-claimed advances are credited/offset against the named
    /// successor commitment contract.
    OffsetAgainstSuccessor(Address),
    /// Already-claimed advances will be repaid off-chain by the given Unix
    /// timestamp (seconds). Must be strictly greater than the current ledger
    /// timestamp at cancellation time.
    RepaidByDate(u64),
}

/// One on-chain anchored dispute evidence digest (#445).
///
/// Only the 32-byte digest (e.g. SHA-256 of an off-chain evidence bundle) is
/// stored on chain; raw documents stay off-chain so PII remains erasable per
/// NDPA without touching immutable ledger history.
#[contracttype]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DisputeEvidence {
    /// Named party (`buyer`, `cooperative`, or `warehouse_operator`) that
    /// anchored this digest.
    pub submitter: Address,
    /// Fixed 32-byte digest anchoring the off-chain evidence artifact.
    pub evidence_hash: BytesN<32>,
    /// Ledger timestamp when the digest was anchored.
    pub submitted_at: u64,
}

/// Pre-agreed arbitration parameters set once in `Draft` by buyer and
/// cooperative consent (#446).
#[contracttype]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArbiterConfig {
    /// Designated arbiter address authorized to accept and rule on a dispute.
    pub arbiter: Address,
    /// Total arbitration fee in the settlement token's smallest unit.
    /// Must be in `0..=MAX_TOTAL_AMOUNT`.
    pub fee_amount: i128,
    /// Buyer's share of `fee_amount`, in basis points (`0..=10_000`).
    /// Buyer pays `fee_amount * buyer_fee_bps / 10_000`; cooperative pays
    /// `fee_amount - buyer_fee` so both shares sum to `fee_amount` exactly.
    pub buyer_fee_bps: u32,
    /// No-show bond posted by the arbiter upon calling `accept_arbitration`.
    /// Must be in `0..=MAX_TOTAL_AMOUNT`.
    pub bond_amount: i128,
    /// Duration (in seconds) after acceptance within which the arbiter must
    /// issue a ruling before `forfeit_arbiter_bond` becomes callable. Must be > 0.
    pub ruling_window_secs: u64,
}

/// Lifecycle phase of an arbitration case inside `Status::Disputed` (#446).
#[contracttype]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArbitrationPhase {
    /// No arbitration is active for the current dispute.
    None,
    /// One party has funded its share of the arbiter fee; waiting for the other.
    Funding,
    /// Full arbiter fee is escrowed; waiting for the arbiter to accept and post bond.
    FeeFunded,
    /// Arbiter has accepted and posted the no-show bond; ruling window is open.
    Accepted,
}

/// Active arbitration accounting for the current dispute (#446).
///
/// Tracks every arbitration stroop separately from the underlying deal escrow
/// so arbitration fees and the arbiter's bond can never leak into escrow
/// sweeps or split calculations.
#[contracttype]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArbitrationState {
    /// Current phase of arbitration.
    pub phase: ArbitrationPhase,
    /// `true` once the buyer's share of `fee_amount` has been satisfied.
    pub buyer_fee_funded: bool,
    /// `true` once the cooperative's share of `fee_amount` has been satisfied.
    pub cooperative_fee_funded: bool,
    /// Exact token amount funded by the buyer toward the arbiter fee.
    pub buyer_fee_paid: i128,
    /// Exact token amount funded by the cooperative toward the arbiter fee.
    pub cooperative_fee_paid: i128,
    /// Exact no-show bond currently escrowed by the arbiter.
    pub bond_held: i128,
    /// Ledger timestamp by which the arbiter must issue a ruling (0 unless
    /// `phase == ArbitrationPhase::Accepted`).
    pub ruling_deadline: u64,
}

impl ArbitrationState {
    fn inactive() -> Self {
        Self {
            phase: ArbitrationPhase::None,
            buyer_fee_funded: false,
            cooperative_fee_funded: false,
            buyer_fee_paid: 0,
            cooperative_fee_paid: 0,
            bond_held: 0,
            ruling_deadline: 0,
        }
    }

    fn total_held(&self) -> i128 {
        self.buyer_fee_paid + self.cooperative_fee_paid + self.bond_held
    }
}

/// Who receives the yield the escrowed deposit earns in the lending pool
/// (#430). Agreed once, in `Draft`, as part of `YieldConfig`.
#[contracttype]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum YieldRecipient {
    /// All yield to the buyer — the natural default: compensation for the
    /// cost of capital the buyer locked up.
    Buyer,
    /// All yield to the cooperative — a sweetener on the deal.
    Cooperative,
    /// The cooperative's share, in basis points (`0..=10_000`); the buyer
    /// receives the rest, so the two legs always sum to the yield exactly.
    Split(u32),
}

// A loss is applied to the principal payout legs still owed when the pool's
// reported position falls below the principal supplied to it. The bearer's
// legs are written down first; any loss beyond what they can absorb falls on
// the other side's legs (a party can only lose what is still owed to it — the
// escrow cannot claw back a payout it already made).
/// Who absorbs principal lost to an insolvent lending pool (#431). Agreed
/// once, in `Draft`, as part of `YieldConfig`.
#[contracttype]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LossBearer {
    /// The buyer's legs absorb the loss first.
    Buyer,
    /// The cooperative's legs (its own residual first, then any lender
    /// carve-out under a receivable assignment) absorb the loss first.
    Cooperative,
    /// Every owed leg is written down in proportion to its size.
    ProRata,
}

// `pool` is a lending-pool adapter exposing three calls — see
// `docs/yield-and-receivables.md`:
//
// - `supply(from: Address, amount: i128)` — pulls `amount` of the settlement
//   token from `from` (this contract authorizes exactly that transfer);
// - `withdraw(from: Address, to: Address, amount: i128)` — sends up to
//   `amount` back to `to`; may send less (partial liquidity) or fail;
// - `balance(id: Address) -> i128` — the underlying value of `id`'s position.
//
// The escrow never trusts a return value: every supply and withdrawal is
// measured by the change in its own token balance, so a pool that lies,
// short-pays, or fails can delay a payout but never inflate one.
/// The optional yield strategy for the idle deposit (#429), its distribution
/// policy (#430) and its pool-insolvency loss rule (#431). Set once, in
/// `Draft`, by `configure_yield` with buyer + cooperative consent; absent
/// means the escrow never supplies anything anywhere (Rung 1, unchanged).
#[contracttype]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct YieldConfig {
    /// The lending-pool (Blend adapter) contract the idle deposit is supplied to.
    pub pool: Address,
    /// The most of the deposit, in basis points (`1..=10_000`), that may be
    /// supplied at once. The amount actually supplied at `lock` is the smaller
    /// of this cap and the deposit minus tranche 1 (which stays liquid, since
    /// it can be released immediately).
    pub max_utilisation_bps: u32,
    /// Who receives the yield (#430).
    pub recipient: YieldRecipient,
    /// Who absorbs a pool-insolvency loss (#431).
    pub loss_bearer: LossBearer,
}

/// Which party a payout (or a queued pending withdrawal) is owed to.
#[contracttype]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PayoutParty {
    /// The commitment's buyer.
    Buyer,
    /// The commitment's cooperative.
    Cooperative,
    /// The lender on record under `assign_receivable` (#432).
    Lender,
}

/// A payout the escrow owes but could not make because the lending pool
/// could not return the funds in time (#431). Recorded instead of failing the
/// transaction; paid, oldest first, by the next call that moves money or by
/// the permissionless `retry_withdrawal`.
#[contracttype]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingWithdrawal {
    /// Which side of the deal is owed.
    pub party: PayoutParty,
    /// The address the payout goes to.
    pub to: Address,
    /// Amount still owed, in the settlement token's smallest unit.
    pub amount: i128,
    /// The `Payout` reason of the call that recorded it (e.g. `coop_pay`).
    pub reason: Symbol,
}

/// Yield accounting, kept strictly apart from principal (#429).
#[contracttype]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct YieldState {
    /// Principal currently supplied to the pool (cost basis, not market
    /// value). Reduced as withdrawals return principal, and written down if
    /// the pool turns out to be insolvent.
    pub principal_supplied: i128,
    /// Yield withdrawn into the escrow but not yet distributed. Only ever
    /// non-zero once every supplied unit of principal has come back.
    pub yield_held: i128,
    /// Payouts owed but not yet made, oldest first (#431).
    pub pending: Vec<PendingWithdrawal>,
    /// Running total of yield distributed (`YieldDistributed` events).
    pub yield_distributed: i128,
    /// Running total of principal written off to pool insolvency.
    pub loss_realized: i128,
}

impl YieldState {
    fn empty(env: &Env) -> Self {
        Self {
            principal_supplied: 0,
            yield_held: 0,
            pending: Vec::new(env),
            yield_distributed: 0,
            loss_realized: 0,
        }
    }

    fn pending_total(&self) -> i128 {
        let mut total = 0i128;
        for p in self.pending.iter() {
            total += p.amount;
        }
        total
    }
}

/// The cooperative's settlement payout, assigned to a lender (#432) —
/// receivable financing. At every terminal payout to the cooperative the
/// lender is paid first, up to `amount_cap` in total; the rest goes to the
/// cooperative.
#[contracttype]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReceivableAssignment {
    /// The lender the cooperative's payout is assigned to.
    pub lender: Address,
    /// The most the lender can receive, in total, in the settlement token's
    /// smallest unit (`1..=MAX_TOTAL_AMOUNT`).
    pub amount_cap: i128,
    /// How much of `amount_cap` has been allocated to the lender so far
    /// (paid, or queued as a pending withdrawal).
    pub paid: i128,
}

/// Which Reflector oracle instance and asset `oracle_rate` and
/// `resolve_fx_shortfall` read from, how old a quote they'll accept, and
/// what the deal is actually worth in that currency. Exactly one asset
/// field selects the feed. A legacy map with only `price_asset` still
/// decodes as a symbol quote on Protocol 30.
#[contracttype]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OracleConfig {
    /// The Reflector oracle contract to call — e.g. the testnet
    /// "Fiat exchange rates" instance, `CCSSOHTBL3LEWUCBBEB5NJFC2OKFRC74OWEIJIZLRJBGAAU4VMU5NV4W`
    /// (see `reflector.rs`).
    pub oracle_contract: Address,
    /// Fiat/CEX feed, e.g. `Other(EUR)`. Leave unset for a DEX quote.
    pub price_asset: Option<Symbol>,
    /// DEX feed, quoted as `Stellar(token_contract)`.
    pub stellar_asset: Option<Address>,
    /// Maximum age, in seconds, a quote may have and still be accepted —
    /// PRD §16.3's oracle staleness bound.
    // Must be > 0.
    pub max_age_secs: u64,
    /// The deal's true value in the selected asset, in the same "smallest
    /// unit, 7 decimal places" convention `total_amount` already uses
    /// for the settlement token (so e.g. 1 NGN == 10_000_000 units here,
    /// matching how 1 XLM == 10_000_000 stroops) — **not** the same
    /// number as `total_amount`, which is `denominated_amount`'s value
    /// *at whatever rate happened to hold when the deal was funded*.
    /// `resolve_fx_shortfall` reprices this at a fresh rate; the gap
    /// between that and what's actually escrowed is PRD §4.2's FX risk,
    /// make concrete. This field always uses the 7-decimal convention;
    /// `resolve_fx_shortfall` converts the result to the settlement token's
    /// own `decimals()` (which is not necessarily 7 — see #258) before
    /// comparing it with the escrowed balance. See that function's doc
    /// comment for the worked example.
    ///
    /// **Not** the oracle's `decimals()` — that is a property of the
    /// oracle, read live at settlement and assumed immutable (see
    /// `docs/reflector-decimals-assumption.md`, issue #63); this field is
    /// the deal's value in the same 7-decimal units as `total_amount`.
    ///
    /// **Must be in `1..=MAX_DENOMINATED_AMOUNT`** (#247), or `initialize`
    /// refuses with `InvalidOracleConfig`. Zero or negative would make
    /// `resolve_fx_shortfall`'s `fx_adjusted_total <= 0`, so `settle` would
    /// pay the cooperative nothing and refund everything to the buyer after
    /// a full delivery. Above `MAX_DENOMINATED_AMOUNT` (`i128::MAX / 10_000`),
    /// `bps_amount(denominated_amount, settlement_bps)` would overflow and
    /// trap at settlement. Both mistakes are caught at deploy time instead
    /// of only showing up when the deal settles.
    pub denominated_amount: i128,
    /// Optional second SEP-40 source for the same pair (#419).
    // Must differ from `oracle_contract`. `max_age_secs` applies to it too.
    //
    // When both sources are usable the rate is their median (for two values,
    // the midpoint), or `OraclePricesDiverged` beyond the bound. When only one
    // is usable it answers alone: the point of a second source is that one
    // outage must not block settlement.
    //
    // These are flat `Option`s rather than one `Option<struct>` because the
    // SDK cannot derive a field of that type. Absent keys decode as `None`, so
    // configs encoded before #419/#420 stay valid.
    pub secondary_oracle: Option<Address>,
    /// Symbol at the second source, if not the primary's asset.
    // Leaving both `secondary_*_asset` unset reuses the primary's.
    pub secondary_price_asset: Option<Symbol>,
    /// Likewise, as a token contract address.
    pub secondary_stellar_asset: Option<Address>,
    /// Largest accepted gap, in bps of the lower price (`1..=10_000`).
    // Required with `secondary_oracle`, refused without it.
    pub max_divergence_bps: Option<u32>,
    /// Average this many recent records (`2..=12`) by time (#420).
    // Applies to every source. Set together with `twap_window_secs`; with both
    // unset the last price is used.
    pub twap_records: Option<u32>,
    /// How far back the average reaches.
    // Must be > 0, and reachable: no record counts for longer than
    // `max_age_secs`, so `twap_records * max_age_secs` has to cover at least
    // the half window `OracleHistoryTooThin` demands.
    pub twap_window_secs: Option<u64>,
    /// Lowest rate `resolve_fx_shortfall` will convert at — the FX collar's
    /// floor (#421, PRD §4.2). Same units as `OracleRate::price` (the
    /// oracle's raw price, scaled by the oracle's own `decimals()`, or
    /// 14 decimals with a `secondary_oracle`). A
    /// quote below the floor is clamped up to it, which caps the
    /// cooperative's downside. `None` leaves the rate unbounded below.
    /// Must be > 0 when set, and no greater than `fx_cap`.
    // With a `secondary_oracle` every rate is rescaled to 14 decimals (#419),
    // so both bounds are at 14 decimals too, whatever either source uses.
    pub fx_floor: Option<i128>,
    /// Highest rate `resolve_fx_shortfall` will convert at — the FX
    /// collar's cap (#421). Same units as `fx_floor`. A quote above the cap
    /// is clamped down to it, which caps the buyer's top-up. `None` leaves
    /// the rate unbounded above. Must be > 0 when set.
    pub fx_cap: Option<i128>,
}

/// `OracleConfig`'s second source, with its fields known to be consistent.
struct SecondSource {
    oracle_contract: Address,
    asset: ReflectorAsset,
    max_divergence_bps: u32,
}

/// `OracleConfig`'s TWAP terms, with both known to be set.
struct Twap {
    records: u32,
    window_secs: u64,
}

fn reflector_asset(
    symbol: &Option<Symbol>,
    address: &Option<Address>,
) -> Result<ReflectorAsset, Error> {
    match (symbol, address) {
        (Some(symbol), None) => Ok(ReflectorAsset::Other(symbol.clone())),
        (None, Some(address)) => Ok(ReflectorAsset::Stellar(address.clone())),
        _ => Err(Error::InvalidOracleConfig),
    }
}

impl OracleConfig {
    fn asset(&self) -> Result<ReflectorAsset, Error> {
        reflector_asset(&self.price_asset, &self.stellar_asset)
    }

    fn second_source(&self) -> Result<Option<SecondSource>, Error> {
        let asset_overridden =
            self.secondary_price_asset.is_some() || self.secondary_stellar_asset.is_some();
        match (&self.secondary_oracle, self.max_divergence_bps) {
            (Some(oracle_contract), Some(max_divergence_bps)) => Ok(Some(SecondSource {
                oracle_contract: oracle_contract.clone(),
                asset: if asset_overridden {
                    reflector_asset(&self.secondary_price_asset, &self.secondary_stellar_asset)?
                } else {
                    self.asset()?
                },
                max_divergence_bps,
            })),
            (None, None) if !asset_overridden => Ok(None),
            _ => Err(Error::InvalidOracleConfig),
        }
    }

    fn twap(&self) -> Result<Option<Twap>, Error> {
        match (self.twap_records, self.twap_window_secs) {
            (Some(records), Some(window_secs)) => Ok(Some(Twap {
                records,
                window_secs,
            })),
            (None, None) => Ok(None),
            _ => Err(Error::InvalidOracleConfig),
        }
    }

    /// Whether a rate read under `self` means the same under `other`: same
    /// sources, assets and averaging.
    fn same_rate_terms(&self, other: &Self) -> bool {
        // Everything but the age bound, the denomination and the collar, none
        // of which is part of the rate: the recorded price is the raw one, and
        // `resolve_fx_shortfall` collars it.
        let mut other = other.clone();
        other.max_age_secs = self.max_age_secs;
        other.denominated_amount = self.denominated_amount;
        other.fx_floor = self.fx_floor;
        other.fx_cap = self.fx_cap;
        *self == other
    }

    fn validate(&self) -> Result<(), Error> {
        if self.max_age_secs == 0
            || !(1..=MAX_DENOMINATED_AMOUNT).contains(&self.denominated_amount)
        {
            return Err(Error::InvalidOracleConfig);
        }
        // #421: a collar bound must be a usable rate, and the band must not
        // be inverted (floor == cap is allowed: a fixed agreed rate).
        if self.fx_floor.is_some_and(|f| f <= 0) || self.fx_cap.is_some_and(|c| c <= 0) {
            return Err(Error::InvalidOracleConfig);
        }
        if let (Some(floor), Some(cap)) = (self.fx_floor, self.fx_cap) {
            if floor > cap {
                return Err(Error::InvalidOracleConfig);
            }
        }
        self.asset()?;
        if let Some(second) = self.second_source()? {
            if second.oracle_contract == self.oracle_contract
                || !(1..=10_000).contains(&second.max_divergence_bps)
            {
                return Err(Error::InvalidOracleConfig);
            }
        }
        if let Some(twap) = self.twap()? {
            let reach = self.max_age_secs.saturating_mul(u64::from(twap.records));
            if !(2..=MAX_TWAP_RECORDS).contains(&twap.records)
                || twap.window_secs == 0
                || reach < twap.window_secs.div_ceil(2)
            {
                return Err(Error::InvalidOracleConfig);
            }
        }
        Ok(())
    }

    /// Clamps `raw` into the agreed FX collar (#421). Without a collar the
    /// raw rate passes through unchanged.
    fn clamp_rate(&self, raw: i128) -> i128 {
        let mut rate = raw;
        if let Some(floor) = self.fx_floor {
            rate = rate.max(floor);
        }
        if let Some(cap) = self.fx_cap {
            rate = rate.min(cap);
        }
        rate
    }
}

/// Largest `DepegConfig::max_hold_secs` `configure_depeg_breaker` accepts
/// (#417): 30 days. The hold exists to ride out a short depeg, not to park
/// a delivered deal's money indefinitely.
pub const MAX_PEG_HOLD_SECS: u64 = 30 * 24 * 60 * 60;

/// The optional depeg circuit breaker (#417, PRD §16.3 "Stablecoin depeg or
/// issuer failure"). Agreed once, in `Draft`, by `configure_depeg_breaker`
/// with buyer + cooperative consent, so both sides know the threshold, the
/// hold and the loss-allocation rule before any money is escrowed.
///
/// `settle` compares the settlement token's oracle price with `peg_price`.
/// Outside `depeg_threshold_bps` of it, settlement waits in a peg hold of at
/// most `max_hold_secs`; see `check_peg` for how a hold opens and closes.
/// No admin key exists: every exit is a fresh in-band quote (oracle-driven)
/// or the hold running out (time-driven).
#[contracttype]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DepegConfig {
    /// The SEP-40 oracle quoting the settlement token.
    pub oracle_contract: Address,
    /// Fiat/CEX feed for the settlement token, e.g. `Other(USDC)`. Leave
    /// unset for a DEX quote.
    pub price_asset: Option<Symbol>,
    /// DEX feed, quoted as `Stellar(token_contract)`.
    pub stellar_asset: Option<Address>,
    /// Maximum age, in seconds, a quote may have and still be used. Must be
    /// > 0.
    pub max_age_secs: u64,
    /// The price the token is meant to hold, in the oracle's raw units —
    /// e.g. `10^14` for $1.00 on a 14-decimal oracle. Must be > 0.
    pub peg_price: i128,
    /// Largest deviation from `peg_price`, in basis points of it, that still
    /// counts as on-peg (`1..=10_000`).
    pub depeg_threshold_bps: u32,
    /// How long, in seconds, a peg hold may last before settlement goes
    /// ahead under the loss-allocation rule (`1..=MAX_PEG_HOLD_SECS`).
    pub max_hold_secs: u64,
    /// The loss-allocation rule, applied only when a hold expires with the
    /// token still off its peg: the share of the depeg, in basis points,
    /// the buyer bears (`0..=10_000`). `0` leaves the cooperative's token
    /// payment unchanged (it bears the depeg); `10_000` grosses the payment
    /// up to its on-peg value, out of the buyer's refund. Symmetric: a token
    /// trading above its peg scales the payment down by the same rule.
    pub buyer_loss_share_bps: u32,
}

impl DepegConfig {
    fn asset(&self) -> Result<ReflectorAsset, Error> {
        match (&self.price_asset, &self.stellar_asset) {
            (Some(symbol), None) => Ok(ReflectorAsset::Other(symbol.clone())),
            (None, Some(address)) => Ok(ReflectorAsset::Stellar(address.clone())),
            _ => Err(Error::InvalidDepegConfig),
        }
    }

    /// Whether `price` lies inside the agreed band around `peg_price`.
    fn on_peg(&self, price: i128) -> bool {
        let deviation = price.abs_diff(self.peg_price);
        // `peg_price > 0` and `depeg_threshold_bps <= 10_000` are checked at
        // configuration, so the band is at most `peg_price` wide.
        let band =
            (self.peg_price as u128).saturating_mul(u128::from(self.depeg_threshold_bps)) / 10_000;
        deviation <= band
    }
}

/// The commitment's peg hold (#417). At most one is ever opened, so the
/// whole delay a depeg can add to settlement is bounded by `max_hold_secs`.
#[contracttype]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PegHold {
    /// When `check_peg` opened the hold.
    pub started_at: u64,
    /// The last second of the hold: `settle` refuses while
    /// `now <= expires_at` and the hold is still `active`.
    pub expires_at: u64,
    /// The last fresh off-peg price `check_peg` read, used by the
    /// loss-allocation rule if the hold expires. `0` when the hold opened on
    /// an unreadable oracle, or once the peg recovered.
    pub observed_price: i128,
    /// `false` once a fresh in-band quote has closed the hold.
    pub active: bool,
}

/// The one-time manual fallback FX rate agreed by buyer, cooperative, and
/// warehouse operator when every oracle is unavailable (#422). Recorded once
/// by `agree_fallback_rate` and consumed (read-once) by `settle`; it can never
/// replace a fresh live quote.
#[contracttype]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FallbackRate {
    /// The agreed rate, in the oracle's raw `price` units (same convention as
    /// `OracleRate.price`).
    pub rate: i128,
    /// Off-chain reference hash for the agreed rate (e.g. CBN published rate
    /// hash, SHA-256 of an off-chain rate sheet).
    pub source_ref_hash: BytesN<32>,
    /// Ledger timestamp when the three parties agreed the rate.
    pub agreed_at: u64,
    /// `true` once `settle` has consumed the fallback rate; after this the
    /// rate can no longer be used again (#422 one-time consumption).
    pub used: bool,
}

/// Optional router configuration for `settle` multi-asset payouts (#423).
/// When present, `settle` may route the cooperative's share through the
/// configured router into `payout_asset`, subject to `max_slippage_bps`.
#[contracttype]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RouterConfig {
    /// The swap/router contract address to invoke.
    pub router: Address,
    /// The asset the cooperative's share should be paid out in.
    pub payout_asset: Address,
    /// Maximum acceptable slippage in basis points (0 = exact match required,
    /// 10_000 = no effective bound). Must be `<= 10_000`.
    pub max_slippage_bps: u32,
}

/// Commitment metadata set once at `initialize` and never changed:
/// what the deal is about (crop, region, season) and the hash of the
/// signed off-chain agreement the on-chain terms must match (#456).
#[contracttype]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommitmentMeta {
    pub crop: Symbol,
    pub region: Symbol,
    pub season: u32,
    /// SHA-256 of the signed legal agreement, so either party can prove the
    /// paper document matches the on-chain terms.
    pub agreement_hash: BytesN<32>,
}

/// Optional index-linked price adjustment (#455, PRD §4.4). When set,
/// `lock` snapshots the current index value as the base, and `settle`
/// adjusts the contract total by the index's move since then — limited
/// to `participation_bps` of the move and clamped to ±`band_bps`. A stale
/// or missing quote at either point falls back to the fixed price.
#[contracttype]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PriceIndexConfig {
    /// SEP-40 oracle contract to read the index from.
    pub oracle_contract: Address,
    /// Index symbol to quote via `ReflectorAsset::Other`.
    pub price_asset: Symbol,
    /// Maximum age, in seconds, a quote may have and still be used. Must
    /// be > 0.
    pub max_age_secs: u64,
    /// Share of the index move passed through to the contract total, in
    /// basis points (10_000 = full pass-through, 0 = no adjustment).
    pub participation_bps: u32,
    /// Maximum absolute adjustment, in bps of the contract total. Must be
    /// <= 10_000.
    pub band_bps: u32,
}

/// A live rate read from the configured Reflector oracle, returned by
/// `oracle_rate`. Mirrors Reflector's own `PriceData` shape (see
/// `reflector.rs`) rather than reusing that type directly, since this is
/// this contract's own public interface, not a re-export of Reflector's.
#[contracttype]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OracleRate {
    /// `price / 10^decimals` is the actual rate, where `decimals` comes
    /// from the oracle contract's own `decimals()` (14, for Reflector's
    /// fiat exchange rate oracle as of this writing) — not duplicated
    /// into `OracleConfig`, since it's a property of the oracle, not of
    /// this commitment, and callers can read it directly off the oracle
    /// contract if they need it. Always 14 with a `secondary_oracle`.
    pub price: i128,
    /// The ledger timestamp the oracle recorded this quote at — already
    /// checked against `max_age_secs` by the time this is returned, but
    /// surfaced anyway so a caller can display "as of" freshness.
    pub timestamp: u64,
}

/// Read-only FX health view (#424). Reports the live oracle rate's freshness,
/// divergence from the delivery-attested peg, and whether the rate sits inside
/// an acceptable collar. Zero side effects: no storage writes, no events.
#[contracttype]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FxHealth {
    /// The last live oracle price, in the oracle's raw `price` units. `0`
    /// when no rate could be read (oracle not configured, unavailable, or
    /// erroring).
    pub last_rate: i128,
    /// The ledger timestamp of the last quote, or `0` when no quote was read.
    pub last_timestamp: u64,
    /// `true` when the most recent quote is older than
    /// `oracle_config.max_age_secs`, or when no quote could be read at all.
    /// Same staleness bound as `refresh_fx_quote_status` (#424).
    pub stale: bool,
    /// Divergence of `last_rate` from the delivery-attested peg
    /// (`fx_recorded_price`), in basis points. `0` when no peg is recorded
    /// or no rate could be read. Positive means the current rate is above the
    /// peg; negative means below.
    pub divergence_bps: i128,
    /// `true` when `|divergence_bps|` is within the collar bound
    /// (`FX_COLLAR_BPS`), or when there is no peg to collared against.
    /// `false` when the rate has drifted outside the collar (#424).
    pub in_collar: bool,
    /// `true` when a fresh, non-stale rate is available and inside the collar
    /// (`!stale && in_collar && last_rate > 0`). `false` means settlement
    /// cannot rely on a live oracle quote and may need the fallback path
    /// (#422 / #424).
    pub peg_ok: bool,
}

/// Collar bound in basis points for `get_fx_health` (#424). A rate is
/// considered "in collar" when its divergence from the delivery-attested peg
/// is within ±100 bps (±1.00%).
pub const FX_COLLAR_BPS: i128 = 100;

/// Fallback grace period in seconds (#422). `agree_fallback_rate` may only be
/// called after this many seconds have elapsed since `fx_quote_stale` was last
/// flipped to `true`, ensuring the parties first attempt to obtain a fresh
/// quote before resorting to a manual fallback.
pub const FX_FALLBACK_GRACE_SECS: u64 = 3_600;

/// One farmer member's recorded share of a commitment, captured by
/// `set_allocation`. `member_hash` is a per-member salted hash — never a
/// bare phone number or other PII — computed off-chain (API) as
/// `HMAC-SHA256(salt, phone_number)` with a fresh random salt per
/// member. The salt and the phone-number mapping live only in the API's
/// Postgres, which is what makes this genuinely erasable per NDPA s.34:
/// delete the off-chain row and this hash becomes permanently
/// unlinkable to a real person, since the salt is gone and brute-
/// forcing a random salt is infeasible regardless of how small the
/// phone-number keyspace is.
#[contracttype]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AllocationMember {
    /// Off-chain farmer identity, stored as `HMAC-SHA256(salt,
    /// phone_number)` — never bare PII. The random salt and plaintext map
    /// live only in the API's Postgres; deleting that row makes this hash
    /// permanently unlinkable to a real person (NDPA s.34 erasability).
    pub member_hash: BytesN<32>,
    /// Basis points of the commitment's total payout this member is
    /// entitled to, off-chain. Record-only in v1 — see `set_allocation`'s
    /// doc comment for why `settle` doesn't pro-rate against this.
    pub share_bps: u32,
}

/// Which advance tranche an operation applies to. Not part of the public
/// contract interface — `claim_advance_1`/`claim_advance_2` etc. are
/// separate exported functions that both call into the same internal
/// logic parameterized by this, so the claim/reclaim rules can't drift
/// between the two tranches.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Tranche {
    One,
    Two,
}

struct TrancheRef<'a> {
    deadline: &'a mut u64,
    claimed: &'a mut bool,
    expired: &'a mut bool,
}

/// The member-uniqueness registry's entry points this contract calls (#391).
///
/// Declared as a client rather than a dependency for the reason the factory
/// restates its types: linking the registry crate in would export its entry
/// points from this contract's WASM as well.
#[allow(dead_code)]
#[soroban_sdk::contractclient(name = "MemberRegistryClient")]
trait MemberRegistry {
    fn register_many(env: Env, commitment: Address, member_hashes: Vec<BytesN<32>>);
    fn release_many(env: Env, commitment: Address, member_hashes: Vec<BytesN<32>>) -> u32;
    fn grant_override(env: Env, commitment: Address, member_hash: BytesN<32>, other: Address);
}

/// Largest number of members this contract pushes to the registry in one
/// cross-contract call (#391). Matches the registry's own cap; an allocation
/// larger than this is registered in several calls within the same
/// invocation.
pub const MEMBERS_PER_REGISTRY_CALL: u32 = 100;

/// The cooperative's commitment to its member wallet list (Rung 2, #388 §5).
///
/// Set once in `Draft` and immutable after: a root the buyer did not agree to
/// is a root the cooperative could repoint to its own wallets.
#[contracttype]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AllocationCommitment {
    /// Merkle root over the sorted member leaves.
    pub root: BytesN<32>,
    /// How many leaves the tree has. Recorded so an auditor can tell a
    /// complete list from a truncated one.
    pub member_count: u32,
    /// Sum of the allocation's `share_bps`, copied from the recorded
    /// allocation so `settle` need not re-read the member list.
    pub total_share_bps: u32,
}

/// The part of a settlement the members may claim (Rung 2, #388 §4).
#[contracttype]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MemberPool {
    /// What is left to claim, in settlement-token units.
    pub remaining: i128,
    /// Ledger timestamp after which unclaimed shares may be swept to the
    /// cooperative. `settle` sets it to `now + claim_window_secs`.
    pub claim_deadline: u64,
    /// How many members have claimed so far, for the sweep event's count.
    pub claimed_count: u32,
}

/// Emitted when the cooperative commits to its member wallet list (#388).
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AllocationRootSet {
    pub root: BytesN<32>,
    pub member_count: u32,
    pub total_share_bps: u32,
}

/// Emitted by `settle` when a Rung 2 commitment holds back a member pool.
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MemberPoolFundedEvent {
    pub amount: i128,
    pub total_share_bps: u32,
    pub claim_deadline: u64,
}

/// Emitted when a member pulls their share (#388).
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ShareClaimed {
    #[topic]
    pub member_hash: BytesN<32>,
    #[topic]
    pub wallet: Address,
    pub amount: i128,
    pub pool_remaining: i128,
}

/// Emitted when unclaimed shares go to the cooperative after the window
/// closes (#388).
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MemberPoolSwept {
    pub amount: i128,
    pub unclaimed_members: u32,
}

/// Emitted when an advance tranche is claimed on a commitment with an
/// allocation root (#384): the members' part of the tranche stays in the
/// contract for them to claim, and the cooperative receives the rest.
///
/// Emitted just before the tranche's `TrancheClaimed`, whose `amount` is still
/// the whole tranche. The cooperative received `TrancheClaimed.amount -
/// amount`. An API issuing vouchers on observed claims sizes the
/// cooperative's vouchers from that difference, not from the whole tranche.
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MemberAdvanceFunded {
    /// The tranche's 1-based index, as in `TrancheClaimed`.
    #[topic]
    pub tranche: u32,
    /// What this tranche added to the member pool.
    pub amount: i128,
    /// Everything paid into the pool so far, advances and settlement.
    pub pool_funded: i128,
}

/// One member's entitlement, computed live from the commitment's state by
/// `get_member_entitlement` (#385).
///
/// Every figure is this member's share of what the cooperative's side is
/// paid, by the same arithmetic the contract pays members with
/// (`docs/transparency-ladder.md` §7): `member_share` of the members' part
/// of each payment. At Rung 1 nothing is paid on chain, so the figures are
/// what the cooperative owes the member off chain and `claimed` stays 0.
#[contracttype]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MemberEntitlement {
    /// The member's share, as recorded by `set_allocation`.
    pub share_bps: u32,
    /// How the commitment pays members (#378).
    pub payout_rung: PayoutRung,
    /// The member's share of the advance tranches the cooperative has
    /// claimed so far.
    pub advance_received: i128,
    /// The least the member is still projected to be owed on top of
    /// `advance_received`: their share of the settlement, plus any advance
    /// not yet claimed. Exact once delivery is attested and every tranche is
    /// resolved, and after the commitment ends.
    pub projected_settlement_min: i128,
    /// The most, or `None` while an unresolved FX rate decides it (the
    /// same cases where `get_receivable_view` has no `max`).
    pub projected_settlement_max: Option<i128>,
    /// What the contract has already paid this member: their claims and
    /// pushes (Rungs 2 and 3). Always 0 at Rung 1.
    pub claimed: i128,
}

/// PRD §4.9's transparency ladder (#378, `docs/transparency-ladder.md` §1):
/// how `settle` pays the members' part. Fixed at `initialize`, so a buyer
/// funds a deal knowing how its settlement will be distributed.
#[contracttype]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PayoutRung {
    /// Rung 1, the default: `settle` pays the cooperative one lump sum and
    /// the cooperative distributes off chain. No allocation root.
    Transparent,
    /// Rung 2: `settle` holds back the allocated share of the payment and
    /// each member pulls theirs with `claim_share`.
    MemberClaims,
    /// Rung 3: as Rung 2, except the cooperative keeps only its agreed
    /// `coop_margin_bps`, the rest is held for the members by share, and
    /// anyone may push members' shares to their wallets with `push_shares`.
    /// Pull stays available underneath.
    DirectByDefault,
}

/// The payout terms agreed at `initialize` (#378, #379), stored apart from
/// `Commitment` so the stored record keeps its shape.
#[contracttype]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PayoutTerms {
    /// See [`CommitmentTerms::payout_rung`].
    pub payout_rung: PayoutRung,
    /// See [`CommitmentTerms::coop_margin_bps`].
    pub coop_margin_bps: u32,
    /// See [`CommitmentTerms::wallet_rebind_cooldown_secs`].
    pub wallet_rebind_cooldown_secs: u64,
}

/// A member's Rung 3 push opt-in (#379): the wallet that proved it is live
/// and agreed to receive pushes, countersigned by the cooperative.
///
/// It never routes money. Where a share goes is fixed by the leaf in the
/// allocation root (`docs/transparency-ladder.md` §6); `push_shares` only
/// pushes to a leaf whose wallet is the bound one.
#[contracttype]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MemberWallet {
    /// The bound wallet: an account (`G...`) or a contract wallet (`C...`).
    pub wallet: Address,
    /// Ledger timestamp of the binding, which starts the re-binding cooldown.
    pub bound_at: u64,
}

/// One leaf of the allocation root, with its proof, as `push_shares` takes it
/// (#378). The same four values `claim_share` takes as arguments.
#[contracttype]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MemberShare {
    /// The member's salted hash.
    pub member_hash: BytesN<32>,
    /// The member's share, as committed in the leaf.
    pub share_bps: u32,
    /// The wallet committed in the leaf.
    pub wallet: Address,
    /// The leaf's bottom-up sibling path.
    pub proof: Vec<BytesN<32>>,
}

/// Emitted when `push_shares` pays a member's share to their wallet (#378,
/// `docs/transparency-ladder.md` §9).
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SharePushed {
    /// The member's salted hash.
    #[topic]
    pub member_hash: BytesN<32>,
    /// The member's wallet, from the leaf.
    #[topic]
    pub wallet: Address,
    /// Amount transferred.
    pub amount: i128,
}

/// Emitted when `push_shares` pays a member who has no wallet of their own
/// to the cooperative (#378): the cooperative committed its own address as
/// that member's wallet, and now owes them off chain.
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ShareToCooperative {
    /// The member's salted hash.
    #[topic]
    pub member_hash: BytesN<32>,
    /// Amount transferred to the cooperative.
    pub amount: i128,
}

/// Emitted when a member's wallet is bound or re-bound for Rung 3 pushes
/// (#379). Only the salted hash and the address: never PII.
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MemberWalletBound {
    /// The member's salted hash.
    #[topic]
    pub member_hash: BytesN<32>,
    /// The bound wallet.
    pub wallet: Address,
}

/// Emitted by `sweep_member_pool` (#377): the rounding remainder of the
/// member pool — what flooring every member's share left over — and who
/// received it. Part of the sweep's amount, disclosed on its own so an
/// auditor can tell dust from unclaimed shares.
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AllocationRemainder {
    /// The remainder, in the settlement token's smallest unit.
    pub amount: i128,
    /// Who received it: the cooperative.
    pub recipient: Address,
}

/// On-chain state for a single escrow commitment instance.
///
/// **Footprint Audit & Storage Necessity Finding**:
/// A comprehensive review of every field in this struct confirmed that all 33
/// fields are genuinely necessary in on-chain instance storage and cannot be
/// moved off-chain or derived from events:
/// 1. **Auth & Token Routing** (`buyer`, `cooperative`, `warehouse_operator`, `token`):
///    Enforces `require_auth()` and routes token transfers across every lifecycle call.
/// 2. **Financial Terms & Schedules** (`total_amount`, `advance1_bps`, `advance2_bps`,
///    `claim_window_secs`, `remainder_window_secs`, `delivery_deadline`, `contracted_quantity`,
///    `grade_price_bps`):
///    Smart contracts cannot query historical event logs; every guard, deadline check,
///    and settlement payout equation requires these baseline terms on-chain.
/// 3. **State & Lifecycle Flags** (`status`, `created_at`, `advance1_deadline`,
///    `advance1_claimed`, `advance1_expired`, `advance2_deadline`, `advance2_claimed`,
///    `advance2_expired`, `remainder_deadline`, `remainder_funded`):
///    Enforces single-claim/reclaim semantics, prevents double withdrawals, and gates
///    subsequent state transitions without trusting off-chain assertions.
/// 4. **Attestation & Settlement** (`delivered_quantity`, `grade_index`, `settlement_bps`):
///    Warehouse delivery attestation data consumed by `settle` to calculate proportional payout.
/// 5. **Oracle/FX & Dispute State** (`fx_resolved`, `fx_adjusted_total`, `fx_shortfall_amount`,
///    `fx_shortfall_funded`, `fx_shortfall_deadline`, `fx_quote_stale`, `dispute_pre_status`,
///    `dispute_deadline`): Enforces dispute freeze/recovery and bounds oracle currency
///    adjustments. `fx_quote_stale` (#1) is the one *informational* field — nothing gates
///    on it — but it still belongs on chain: it records the outcome of a cross-contract
///    oracle probe that only a write path can perform (a view getter that called the oracle
///    would make every `get_commitment` poll depend on an external contract's liveness and
///    cost), and it must persist so `get_commitment` can answer "waiting on a fresh quote"
///    without anyone re-running the read.
///
/// Furthermore, `get_commitment` returns this entire struct to off-chain indexers and `api/`.
/// Bitfield compression was evaluated and rejected: packing booleans would break canonical
/// Soroban ScVal ABI compatibility and increase CPU instruction costs for negligible storage gains.
/// Finding: retain struct fields as-is.
#[contracttype]
#[derive(Clone)]
// `PartialEq`/`Eq`/`Debug` are test-only (#267): the dispute round-trip
// property test compares `Commitment` byte-for-byte before `flag_dispute`
// and after `resolve_dispute`/`expire_dispute_window`, which is why the
// derive exists at all. Keeping it behind `cfg(test)` means the deployed
// WASM pays nothing for it — a matching-logic trait that will never be
// invoked at runtime shouldn't widen the on-chain binary (docs/gas-costs.md
// treats every reserved byte as a product cost).
#[cfg_attr(test, derive(PartialEq, Eq, Debug))]
pub struct Commitment {
    /// Account that funded the deposit and receives settlement shortfall
    /// refunds.
    // Set at `initialize`, rewritten only by `reassign_buyer` and
    // `transfer_buyer`.
    pub buyer: Address,
    /// Agricultural cooperative — receives advance payouts and the final
    /// settlement amount at `settle`.
    // Set at `initialize`.
    pub cooperative: Address,
    /// Attests crop progress via `mark_checkpoint` and `confirm_delivery`.
    // Set at `initialize`.
    pub warehouse_operator: Address,
    /// SAC or native-XLM token contract used for all in-escrow transfers.
    // Set at `initialize`.
    pub token: Address,
    /// Full face value of the deal in the settlement token's smallest unit
    /// (e.g. stroops for XLM).
    // The deposit `lock` escrows is `(advance1_bps + advance2_bps) *
    // total_amount / 10_000`; the remainder is funded later via
    // `fund_remainder`. Set at `initialize`.
    pub total_amount: i128,
    /// Basis points (of `total_amount`) released at lock-in.
    // 0-10_000.
    pub advance1_bps: u32,
    /// Basis points released at the mid-season checkpoint.
    // 0-10_000. `advance1_bps + advance2_bps` must not exceed 10_000 —
    // enforced at `initialize`. Together these two define the *deposit* —
    // the portion `lock` actually escrows; see module docs.
    pub advance2_bps: u32,
    /// How long the cooperative has to claim an advance once it opens, in
    /// seconds.
    // Same window for both tranches — PRD doesn't call for different
    // windows per tranche, so one shared value is the simpler choice until
    // a reason to split them shows up.
    //
    // Boundary convention (#111, pinned by `tests/deadline_boundary.rs`):
    // the deadline is `release time + claim_window_secs`, and *claiming* is
    // allowed up to **and including** that instant (`timestamp > deadline`
    // is the rejection guard) while *reclaiming* is allowed only **strictly
    // after** it (`timestamp <= deadline` is the rejection guard). The two
    // guards are exact complements, so every ledger timestamp belongs to
    // exactly one party. Consequence worth knowing: the cooperative's
    // effective window spans `claim_window_secs + 1` distinct timestamps
    // (the opening one and the deadline one), not `claim_window_secs`.
    pub claim_window_secs: u64,
    /// How long the buyer has to fund the remainder once
    /// `ready_for_delivery` opens the window.
    // Independent of `claim_window_secs` — this is a payment deadline, not
    // a claim one.
    pub remainder_window_secs: u64,
    /// Current lifecycle state. Updated exclusively through `set_status`,
    /// which also emits a `StatusChanged` event.
    pub status: Status,
    /// Ledger timestamp when `initialize` ran. Base for
    /// `delivery_deadline`.
    // 0 is never a real value — the network's ledger timestamp is always
    // positive.
    pub created_at: u64,

    /// Absolute deadline (`created_at + delivery_window_secs`), computed
    /// once at `initialize` — unlike the tranche/remainder deadlines, this
    /// one doesn't depend on some other call happening first, so there's no
    /// "0 = unset" state for it.
    // **The delivery window starts at `initialize`, not at `lock`**: it is
    // the cooperative's time to reach `Delivered`, anchored to the moment
    // the deal was created (`created_at`), and it is therefore already
    // ticking while the commitment sits in `Draft`. That is deliberate —
    // the window is the buyer's protection against a cooperative that never
    // delivers, and re-anchoring it at `lock` would let a buyer extend it
    // by simply locking late. The complementary guard is on the other side
    // of that trade-off (#277): `lock` refuses once `now >
    // delivery_deadline` with [`Error::LockAfterDeliveryDeadline`], so a
    // buyer can never lock into a window that has already closed and
    // immediately forfeit the cooperative's position via
    // `reclaim_on_nondelivery`.
    pub delivery_deadline: u64,

    /// 0 = not yet opened. Once `release_advance_1` runs, this is set to
    /// the ledger timestamp after which the cooperative can no longer
    /// claim and the buyer becomes eligible to reclaim.
    pub advance1_deadline: u64,
    /// `true` once `claim_advance_1` has transferred tranche 1 to the
    /// cooperative.
    // Prevents double-claim; contributes to `settle`'s `claimed_by_coop`
    // calculation.
    pub advance1_claimed: bool,
    /// `true` once `reclaim_advance_1` has returned tranche 1 to the buyer.
    // Prevents double-reclaim. `advance1_claimed || advance1_expired` is
    // the "resolved" predicate `settle` requires before running.
    pub advance1_expired: bool,

    /// 0 = not yet opened. Set by `release_advance_2` to
    /// `ledger.timestamp() + claim_window_secs`.
    // Same sentinel and boundary convention as `advance1_deadline`.
    pub advance2_deadline: u64,
    /// `true` once `claim_advance_2` has transferred tranche 2 to the
    /// cooperative.
    // Same semantics as `advance1_claimed`.
    pub advance2_claimed: bool,
    /// `true` once `reclaim_advance_2` has returned tranche 2 to the buyer.
    // Same semantics as `advance1_expired`.
    pub advance2_expired: bool,

    /// Set by `ready_for_delivery` when the remainder is non-zero and by
    /// `fund_remainder` once the buyer's second deposit lands.
    // **Also set by `ready_for_delivery` itself when the remainder is
    // zero** (#275): a deposit covering all of `total_amount` (advance bps
    // summing to 10 000) leaves nothing to fund, so the window opens
    // already satisfied and the buyer can't be defaulted for skipping a
    // call that moves no tokens.
    pub remainder_deadline: u64,
    /// `true` once `fund_remainder` has transferred the second-phase
    /// payment into escrow.
    // Guards `confirm_delivery` (delivery cannot be confirmed before the
    // buyer has funded) and `expire_remainder_window` (cannot default while
    // already funded).
    pub remainder_funded: bool,

    /// The quantity (caller-defined unit, e.g. kg) the buyer is contracting
    /// for.
    // Set at `initialize`, never changes. The denominator for
    // `confirm_delivery`'s proportional shortfall adjustment (PRD §7).
    pub contracted_quantity: u32,
    /// Pre-agreed grade -> price-multiplier table, in basis points of
    /// `total_amount`'s implied unit price (10_000 = full price), set at
    /// `initialize` and never changed — "pre-agreed," per the PRD, means
    /// agreed before delivery, not decided at settlement time.
    // Ordered by the caller; `confirm_delivery`'s `grade_index` selects an
    // entry. Each entry must be <= 10_000 (a grade can't be worth more than
    // the full agreed unit price) and there must be at least one entry.
    pub grade_price_bps: Vec<u32>,

    /// Set by `confirm_delivery`. 0 until then (also a legitimate real
    /// value — total crop failure — but nothing reads this field before
    /// `Status::Delivered`, so no separate sentinel is needed).
    pub delivered_quantity: u32,
    /// Set by `confirm_delivery` — which `grade_price_bps` entry the
    /// warehouse operator attested.
    pub grade_index: u32,
    /// Set by `confirm_delivery`: the combined quantity x grade multiplier,
    /// in basis points of `total_amount`, that `settle` pays out against.
    // `min(delivered_quantity, contracted_quantity) / contracted_quantity *
    // grade_price_bps[grade_index]` — capped at 10_000 by construction
    // (over-delivery isn't paid extra in v1; see `confirm_delivery`'s doc
    // comment).
    pub settlement_bps: u32,

    /// Set by `resolve_fx_shortfall`, only meaningful when `oracle_config`
    /// is `Some`.
    // `settle` uses this instead of re-deriving from `total_amount`
    // whenever an oracle is configured — see `resolve_fx_shortfall`'s doc
    // comment.
    pub fx_resolved: bool,
    /// `oracle_config.denominated_amount`, adjusted by `settlement_bps` and
    /// converted to the settlement token at the fresh rate
    /// `resolve_fx_shortfall` read.
    // 0 until resolved (also what it'd be for a total write-off, which is
    // why `fx_resolved` is the actual "has this run" signal, not this field
    // being nonzero).
    pub fx_adjusted_total: i128,
    /// The price and timestamp of the Reflector quote recorded at
    /// `confirm_delivery` — if an oracle is configured,
    /// `resolve_fx_shortfall` uses this recorded snapshot instead of
    /// reading a live quote, fixing the rate at the moment the delivery was
    /// attested (PRD §4.2 option (b) first-caller fix).
    // Set only when `confirm_delivery` runs with an oracle configured;
    // zero-valued when no oracle was in effect.
    pub fx_recorded_price: i128,
    pub fx_recorded_timestamp: u64,
    /// How much more the buyer owes beyond what's already escrowed, per
    /// `resolve_fx_shortfall`'s comparison.
    // 0 means no top-up needed — `settle` can run without waiting on
    // `fund_fx_shortfall` at all.
    pub fx_shortfall_amount: i128,
    /// `true` once `fund_fx_shortfall` has paid the computed top-up, or set
    /// immediately by `resolve_fx_shortfall` when no shortfall exists
    /// (`fx_shortfall_amount == 0`).
    // The sentinel that `settle` checks when an oracle is configured — it
    // refuses with `FxShortfallUnfunded` while this is `false` and
    // `fx_shortfall_amount > 0`.
    pub fx_shortfall_funded: bool,
    /// 0 if `fx_shortfall_amount` is 0 (no deadline needed).
    // Reuses `remainder_window_secs` as the window length rather than
    // adding yet another `initialize` parameter for a second deadline
    // serving the same "give the buyer a fair chance to act" purpose.
    pub fx_shortfall_deadline: u64,

    /// Set by `refresh_fx_quote_status` (#1): the most recent
    /// oracle-freshness probe found a quote older than
    /// `oracle_config.max_age_secs`, i.e.
    // `resolve_fx_shortfall` is currently blocked on Reflector publishing a
    // fresh one. Cleared by the next probe that finds a fresh quote (and by
    // a successful `resolve_fx_shortfall`, so it can never linger once the
    // one-time resolution has run). **Informational only** — no guard reads
    // it; see `refresh_fx_quote_status`'s doc comment for why this is a
    // flag alongside `fx_resolved` rather than a distinct `Status`.
    pub fx_quote_stale: bool,

    /// Set by `flag_dispute`, the status to restore on `resolve_dispute` or
    /// `expire_dispute_window`.
    // `Status::Draft` whenever `status` isn't `Disputed` — a safe "unset"
    // sentinel, not a real possible value, since `flag_dispute` never
    // accepts `Draft` as a status to dispute *from*. (Not `Option<Status>`:
    // the `contracttype` macro's generated `ScVal` conversion doesn't
    // satisfy the blanket `Option` impl for a unit-variant-only enum like
    // `Status`, unlike a struct such as `OracleConfig` — confirmed by
    // trying it first.)
    pub dispute_pre_status: Status,
    /// 0 whenever `status` isn't `Disputed`. Reuses `remainder_window_secs`
    /// as the window length, same reasoning as `fx_shortfall_deadline`
    /// above — see `flag_dispute`'s doc comment for why a dispute freeze
    /// needs a bound at all.
    pub dispute_deadline: u64,
    /// Number of lapsed dispute windows accumulated so far.
    // `flag_dispute` refuses once this reaches `MAX_DISPUTE_FLAGS`. Only
    // `expire_dispute_window` lapsals increment it; `resolve_dispute`
    // (unanimous consent) does not — good-faith resolution should not
    // shorten the window for future disputes.
    pub dispute_count: u32,
    /// Immutable descriptor of what the commitment is about, set at
    /// `initialize` (#456). Also returned by `get_metadata`, included in
    /// `get_commitment_view`, and published in the `CommitmentCreated`
    /// creation event.
    pub meta: CommitmentMeta,
    /// Address of the settled predecessor commitment this escrow was rolled
    /// over from (#450), or `None` for a first-season / standalone commitment.
    pub previous_escrow: Option<Address>,
    /// Minimum guaranteed payout per delivered unit in the settlement token's
    /// smallest units, regardless of attested grade (#451). `0` = disabled.
    pub floor_price_per_unit: i128,
    /// Additional buyer top-up owed at settlement because the floor-price
    /// guarantee exceeds what is currently escrowed (#451). `0` when no
    /// top-up is owed.
    pub floor_topup_amount: i128,
    /// `true` once `fund_floor_topup` has paid `floor_topup_amount`, or when
    /// no floor top-up is required (#451).
    pub floor_topup_funded: bool,
    /// Inclusive deadline (`now + remainder_window_secs`) by which the buyer
    /// must fund `floor_topup_amount` (#451). `0` when `floor_topup_amount == 0`.
    pub floor_topup_deadline: u64,
    /// Caller bounty in basis points (`0..=MAX_CALLER_BOUNTY_BPS`) paid out of
    /// swept balances on permissionless terminal expiry calls (#453).
    pub caller_bounty_bps: u32,
    /// Absolute deadline (`created_at + draft_expiry_secs`) strictly after
    /// which an unlocked `Draft` may be closed permissionlessly via
    /// `expire_draft` (#454). `0` means no draft expiry was configured.
    pub draft_deadline: u64,
}

/// The invariants the state machine is allowed to rely on (#225), every one
/// of which previously lived only in a field doc comment above.
///
/// Test-only by construction: the whole block is `cfg`'d to `test` /
/// `testutils`, and `save` calls it before every write, so the hundreds of
/// existing tests each double as an invariant test on every state write —
/// including `initialize`'s, which writes through `save` too. It is absent
/// from the release WASM (neither cfg is set there), so the deployed
/// contract pays nothing for it.
///
/// Panicking rather than returning an error is deliberate: a violation means
/// this contract wrote an impossible state, which is a bug here, not a
/// caller mistake to report to a caller. A panic makes every test that
/// reaches the bad write fail, whether or not it knows the invariant exists.
#[cfg(any(test, feature = "testutils"))]
impl Commitment {
    /// No auth required — test-build-only check of in-memory state: it calls
    /// nothing, writes nothing, and has no caller-supplied input. Panics (see
    /// this impl's doc) rather than returning an error.
    pub fn check_invariants(&self) {
        // A tranche is resolved at most once, and in one direction.
        assert!(
            !(self.advance1_claimed && self.advance1_expired),
            "invariant: advance1_claimed && advance1_expired"
        );
        assert!(
            !(self.advance2_claimed && self.advance2_expired),
            "invariant: advance2_claimed && advance2_expired"
        );
        // "0 = not yet opened": neither flag can be set before the window
        // that sets it exists.
        if self.advance1_deadline == 0 {
            assert!(
                !self.advance1_claimed && !self.advance1_expired,
                "invariant: advance1 flags set with advance1_deadline == 0"
            );
        }
        if self.advance2_deadline == 0 {
            assert!(
                !self.advance2_claimed && !self.advance2_expired,
                "invariant: advance2 flags set with advance2_deadline == 0"
            );
        }
        // The commitment is frozen iff a dispute window is open, and the
        // pre-dispute status is only a real value while it is.
        assert!(
            (self.status == Status::Disputed) == (self.dispute_deadline != 0),
            "invariant: status == Disputed iff dispute_deadline != 0"
        );
        if self.status == Status::Disputed {
            // `flag_dispute` never accepts `Draft`, so `Draft` can only be
            // the unset sentinel — never a real restore target.
            assert!(
                self.dispute_pre_status != Status::Draft,
                "invariant: dispute_pre_status == Draft while Disputed"
            );
        } else {
            assert!(
                self.dispute_pre_status == Status::Draft,
                "invariant: dispute_pre_status != Draft outside Disputed"
            );
        }
        // The remainder can only be funded inside a window that was opened.
        if self.remainder_funded {
            assert!(
                self.remainder_deadline != 0,
                "invariant: remainder_funded with remainder_deadline == 0"
            );
        }
        // #275: a deposit that already covers `total_amount` leaves nothing
        // for `fund_remainder` to escrow, so the remainder window opens
        // already satisfied — there is no state where a zero remainder is
        // unfunded and the buyer can be defaulted over it.
        if self.remainder_deadline != 0 && EscrowContract::remainder_amount(self) == 0 {
            assert!(
                self.remainder_funded,
                "invariant: zero remainder left unfunded with a window open"
            );
        }
        // A shortfall exists iff it has a deadline to cure it by.
        assert!(
            (self.fx_shortfall_amount > 0) == (self.fx_shortfall_deadline != 0),
            "invariant: fx_shortfall_amount > 0 iff fx_shortfall_deadline != 0"
        );
        // Settlement cannot owe more than the agreed full value.
        assert!(
            self.settlement_bps <= 10_000,
            "invariant: settlement_bps > 10_000"
        );
        // The delivery window is opened at creation, never before it.
        assert!(
            self.delivery_deadline >= self.created_at,
            "invariant: delivery_deadline < created_at"
        );
        // Floor price is non-negative and bounded by total_amount (#451).
        assert!(
            self.floor_price_per_unit >= 0 && self.floor_price_per_unit <= self.total_amount,
            "invariant: floor_price_per_unit out of range"
        );
        // A floor top-up exists iff it has a deadline to cure it by (#451).
        assert!(
            (self.floor_topup_amount > 0) == (self.floor_topup_deadline != 0),
            "invariant: floor_topup_amount > 0 iff floor_topup_deadline != 0"
        );
        // Caller bounty never exceeds the protocol cap (#453).
        assert!(
            self.caller_bounty_bps <= MAX_CALLER_BOUNTY_BPS,
            "invariant: caller_bounty_bps > MAX_CALLER_BOUNTY_BPS"
        );
        // If a draft expiry is configured, it is strictly after creation (#454).
        if self.draft_deadline != 0 {
            assert!(
                self.draft_deadline > self.created_at,
                "invariant: draft_deadline <= created_at"
            );
        }
    }
}

/// The version of the [`CommitmentView`] read shape.
///
/// Bumped whenever a field is added, removed, renamed, or changes meaning —
/// see `docs/versioning.md` §2. Storage-only changes to [`Commitment`] do
/// **not** bump it; that is the whole point of the view.
///
/// **Version 2 (#270)**: `terms.delivery_deadline` became
/// `terms.delivery_window_secs`, so the agreed-terms struct is literally
/// the same type `initialize` accepts (named fields in both directions)
/// instead of two look-alike shapes. A reader written against version 1
/// must recompute the absolute deadline as `created_at +
/// terms.delivery_window_secs`; that is the only field whose meaning
/// moved, and every other field kept its name and meaning.
///
/// **Version 3 (#440)**: `tranches.extra` was added to carry consented
/// mid-season tranches added by `add_tranche`. It is empty for a commitment
/// that never called `add_tranche`, so existing version-2 fields keep their
/// exact meanings.
/// **Version 3 (#451, #453, #454, #456)**: adds the top-level `meta` field
/// carrying the immutable [`CommitmentMeta`] set at `initialize`, adds
/// `floor_price_per_unit`, `caller_bounty_bps`, and `draft_expiry_secs` to
/// `CommitmentTerms` (defaulting to `0`), and adds `floor_topup_amount`,
/// `floor_topup_funded`, and `floor_topup_deadline` to `CommitmentFunding`.
/// Every existing field keeps its name and meaning.
///
/// **Version 4 (#378, #379)**: adds `payout_rung`, `coop_margin_bps` and
/// `wallet_rebind_cooldown_secs` to `CommitmentTerms`. A commitment created
/// without them reads as `Transparent`, `0`, `0` — Rung 1, exactly how a
/// version-3 commitment without an allocation root settles. Every existing
/// field keeps its name and meaning.
///
/// **Version 5 (#411)**: adds `evidence: EvidenceRecord` to
/// `CommitmentDelivery`. It is `None` until delivery is confirmed, and stays
/// `None` when the operator confirmed with plain `confirm_delivery`. Every
/// existing field keeps its name and meaning.
pub const COMMITMENT_VIEW_SCHEMA_VERSION: u32 = 5;

/// The three named parties plus the settlement token.
#[contracttype]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommitmentParties {
    pub buyer: Address,
    pub cooperative: Address,
    pub warehouse_operator: Address,
    pub token: Address,
}

/// The deal's agreed terms and windows, fixed at `initialize`.
///
/// **The one definition of "the terms" (#270).** `initialize` takes this
/// struct instead of a run of eight positional arguments, and
/// `get_commitment_view` returns the same struct as `terms` — so the
/// generated bindings, the read model, and `docs/0002-interface-spec.md`
/// all name the same fields. That is the whole point: `advance1_bps` and
/// `advance2_bps` are adjacent `u32`s, and `claim_window_secs`,
/// `remainder_window_secs` and `delivery_window_secs` are adjacent `u64`s,
/// so a positional swap type-checked and silently produced a different
/// deal. A named field cannot be swapped silently, and generated clients
/// carry the names through.
///
/// `delivery_window_secs` is the *window length*, not the absolute
/// deadline: `initialize` computes `delivery_deadline = created_at +
/// delivery_window_secs` once and stores that absolute value in
/// [`Commitment`]. The view reconstructs the window as
/// `delivery_deadline - created_at`, which is exactly the value passed
/// here, so the read shape reports the *agreed term* rather than a
/// clock-derived one. Every other field is stored verbatim.
#[contracttype]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommitmentTerms {
    pub total_amount: i128,
    /// Basis points of `total_amount` released at lock-in.
    // 0-10_000, and `advance1_bps + advance2_bps <= 10_000`.
    pub advance1_bps: u32,
    /// Basis points released at the mid-season checkpoint.
    // Together with `advance1_bps` this defines the deposit `lock` escrows.
    pub advance2_bps: u32,
    /// How long the cooperative has to claim an advance once it opens.
    pub claim_window_secs: u64,
    /// How long the buyer has to fund the remainder once
    /// `ready_for_delivery` opens the window.
    pub remainder_window_secs: u64,
    /// How long after `created_at` the cooperative has to reach
    /// `Delivered`.
    // Must be > 0.
    pub delivery_window_secs: u64,
    /// The quantity the buyer is contracting for, in caller-defined units.
    pub contracted_quantity: u32,
    /// Pre-agreed grade -> price multiplier table, in basis points (10_000
    /// = full price).
    // Non-empty, at most `MAX_GRADE_ENTRIES` entries, every entry <=
    // 10_000.
    pub grade_price_bps: Vec<u32>,
    /// Minimum guaranteed payout per delivered unit in the settlement token's
    /// smallest units, regardless of attested grade (#451). `0` disables the
    /// floor price. Must be in `0..=total_amount`.
    pub floor_price_per_unit: i128,
    /// Caller bounty in basis points paid out of swept balances on
    /// permissionless terminal expiry calls (#453). `0` disables bounties;
    /// must be `<= MAX_CALLER_BOUNTY_BPS`.
    pub caller_bounty_bps: u32,
    /// Optional lifetime (in seconds) for an unlocked `Draft` commitment
    /// (#454). `0` disables draft expiry.
    pub draft_expiry_secs: u64,
    /// Which rung of the transparency ladder settlement follows (#378,
    /// `docs/transparency-ladder.md` §1). Fixed at `initialize`.
    pub payout_rung: PayoutRung,
    /// The cooperative's agreed service margin in Rung 3, in basis points of
    /// the settlement payment (#378). `0..=10_000`; must be `0` in Rungs 1
    /// and 2, where the cooperative keeps the unallocated share instead.
    pub coop_margin_bps: u32,
    /// Minimum time between two bindings of the same member's wallet (#379).
    /// `0` allows re-binding at any time, still only with both signatures.
    pub wallet_rebind_cooldown_secs: u64,
}

/// One advance tranche's claim state. `deadline == 0` means not opened yet.
#[contracttype]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrancheView {
    pub deadline: u64,
    pub claimed: bool,
    pub expired: bool,
}

/// A consented mid-season advance tranche added by `add_tranche` (#440).
/// Its claim window opens immediately when the tranche is added and its
/// principal is transferred from the buyer into escrow in the same call.
#[contracttype]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExtraTranche {
    /// Basis points of `total_amount` this tranche pays on claim. Together
    /// with the two fixed tranches and every other extra tranche this stays
    /// at or below 10_000.
    pub bps: u32,
    /// Last ledger timestamp on which the cooperative can claim. Same
    /// inclusive-claim / strict-reclaim boundary convention as the fixed
    /// tranches.
    pub deadline: u64,
    /// `true` once the cooperative has claimed this tranche.
    pub claimed: bool,
    /// `true` once the buyer has reclaimed this lapsed tranche.
    pub expired: bool,
}

/// Read-model shape for one extra tranche: its bps plus the same claim state
/// the fixed tranches expose.
#[contracttype]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExtraTrancheView {
    pub bps: u32,
    pub deadline: u64,
    pub claimed: bool,
    pub expired: bool,
}

#[contracttype]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommitmentTranches {
    pub advance1: TrancheView,
    pub advance2: TrancheView,
    /// Additional consented tranches, in the order they were added by
    /// `add_tranche` (tranche numbers 3, 4, ...).
    pub extra: Vec<ExtraTrancheView>,
}

/// Two-phase funding state: the deposit is escrowed by `lock`, the remainder
/// by `fund_remainder` once `ready_for_delivery` opens its window, and any
/// floor-price top-up by `fund_floor_topup`.
#[contracttype]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommitmentFunding {
    pub remainder_deadline: u64,
    pub remainder_funded: bool,
    /// Additional floor-price top-up owed by the buyer (`0` when none is owed).
    pub floor_topup_amount: i128,
    /// `true` once the floor-price top-up has been funded.
    pub floor_topup_funded: bool,
    /// Inclusive deadline for funding the floor-price top-up (`0` when none).
    pub floor_topup_deadline: u64,
}

/// The warehouse operator's delivery attestation, consumed by `settle`.
#[contracttype]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommitmentDelivery {
    pub delivered_quantity: u32,
    pub grade_index: u32,
    pub settlement_bps: u32,
    /// The quality evidence committed with the attestation (#411);
    /// `NotRecorded` before delivery and after a plain `confirm_delivery`.
    pub evidence: EvidenceRecord,
}

/// Whether quality evidence was committed with the delivery attestation, as
/// the commitment view reports it (#411).
///
/// An enum rather than `Option<DeliveryEvidence>`: the SDK cannot convert an
/// `Option` of a custom type to XDR when it is a field of a
/// `#[contracttype]` struct, so the view could not be built in tests or
/// decoded by tooling that goes through `ScVal`.
#[contracttype]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EvidenceRecord {
    /// No evidence: delivery not yet confirmed, or confirmed with plain
    /// `confirm_delivery`.
    NotRecorded,
    /// The evidence `confirm_delivery_with_evidence` committed.
    Recorded(DeliveryEvidence),
}

impl From<Option<DeliveryEvidence>> for EvidenceRecord {
    fn from(evidence: Option<DeliveryEvidence>) -> Self {
        match evidence {
            Some(e) => EvidenceRecord::Recorded(e),
            None => EvidenceRecord::NotRecorded,
        }
    }
}

/// Highest moisture reading `DeliveryEvidence` accepts: 10_000 basis points
/// is 100% of the sample's mass.
pub const MAX_MOISTURE_BP: u32 = 10_000;

/// Highest aflatoxin reading `DeliveryEvidence` accepts: 1_000_000_000 parts
/// per billion is the whole sample. Anything above it cannot be a reading.
pub const MAX_AFLATOXIN_PPB: u32 = 1_000_000_000;

/// Quality readings and a document hash the warehouse operator commits with
/// the delivery attestation (#411).
///
/// Grade disputes are about evidence. Recording the key readings and a hash
/// of the lab sheet on chain at delivery puts the facts on record before
/// anyone has a reason to remember them differently. The contract checks
/// only that each value is physically possible; it does not grade the crop
/// from them — `grade_index` stays the operator's attestation.
#[contracttype]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeliveryEvidence {
    /// Moisture content in basis points of sample mass (`0..=10_000`).
    pub moisture_bp: u32,
    /// Aflatoxin test result in parts per billion (`0..=1_000_000_000`).
    pub aflatoxin_ppb: u32,
    /// SHA-256 of the lab sheet or other supporting documents, kept off
    /// chain. Must not be all zeros, which reads as "no document".
    pub evidence_hash: BytesN<32>,
}

impl DeliveryEvidence {
    /// Rejects readings no sample can produce and the all-zero hash.
    fn validate(&self) -> Result<(), Error> {
        if self.moisture_bp > MAX_MOISTURE_BP
            || self.aflatoxin_ppb > MAX_AFLATOXIN_PPB
            || self.evidence_hash.to_array() == [0u8; 32]
        {
            return Err(Error::InvalidDeliveryEvidence);
        }
        Ok(())
    }
}

/// PRD §4.2 option (b)'s FX-resolution state. All fields are zero/false for a
/// commitment initialized without an `oracle_config`; `configured` tells the
/// two apart without a second storage read.
#[contracttype]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommitmentFx {
    pub configured: bool,
    pub resolved: bool,
    pub adjusted_total: i128,
    pub shortfall_amount: i128,
    pub shortfall_funded: bool,
    pub shortfall_deadline: u64,
    pub quote_stale: bool,
}

/// Dispute freeze state; `pre_status` is `Draft` when not disputed.
#[contracttype]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommitmentDispute {
    pub pre_status: Status,
    pub deadline: u64,
}

/// A stable, versioned read model for a commitment (#256).
///
/// [`Commitment`] is the storage struct: every field exists because some guard
/// or payout needs it on chain, and its shape is free to change for storage
/// reasons. Off-chain clients read this view instead, so a storage-layout
/// change does not rewrite their ABI.
///
/// **Stability promise.** Fields are only added, or their meaning changed, in
/// a release that increments [`COMMITMENT_VIEW_SCHEMA_VERSION`]; readers
/// should refuse a `schema_version` newer than they understand and may assume
/// that a `schema_version` they do understand keeps the same field meanings.
/// The storage struct can change without a version bump — only this view's
/// shape is contractual.
///
/// The grouping is semantic, not storage order: `parties` (who), `terms`
/// (agreed before funding), `tranches` (advance claim state), `funding`
/// (two-phase payment), `delivery` (the operator's attestation), `fx` (oracle
/// conversion), and `dispute` (the bounded freeze). `status`, `created_at`
/// and `meta` stay top-level because they describe the commitment as a
/// whole.
#[contracttype]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommitmentView {
    pub schema_version: u32,
    pub status: Status,
    pub created_at: u64,
    pub meta: CommitmentMeta,
    pub parties: CommitmentParties,
    pub terms: CommitmentTerms,
    pub tranches: CommitmentTranches,
    pub funding: CommitmentFunding,
    pub delivery: CommitmentDelivery,
    pub fx: CommitmentFx,
    pub dispute: CommitmentDispute,
}

impl CommitmentView {
    /// Projects the storage struct into the read model: every `Commitment`
    /// field appears exactly once, unchanged. The one extra field,
    /// `fx.configured`, is not storage state of its own — it reports whether
    /// the `DataKey::OracleConfig` entry exists, and `delivery.evidence`
    /// comes from the `DataKey::DeliveryEvidence` entry (#411). The view is a
    /// reshaping, not a second source of truth. Kept private: the only supported construction
    /// path is the contract's own `get_commitment_view`, so no client can
    /// build a view that disagrees with stored state.
    fn from_commitment(
        env: &Env,
        c: &Commitment,
        oracle_configured: bool,
        extra_tranches: &Vec<ExtraTranche>,
        payout: &PayoutTerms,
        evidence: Option<DeliveryEvidence>,
    ) -> Self {
        Self {
            schema_version: COMMITMENT_VIEW_SCHEMA_VERSION,
            status: c.status,
            created_at: c.created_at,
            meta: c.meta.clone(),
            parties: CommitmentParties {
                buyer: c.buyer.clone(),
                cooperative: c.cooperative.clone(),
                warehouse_operator: c.warehouse_operator.clone(),
                token: c.token.clone(),
            },
            terms: CommitmentTerms {
                total_amount: c.total_amount,
                advance1_bps: c.advance1_bps,
                advance2_bps: c.advance2_bps,
                claim_window_secs: c.claim_window_secs,
                remainder_window_secs: c.remainder_window_secs,
                // The stored field is the absolute deadline `initialize`
                // computed; subtract `created_at` to report the agreed
                // window itself. `check_invariants` guarantees
                // `delivery_deadline >= created_at`, so this cannot
                // underflow.
                delivery_window_secs: c.delivery_deadline - c.created_at,
                contracted_quantity: c.contracted_quantity,
                grade_price_bps: c.grade_price_bps.clone(),
                floor_price_per_unit: c.floor_price_per_unit,
                caller_bounty_bps: c.caller_bounty_bps,
                draft_expiry_secs: if c.draft_deadline == 0 {
                    0
                } else {
                    c.draft_deadline - c.created_at
                },
                payout_rung: payout.payout_rung,
                coop_margin_bps: payout.coop_margin_bps,
                wallet_rebind_cooldown_secs: payout.wallet_rebind_cooldown_secs,
            },
            tranches: CommitmentTranches {
                advance1: TrancheView {
                    deadline: c.advance1_deadline,
                    claimed: c.advance1_claimed,
                    expired: c.advance1_expired,
                },
                advance2: TrancheView {
                    deadline: c.advance2_deadline,
                    claimed: c.advance2_claimed,
                    expired: c.advance2_expired,
                },
                extra: {
                    let mut out = Vec::new(env);
                    for t in extra_tranches.iter() {
                        out.push_back(ExtraTrancheView {
                            bps: t.bps,
                            deadline: t.deadline,
                            claimed: t.claimed,
                            expired: t.expired,
                        });
                    }
                    out
                },
            },
            funding: CommitmentFunding {
                remainder_deadline: c.remainder_deadline,
                remainder_funded: c.remainder_funded,
                floor_topup_amount: c.floor_topup_amount,
                floor_topup_funded: c.floor_topup_funded,
                floor_topup_deadline: c.floor_topup_deadline,
            },
            delivery: CommitmentDelivery {
                delivered_quantity: c.delivered_quantity,
                grade_index: c.grade_index,
                settlement_bps: c.settlement_bps,
                evidence: evidence.into(),
            },
            fx: CommitmentFx {
                configured: oracle_configured,
                resolved: c.fx_resolved,
                adjusted_total: c.fx_adjusted_total,
                shortfall_amount: c.fx_shortfall_amount,
                shortfall_funded: c.fx_shortfall_funded,
                shortfall_deadline: c.fx_shortfall_deadline,
                quote_stale: c.fx_quote_stale,
            },
            dispute: CommitmentDispute {
                pre_status: c.dispute_pre_status,
                deadline: c.dispute_deadline,
            },
        }
    }
}

/// Why a [`Receivable`] is not yet a fixed amount, or not yet collectable.
#[contracttype]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RiskReason {
    /// The commitment is frozen. It can resume where it stopped, or end in a
    /// split that gives the cooperative anything from none to all of the
    /// escrow (#443). The bounds cover both.
    Disputed,
    /// Still `Draft`: the buyer has not escrowed the deposit.
    NotFunded,
    /// At least one advance is neither claimed nor reclaimed. An advance the
    /// cooperative does not claim in time goes back to the buyer.
    AdvanceUnresolved,
    /// The buyer still owes the remainder.
    RemainderUnfunded,
    /// The warehouse operator has not attested quantity and grade.
    DeliveryUnconfirmed,
    /// `delivery_deadline` has passed without an attestation, so the buyer
    /// can take back everything still in escrow.
    DeliveryOverdue,
    /// An oracle is configured and `resolve_fx_shortfall` has not run.
    FxUnresolved,
    /// The FX top-up has been computed and the buyer has not paid it.
    FxShortfallUnfunded,
}

/// What the cooperative can still be paid by this commitment (#433), for a
/// lender pricing that payment stream.
///
/// `min` and `max` cover payments **from now on** and are in the settlement
/// token's smallest unit. They are the extremes over every terminal status
/// still reachable at the current ledger time, so a commitment that has not
/// been delivered always has `min == 0`: a cancellation or a forfeiture
/// returns the escrow to the buyer. They say nothing about *when* a terminal
/// status is reached.
///
/// Computed from this contract's own storage alone. Tokens sent to the
/// contract outside its entry points are therefore not counted, although a
/// final sweep would pay them out.
#[contracttype]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Receivable {
    /// The least the cooperative can still receive.
    pub min: i128,
    /// The most the cooperative can still receive. `None` while an
    /// unresolved FX rate decides the amount: the buyer's top-up has no
    /// ceiling this contract knows before `resolve_fx_shortfall` runs.
    pub max: Option<i128>,
    /// What the cooperative has already been paid.
    pub settled: i128,
    /// The lender named by the receivable assignment on record (#432), if
    /// any. The assignment may be capped below the remaining payments; see
    /// `get_receivable` for the cap and what has been paid against it.
    pub assigned_to: Option<Address>,
    /// Why the payment is uncertain, in the order [`RiskReason`] declares.
    /// When it is empty, `min == max`. A dispute flagged later can still end in
    /// a split outside an earlier range; nothing before it can rule that out.
    pub at_risk_reasons: Vec<RiskReason>,
}

/// Published once when a commitment is created by `initialize`, carrying
/// the immutable `CommitmentMeta` (#456). This is deliberately separate
/// from `StatusChanged` — creation is not a status transition, but it is
/// still worth an off-chain consumer's attention.
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CommitmentCreated {
    pub meta: CommitmentMeta,
}

/// Published on every real status transition — `lock`, both advance
/// releases, checkpoint, delivery confirmation, settlement, cancellation,
/// both default paths, and the dispute freeze/resume pair. Every emission
/// point is `set_status` (the only place `status` is assigned after
/// `initialize`), so a future transition gets an event by construction
/// rather than by remembering to add one.
///
/// Both statuses ride as topics, in the shape SEP-41's `transfer` uses
/// (indexed dimensions first, payload second): an off-chain consumer can
/// topic-filter for a specific transition — e.g. everything that just
/// became `Defaulted` — instead of fetching every event and decoding data.
/// `initialize` deliberately doesn't emit a `StatusChanged`: a commitment
/// being created in `Draft` is an initial state, not a transition into one
/// (it publishes the separate `CommitmentCreated` event instead).
///
/// Added for #69, which asked whether an indexer would benefit: none
/// exists yet, but the API's cache is read-triggered precisely because
/// there is no cheaper way to learn about a state change (see
/// `api/HANDOFF.md`), and this is the primitive that changes that
/// trade-off — everything else that would consume these events is
/// deliberately deferred app-side work, not a reason to withhold the
/// event surface itself.
// `data_format = "single-value"` measured as the smallest encoding for a
// zero-data-field event: 128 bytes on the wire vs 132 for both the default
// map and vec, plus ~1k fewer CPU instructions per publish (16,733 vs
// 17,798 map / 17,295 vec). With no data fields the alternative formats all
// carry an empty container, so this changes no consumer-visible field — only
// the empty-payload tag. Measured with `env.cost_estimate()`; see
// `docs/gas-costs.md` §"Event emission by data_format". Multi-field events
// stay on the map default on purpose: for them the map's field names buy
// indexer robustness for a measured +72 bytes (192 vs 120, see
// `DeliveryConfirmed`).
#[contractevent(data_format = "single-value")]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StatusChanged {
    /// Previous status, indexed as a Soroban event topic so off-chain
    /// consumers can filter by transition (e.g. everything → `Defaulted`).
    #[topic]
    pub from: Status,
    /// New status, indexed as a Soroban event topic.
    #[topic]
    pub to: Status,
}

/// Emitted after every fund transfer in a terminal or payout path —
/// `settle` (once per non-zero leg), `cancel`, `expire_remainder_window`,
/// `reclaim_on_nondelivery`, and `expire_fx_shortfall_window`.
/// `reason` is a short symbol naming the call so an indexer can reconstruct
/// each party's final balance from escrow events alone (#204).
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Payout {
    #[topic]
    pub reason: Symbol,
    pub to: Address,
    pub amount: i128,
}

/// Emitted by `claim_advance_1` / `claim_advance_2` after a tranche is
/// transferred to the cooperative. `tranche` is 1 or 2 (#202).
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TrancheClaimed {
    #[topic]
    pub tranche: u32,
    pub to: Address,
    pub amount: i128,
}

/// Emitted by `reclaim_advance_1` / `reclaim_advance_2` after a lapsed
/// tranche is returned to the buyer (#202).
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TrancheReclaimed {
    #[topic]
    pub tranche: u32,
    pub to: Address,
    pub amount: i128,
}

/// Emitted by `add_tranche` after a consented mid-season tranche is funded
/// into escrow and its claim window opens (#440). `tranche` is its 1-based
/// index (3, 4, ...).
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TrancheAdded {
    #[topic]
    pub tranche: u32,
    pub bps: u32,
    pub amount: i128,
    pub deadline: u64,
}

/// Emitted by `fund_remainder` after the buyer's second deposit lands (#202).
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RemainderFunded {
    pub from: Address,
    pub amount: i128,
}

/// Emitted by `fund_fx_shortfall` after the buyer's FX top-up lands (#202).
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FxShortfallFunded {
    pub from: Address,
    pub amount: i128,
}

/// Emitted by `reassign_buyer` after the buyer position is novated to `new_buyer` (#206).
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BuyerReassigned {
    #[topic]
    pub previous: Address,
    #[topic]
    pub new_buyer: Address,
}

/// How a dispute ended (#208, #443, #446).
#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DisputeOutcome {
    /// Unanimous three-party consent restored the pre-dispute status (`resolve_dispute`).
    Resolved,
    /// Dispute window expired and restored the pre-dispute status (`expire_dispute_window`).
    Expired,
    /// Buyer and cooperative agreed on a partial split (`resolve_dispute_split`).
    Split,
    /// Configured arbiter ruled a partial split (`arbiter_rule_split`).
    Arbitrated,
}

/// Emitted by `flag_dispute` when a named party freezes the commitment (#208, #445).
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DisputeFlagged {
    /// Named party that flagged the dispute.
    #[topic]
    pub flagger: Address,
    /// Status recorded before entering `Disputed`.
    pub pre_status: Status,
    /// Ledger timestamp when the dispute window expires.
    pub deadline: u64,
    /// Optional application-defined dispute reason code (#445).
    pub reason_code: Option<u32>,
}

/// Emitted by `resolve_dispute`, `expire_dispute_window`, `resolve_dispute_split`,
/// and `arbiter_rule_split` when a dispute ends (#208, #443).
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DisputeEnded {
    /// How the dispute concluded.
    #[topic]
    pub outcome: DisputeOutcome,
    /// Status the commitment transitioned into (`dispute_pre_status` on resume,
    /// or `Status::SettledBySplit` on split/arbitrated termination).
    pub restored: Status,
}

/// Emitted by `flag_dispute` (when `evidence_hash` is `Some`) and `add_evidence`
/// whenever a named party anchors a dispute evidence digest on chain (#445).
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EvidenceAdded {
    /// Named party that submitted the evidence digest.
    #[topic]
    pub submitter: Address,
    /// Fixed 32-byte digest anchoring the off-chain evidence artifact.
    pub evidence_hash: BytesN<32>,
    /// Zero-based index of this entry in the commitment's evidence list.
    pub index: u32,
}

/// Emitted by `resolve_dispute_split` and `arbiter_rule_split` when a disputed
/// commitment terminates by dividing the remaining escrow balance (#443).
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DisputeSplitSettled {
    /// Whether the split came from party agreement (`Split`) or an arbiter ruling (`Arbitrated`).
    #[topic]
    pub outcome: DisputeOutcome,
    /// Cooperative's agreed or ruled share in basis points (`0..=10_000`).
    pub cooperative_bps: u32,
    /// Amount transferred to the cooperative (`floor(escrow_balance * cooperative_bps / 10_000)`).
    pub cooperative_amount: i128,
    /// Amount transferred to the buyer (`escrow_balance - cooperative_amount`).
    pub buyer_amount: i128,
}

/// Emitted by `configure_arbitration` when the buyer and cooperative fix the
/// arbitration parameters in `Draft` (#446).
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ArbiterConfigured {
    /// Designated arbiter address.
    #[topic]
    pub arbiter: Address,
    /// Total arbitration fee.
    pub fee_amount: i128,
    /// Buyer's share of the fee in basis points (`0..=10_000`).
    pub buyer_fee_bps: u32,
    /// Arbiter's no-show bond amount.
    pub bond_amount: i128,
    /// Arbiter's ruling window in seconds.
    pub ruling_window_secs: u64,
}

/// Emitted by `fund_arbiter_fee` when a party escrows its share of the
/// arbitration fee (#446).
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ArbiterFeeFunded {
    /// Party (`buyer` or `cooperative`) that funded its share.
    #[topic]
    pub payer: Address,
    /// Token amount transferred into escrow by `payer`.
    pub amount: i128,
    /// `true` once both parties' shares are satisfied and the arbiter may accept.
    pub fully_funded: bool,
}

/// Emitted by `accept_arbitration` when the arbiter posts the no-show bond and
/// opens the ruling window (#446).
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ArbiterAccepted {
    /// Arbiter address that accepted the case.
    #[topic]
    pub arbiter: Address,
    /// No-show bond amount escrowed by the arbiter.
    pub bond_amount: i128,
    /// Ledger timestamp by which the arbiter must issue a ruling.
    pub ruling_deadline: u64,
}

/// Emitted by `forfeit_arbiter_bond` when the arbiter fails to rule within
/// `ruling_deadline`: fees are refunded and the bond is split between the
/// buyer and cooperative (#446).
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ArbiterBondForfeited {
    /// Arbiter whose bond was forfeited.
    #[topic]
    pub arbiter: Address,
    /// Portion of the forfeited bond paid to the buyer.
    pub buyer_bond: i128,
    /// Portion of the forfeited bond paid to the cooperative.
    pub cooperative_bond: i128,
    /// Fee amount refunded to the buyer.
    pub buyer_fee_refund: i128,
    /// Fee amount refunded to the cooperative.
    pub cooperative_fee_refund: i128,
}

/// Emitted by `resolve_fx_shortfall` after the FX shortfall amount is computed (#210).
/// `deadline` is 0 when `shortfall` is 0 (no top-up window needed).
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FxResolved {
    /// The rate the conversion actually used: `raw_rate` clamped into the
    /// FX collar (#421). Equal to `raw_rate` when no collar is set.
    pub rate: i128,
    /// The oracle's own rate, before the collar (#421).
    pub raw_rate: i128,
    pub rate_timestamp: u64,
    pub fx_adjusted_total: i128,
    pub shortfall: i128,
    pub deadline: u64,
}

/// Emitted by `configure_depeg_breaker` when both parties agree the depeg
/// circuit breaker in `Draft` (#417).
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DepegBreakerConfigured {
    pub oracle_contract: Address,
    pub peg_price: i128,
    pub depeg_threshold_bps: u32,
    pub max_hold_secs: u64,
    pub buyer_loss_share_bps: u32,
}

/// Emitted by `check_peg` when it opens the commitment's peg hold (#417).
/// `price` is the off-peg quote it read, or `0` if the oracle could not be
/// read at all.
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PegHoldEntered {
    pub price: i128,
    pub expires_at: u64,
}

/// Emitted by `check_peg` when a fresh in-band quote closes an open peg hold
/// (#417). Carries the on-peg price that closed it.
#[contractevent(data_format = "single-value")]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PegHoldRecovered {
    pub price: i128,
}

/// Emitted by `settle` when it applies the depeg loss-allocation rule after a
/// peg hold ran out with the token still off its peg (#417). `unadjusted` is
/// the cooperative's token payment before the rule, `adjusted` after it; the
/// difference came out of (or went back to) the buyer's refund.
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DepegLossAllocated {
    pub price: i128,
    pub unadjusted: i128,
    pub adjusted: i128,
}

/// Emitted by `refresh_fx_quote_status` when `fx_quote_stale` changes (#210).
/// `single-value` is the measured-cheapest encoding for a one-field event
/// (no field-name keys to carry); see `docs/gas-costs.md` §"Event emission by
/// data_format".
#[contractevent(data_format = "single-value")]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FxQuoteStaleChanged {
    pub stale: bool,
}

/// Emitted by `agree_fallback_rate` when all three parties agree a one-time
/// manual fallback FX rate (#422). Records the rate and the off-chain
/// reference hash so indexers can reconcile the fallback against the CBN or
/// other published source.
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FallbackRateAgreed {
    /// The agreed fallback rate, in the oracle's raw `price` units.
    pub rate: i128,
    /// Off-chain reference hash for the agreed rate (e.g. CBN rate hash).
    #[topic]
    pub source_ref_hash: BytesN<32>,
    /// One of the three agreeing parties (emitted as a topic for filtering).
    #[topic]
    pub agreed_by: Address,
    /// Ledger timestamp when the agreement was recorded.
    pub agreed_at: u64,
}

/// Emitted by `settle` when it consumes the one-time fallback rate (#422).
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FallbackRateUsed {
    /// The fallback rate that was consumed.
    pub rate: i128,
    /// The cooperative that was paid.
    #[topic]
    pub to: Address,
    /// Amount paid to the cooperative in the settlement token.
    pub amount: i128,
}

/// Emitted by `settle` when the on-chain swap succeeds (#423).
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SwapExecuted {
    /// The cooperative receiving the payout asset.
    #[topic]
    pub to: Address,
    /// Amount of settlement token sent to the router.
    pub amount_in: i128,
    /// Amount of payout asset received by the cooperative.
    pub amount_out: i128,
    /// The payout asset the cooperative received.
    #[topic]
    pub payout_asset: Address,
}

/// Emitted by `settle` when the swap path is skipped and the cooperative is
/// paid in the escrow token instead (#423). `reason` is `"slippage"` when
/// the swap would breach `max_slippage_bps`, or `"router"` when the router
/// could not answer.
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SwapFellBackToToken {
    /// The cooperative's share that was paid in the escrow token.
    pub coop_payment: i128,
    /// Why the swap path was not taken.
    #[topic]
    pub reason: Symbol,
}

/// Emitted by `confirm_delivery` after the operator's attestation is recorded (#212).
/// The three fields together are the trust anchor for every downstream
/// calculation: `settlement_bps` is derived from `delivered_quantity` ×
/// `grade_price_bps[grade_index]` / `contracted_quantity`, computed once and
/// never re-derived. `evidence` (#411) carries the quality readings and
/// document hash when the operator confirmed with
/// `confirm_delivery_with_evidence`. Per-member hashes stay out of this event — see
/// `docs/allocation-salt-analysis.md` for why member identity belongs
/// off-chain.
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DeliveryConfirmed {
    #[topic]
    pub grade_index: u32,
    pub delivered_quantity: u32,
    pub settlement_bps: u32,
    /// The quality evidence committed with the attestation (#411); `None`
    /// when delivery was confirmed with plain `confirm_delivery`.
    pub evidence: Option<DeliveryEvidence>,
}

/// The one call the escrow makes on a parametric cover (`contracts/cover`,
/// #435): it puts the cover in force and takes the premium from `buyer`.
#[allow(dead_code)]
#[soroban_sdk::contractclient(name = "CoverClient")]
trait Cover {
    fn activate(env: Env, buyer: Address);
}

/// Emitted by `set_cover` when both parties attach a parametric cover or
/// detach it (#435).
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CoverSet {
    pub cover: Option<Address>,
}

/// Emitted by `set_buyer_approval` when the cooperative adds an address to
/// the list `transfer_buyer` checks, or takes one off it (#434).
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BuyerApprovalSet {
    #[topic]
    pub candidate: Address,
    pub approved: bool,
}

/// Emitted by `set_allocation` after the member entitlement ledger is
/// recorded (#212). Reports the aggregate shape (member count and total
/// share basis points) without exposing individual hashes, so an indexer
/// can verify completeness without decoding the full allocation list.
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AllocationRecorded {
    pub member_count: u32,
    pub total_share_bps: u32,
}

/// Emitted by `replace_oracle_config` when both parties consent to swap the
/// oracle address (#215). The old config is not stored after replacement;
/// subscribers that need it can read it from this event's context, via the
/// previous `initialize` transaction's arguments.
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OracleConfigReplaced {
    pub new_oracle_contract: Address,
}

/// Emitted by `configure_yield` when the yield strategy, distribution policy
/// and loss-bearer rule are fixed in `Draft` (#429, #430, #431).
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct YieldConfigured {
    #[topic]
    pub pool: Address,
    pub max_utilisation_bps: u32,
    pub recipient: YieldRecipient,
    pub loss_bearer: LossBearer,
}

/// Emitted on every terminal path of a yield-configured commitment, and again
/// by `retry_withdrawal` whenever late-returning yield is distributed (#430).
/// `buyer_amount + cooperative_amount == total`, always.
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct YieldDistributed {
    pub recipient: YieldRecipient,
    pub buyer_amount: i128,
    pub cooperative_amount: i128,
    pub total: i128,
}

/// Emitted when a payout could not be made because the pool could not return
/// the funds, and was queued as a `PendingWithdrawal` instead (#431).
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WithdrawalPending {
    #[topic]
    pub reason: Symbol,
    pub to: Address,
    pub amount: i128,
}

/// Emitted when principal is written off because the pool's reported position
/// fell below the principal supplied to it (#431).
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct YieldLossRealized {
    pub loss: i128,
    pub bearer: LossBearer,
    /// Part of `loss` no owed leg could absorb (every leg already written to 0).
    pub unabsorbed: i128,
}

/// Emitted by `assign_receivable` (#432) — the buyer's on-chain notice that
/// the cooperative's payout now goes to `lender` first, up to `amount_cap`.
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReceivableAssigned {
    #[topic]
    pub cooperative: Address,
    #[topic]
    pub lender: Address,
    pub amount_cap: i128,
}

/// Emitted by `revoke_receivable` (#432).
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReceivableRevoked {
    #[topic]
    pub cooperative: Address,
    #[topic]
    pub lender: Address,
    pub paid: i128,
}

/// Emitted when an active dispute's negotiation window has strictly passed and
/// escalation to the configured arbiter takes effect (#444).
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DisputeEscalated {
    /// Configured arbiter gaining ruling authority.
    #[topic]
    pub arbiter: Address,
    /// Categorized reason recorded for the active dispute.
    #[topic]
    pub reason: DisputeReason,
    /// Ledger timestamp at which escalation was recorded.
    pub escalated_at: u64,
}

/// Emitted by `arbiter_rule` when the configured arbiter issues a binding
/// dispute ruling after the negotiation window has strictly passed
/// (#444, #449).
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DisputeRuled {
    /// Configured arbiter that authorized the ruling.
    #[topic]
    pub arbiter: Address,
    /// Categorized reason of the resolved dispute.
    #[topic]
    pub reason: DisputeReason,
    /// Binding ruling outcome applied.
    pub outcome: RulingOutcome,
    /// Commitment status entered after applying the ruling.
    pub target_status: Status,
    /// Token amount transferred to the cooperative as part of the ruling.
    pub coop_amount: i128,
    /// Token amount transferred to the buyer as part of the ruling.
    pub buyer_amount: i128,
}

/// Emitted by `commit_panel_vote`: an arbiter committed a hidden vote (#442).
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PanelVoteCommitted {
    /// The arbiter that committed.
    #[topic]
    pub arbiter: Address,
    /// The committed hash.
    pub commitment: BytesN<32>,
}

/// Emitted by `reveal_panel_vote`: an arbiter opened its vote (#442).
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PanelVoteRevealed {
    /// The arbiter that revealed.
    #[topic]
    pub arbiter: Address,
    /// The outcome voted for.
    pub outcome: RulingOutcome,
    /// The cooperative's share, for `SplitFunds`.
    pub coop_bps: u32,
}

/// Emitted by `tally_panel` when the panel's ruling is applied (#442).
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PanelRuled {
    /// Categorized reason of the resolved dispute.
    #[topic]
    pub reason: DisputeReason,
    /// The winning outcome.
    pub outcome: RulingOutcome,
    /// Votes the winning outcome received.
    pub votes: u32,
    /// Commitment status entered after applying the ruling.
    pub target_status: Status,
    /// Principal awarded to the cooperative.
    pub coop_amount: i128,
    /// Principal awarded to the buyer.
    pub buyer_amount: i128,
}

/// Emitted by `initialize_rollover` when a new season's commitment is linked
/// to its settled predecessor escrow (#450).
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EscrowRolledOver {
    /// Address of the settled predecessor commitment.
    #[topic]
    pub previous_escrow: Address,
    /// Address of the newly initialized rollover commitment.
    #[topic]
    pub new_escrow: Address,
    /// Buyer continuing across seasons.
    pub buyer: Address,
    /// Cooperative continuing across seasons.
    pub cooperative: Address,
}

/// Emitted when a floor-price guarantee requires a buyer top-up before
/// `settle` can run (#451).
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FloorTopupRequired {
    /// Additional amount the buyer must transfer into escrow.
    pub amount: i128,
    /// Inclusive deadline (`now + remainder_window_secs`) to call `fund_floor_topup`.
    pub deadline: u64,
}

/// Emitted by `fund_floor_topup` after the buyer's floor-price top-up lands (#451).
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FloorTopupFunded {
    /// The buyer who funded the top-up.
    pub from: Address,
    /// Top-up amount transferred into escrow.
    pub amount: i128,
}

/// Emitted by `cancel_with_unwind` when both parties mutually cancel with the
/// PRD §7 defined unwind schedule (#452). Off-chain reputation reporting
/// treats this outcome as **no penalty** to either party.
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CancelledWithUnwind {
    /// Agreed treatment of already-claimed advances.
    pub unwind: UnwindTerms,
    /// Total advance amount already claimed by the cooperative at cancellation.
    pub claimed_advances: i128,
    /// Remaining escrowed balance returned to the buyer.
    pub returned_escrow: i128,
}

/// Emitted when a permissionless terminal expiry call pays a caller bounty
/// out of the swept balance (#453). Not emitted when `caller_bounty_bps == 0`
/// or when the computed bounty rounds to zero.
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CallerBountyPaid {
    /// Short symbol naming the expiry path (`exp_rem`, `exp_fx`, `exp_del`, `exp_flr`).
    #[topic]
    pub reason: Symbol,
    /// Recipient address supplied by the permissionless caller.
    pub caller: Address,
    /// Bounty amount transferred to `caller` out of the swept balance.
    pub amount: i128,
}

/// Emitted by `expire_draft` when an unlocked `Draft` commitment is closed
/// strictly past its `draft_deadline` (#454).
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DraftExpired {
    /// The expired draft deadline timestamp.
    pub draft_deadline: u64,
    /// Whether a pre-lock allocation ledger entry was removed from persistent storage.
    pub allocation_released: bool,
}

/// The pre-delivery range: every status `cancel` and `reassign_buyer`
/// accept. Past `Delivered` the buyer no longer gates any remaining action,
/// so moving a position or unwinding the deal there would be a no-op
/// dressed up as a real transfer — see those functions' doc comments.
const PRE_DELIVERY: &[Status] = &[
    Status::Draft,
    Status::Locked,
    Status::Advance1Released,
    Status::CheckpointPassed,
    Status::Advance2Released,
    Status::ReadyForDelivery,
];

/// The range with funds already at stake or a claim outstanding, but no
/// delivery attested yet: the two seller-failure paths
/// (`reclaim_on_nondelivery`, `expire_delivery_window`) are reachable
/// exactly here, and `Draft` is deliberately excluded (nothing was ever
/// escrowed at that point).
const LOCKED_THROUGH_READY: &[Status] = &[
    Status::Locked,
    Status::Advance1Released,
    Status::CheckpointPassed,
    Status::Advance2Released,
    Status::ReadyForDelivery,
];

/// Every active (non-terminal, non-disputed) status: the range in which buyer
/// and cooperative may opt into an arbiter escalation config via
/// `configure_arbiter` (#444).
const DRAFT_THROUGH_DELIVERED: &[Status] = &[
    Status::Draft,
    Status::Locked,
    Status::Advance1Released,
    Status::CheckpointPassed,
    Status::Advance2Released,
    Status::ReadyForDelivery,
    Status::Delivered,
];

/// `DRAFT_THROUGH_DELIVERED` plus `Settled`: where a member may bind a wallet
/// for Rung 3 pushes (#379), which run after settlement.
const DRAFT_THROUGH_SETTLED: &[Status] = &[
    Status::Draft,
    Status::Locked,
    Status::Advance1Released,
    Status::CheckpointPassed,
    Status::Advance2Released,
    Status::ReadyForDelivery,
    Status::Delivered,
    Status::Settled,
];

/// The dispute window: everything the three named parties can freeze — from
/// the first status with money escrowed (`Locked`) through the operator's
/// delivery attestation (`Delivered`). Not `Draft` (nothing to freeze), not
/// any terminal status, and not `Disputed` itself (a dispute can't be
/// re-flagged while it is already open).
const LOCKED_THROUGH_DELIVERED: &[Status] = &[
    Status::Locked,
    Status::Advance1Released,
    Status::CheckpointPassed,
    Status::Advance2Released,
    Status::ReadyForDelivery,
    Status::Delivered,
];

/// Every status in which the buyer position can still move, plus `Disputed`:
/// a freeze ends without the cooperative once it lapses, so the cooperative
/// must be able to withdraw an approval while it lasts.
const PRE_DELIVERY_OR_DISPUTED: &[Status] = &[
    Status::Draft,
    Status::Locked,
    Status::Advance1Released,
    Status::CheckpointPassed,
    Status::Advance2Released,
    Status::ReadyForDelivery,
    Status::Disputed,
];

/// The terminal statuses: no further lifecycle call is accepted, and a
/// yield-configured commitment's pool position is fully unwound (#431).
const TERMINAL: &[Status] = &[
    Status::Settled,
    Status::Cancelled,
    Status::Defaulted,
    Status::Forfeited,
    Status::SettledBySplit,
];

/// One status-gated public method — the key into the declared transition
/// table, [`Self::allowed_from`].
///
/// This enum plus that one function **is** the state machine's source of
/// truth (#227). Every `can_*` guard in this file begins with
/// `Self::require_status(c, Method::X)`, so a method's accepted source
/// statuses are written exactly once; before this table existed, the same
/// `Locked..=ReadyForDelivery` range was hand-copied into four different
/// guard functions and `Disputed`-is-never-accepted was implied by a dozen
/// separate lists that all had to stay in sync. Adding a call means adding
/// a row here, and a status that admits nothing can be read off the table
/// directly.
///
/// Two rows (`ClaimAdvance1`/`ClaimAdvance2`, `ReclaimAdvance1`/
/// `ReclaimAdvance2`) declare **no** status gate, and that is deliberate,
/// not an omission: an advance window, once opened, stays claimable (or
/// reclaimable) while `advanceN_deadline` is open regardless of what the
/// deal's status has since moved on to — crop progress doesn't wait on
/// paperwork, and a dispute freeze deliberately does not stop a tranche
/// window that is already ticking (pinned by
/// `claim_advance_1_while_disputed_still_pays` and
/// `reclaim_advance_1_while_disputed_still_refunds`). Their real guards are
/// the deadline/flag predicates in `can_claim_tranche`/
/// `can_reclaim_tranche`, which is why the table says `None` rather than
/// listing every status.
// One more row, `RetryWithdrawal` (#431), is ungated for a different reason:
// a payout queued because the lending pool could not return funds must stay
// collectable in every status, including the terminal ones where no other
// call runs. Its real guard is "is anything pending" (`can_retry_withdrawal`).
#[derive(Clone, Copy)]
enum Method {
    SetAllocation,
    /// #391: agree the member-uniqueness registry. `Draft` only, like every
    /// other configuration the two parties settle before funds move.
    SetMemberRegistry,
    /// #388: commit to the member wallet list (Rung 2). `Draft` only, for the
    /// same reason `set_allocation` is.
    SetAllocationRoot,
    /// #379: bind a member's wallet for Rung 3 pushes. From `Draft` through
    /// `Settled`: a member may opt in to a push until the pool is swept.
    BindMemberWallet,
    SetCover,
    Lock,
    ExpireDraft,
    ExtendDeliveryDeadline,
    ReleaseAdvance1,
    ClaimAdvance1,
    ReclaimAdvance1,
    MarkCheckpoint,
    ReleaseAdvance2,
    ClaimAdvance2,
    ReclaimAdvance2,
    AddTranche,
    ClaimExtraTranche,
    ReclaimExtraTranche,
    ReadyForDelivery,
    FundRemainder,
    ExpireRemainderWindow,
    ReclaimOnNondelivery,
    ExpireDeliveryWindow,
    ConfirmDelivery,
    FundFloorTopup,
    ExpireFloorTopupWindow,
    Settle,
    ResolveFxShortfall,
    RefreshFxQuoteStatus,
    ReplaceOracleConfig,
    FundFxShortfall,
    ExpireFxShortfallWindow,
    Cancel,
    CancelWithUnwind,
    ReassignBuyer,
    SetBuyerApproval,
    TransferBuyer,
    ReassignOperator,
    FlagDispute,
    AddEvidence,
    ResolveDispute,
    ResolveDisputeSplit,
    ExpireDisputeWindow,
    ConfigureArbiter,
    EscalateDispute,
    ArbiterRule,
    ConfigureArbiterPanel,
    CommitPanelVote,
    RevealPanelVote,
    TallyPanel,
    ConfigureArbitration,
    FundArbiterFee,
    AcceptArbitration,
    ArbiterRuleSplit,
    ForfeitArbiterBond,
    ConfigureYield,
    RetryWithdrawal,
    AssignReceivable,
    RevokeReceivable,
    AgreeFallbackRate,
    ConfigureDepegBreaker,
    CheckPeg,
}

impl Method {
    /// The declared transition table: for each method, the source statuses
    /// it accepts. `None` means "this method has no status gate at all"
    /// (see the enum's doc for the two tranche pairs, and why).
    ///
    /// An empty list is never used: a method reachable from nowhere is far
    /// more likely to be a table mistake than a real state, and is
    /// impossible to exercise.
    const fn allowed_from(self) -> Option<&'static [Status]> {
        match self {
            Method::SetAllocation
            | Method::SetCover
            | Method::Lock
            | Method::ExpireDraft
            | Method::ConfigureArbitration
            | Method::ConfigureArbiterPanel
            | Method::ConfigureYield
            | Method::SetMemberRegistry
            | Method::SetAllocationRoot
            | Method::ConfigureDepegBreaker => Some(&[Status::Draft]),
            Method::AssignReceivable | Method::RevokeReceivable => Some(DRAFT_THROUGH_DELIVERED),
            Method::BindMemberWallet => Some(DRAFT_THROUGH_SETTLED),
            // #431: a pending payout must stay collectable whatever the
            // status — including every terminal one, where nothing else runs.
            Method::RetryWithdrawal => None,
            Method::ExtendDeliveryDeadline => Some(LOCKED_THROUGH_READY),
            Method::ReleaseAdvance1 => Some(&[Status::Locked]),
            Method::MarkCheckpoint => Some(&[Status::Advance1Released]),
            Method::ReleaseAdvance2 => Some(&[Status::CheckpointPassed]),
            Method::ReadyForDelivery => Some(&[Status::Advance2Released]),
            Method::ClaimAdvance1
            | Method::ReclaimAdvance1
            | Method::ClaimAdvance2
            | Method::ReclaimAdvance2
            | Method::ClaimExtraTranche
            | Method::ReclaimExtraTranche => None,
            Method::AddTranche => Some(LOCKED_THROUGH_READY),
            Method::FundRemainder | Method::ExpireRemainderWindow | Method::ConfirmDelivery => {
                Some(&[Status::ReadyForDelivery])
            }
            Method::ReclaimOnNondelivery | Method::ExpireDeliveryWindow => {
                Some(LOCKED_THROUGH_READY)
            }
            Method::Settle
            | Method::FundFloorTopup
            | Method::ExpireFloorTopupWindow
            | Method::ResolveFxShortfall
            | Method::RefreshFxQuoteStatus
            | Method::ReplaceOracleConfig
            | Method::FundFxShortfall
            | Method::ExpireFxShortfallWindow
            | Method::AgreeFallbackRate
            | Method::CheckPeg => Some(&[Status::Delivered]),
            Method::Cancel
            | Method::CancelWithUnwind
            | Method::ReassignBuyer
            | Method::TransferBuyer
            | Method::ReassignOperator => Some(PRE_DELIVERY),
            Method::ConfigureArbiter => Some(DRAFT_THROUGH_DELIVERED),
            Method::SetBuyerApproval => Some(PRE_DELIVERY_OR_DISPUTED),
            Method::FlagDispute => Some(LOCKED_THROUGH_DELIVERED),
            Method::AddEvidence
            | Method::ResolveDispute
            | Method::ResolveDisputeSplit
            | Method::ExpireDisputeWindow
            | Method::EscalateDispute
            | Method::ArbiterRule
            | Method::CommitPanelVote
            | Method::RevealPanelVote
            | Method::TallyPanel
            | Method::FundArbiterFee
            | Method::AcceptArbitration
            | Method::ArbiterRuleSplit
            | Method::ForfeitArbiterBond => Some(&[Status::Disputed]),
        }
    }
}

#[contract]
pub struct EscrowContract;

#[contractimpl]
impl EscrowContract {
    /// Creates the commitment in `Draft`. No funds move yet.
    ///
    /// Requires the buyer's auth because they're the one committing to a
    /// future deposit — the cooperative and warehouse operator don't need
    /// to co-sign contract creation itself, only the state transitions
    /// that matter to them (`mark_checkpoint`, `confirm_delivery`).
    ///
    /// The three party addresses are *not* required to be distinct, on
    /// purpose. Role separation is enforced where it matters — at each
    /// state transition, by that role's own `require_auth()` — rather than
    /// by a distinctness check here. Collapsing buyer, cooperative and
    /// warehouse onto one principal is a legitimate deployment choice (a
    /// cooperative that also runs the warehouse, or a minimal single-signer
    /// validation deployment); `initialize` records the parties it is handed
    /// and does not second-guess them. The consequence is accepted, not
    /// hidden: with one principal in all three roles every multi-party
    /// consent gate reduces to that single signer. See the tests
    /// `initialize_allows_buyer_cooperative_and_warehouse_to_be_one_address`
    /// and `all_three_identical_parties_accept_only_that_principals_signature`.
    ///
    /// `grade_price_bps` must be non-empty, may hold at most
    /// `MAX_GRADE_ENTRIES` entries, and every entry must be ≤ 10_000.
    ///
    /// **`token` must have standard SEP-41 transfer semantics — ideally a
    /// Stellar Asset Contract (SAC).** The contract calls `balance()` and
    /// `transfer()` on `token` and relies on both to behave as SEP-41
    /// specifies: `transfer(amount)` moves exactly `amount` from sender
    /// to receiver with no fee skim, and `balance(id)` reports what `id`
    /// actually holds. Non-standard tokens that implement the SEP-41
    /// interface but misbehave — fee-on-transfer, lying `balance()` — do
    /// not corrupt the escrow's accounting (`settle`/`cancel` either leave
    /// money with the wrong party or trap mid-call, never over-pay), but
    /// they do harm the cooperative, who did not pick the address. See
    /// threat-model entry 30's sub-case and the pinned behavior in
    /// `contracts/escrow/tests/nonstandard_token.rs`. The real HarvestLock
    /// API deployments only ever pass a SAC (USDC testnet / USDC
    /// mainnet); anything calling `initialize` directly (CLI, tests, a
    /// future direct caller) must honor this requirement itself.
    ///
    /// **A commitment abandoned at Draft forever (#96)**: this call moves
    /// no funds, and `lock` is the first and only place in the whole
    /// contract where funds can enter — every token transfer into the
    /// contract happens inside `lock` (the deposit) or `fund_remainder` /
    /// `fund_fx_shortfall` (both unreachable before `lock`, since their
    /// status guards require states only `lock` can produce). So for a
    /// commitment that is deployed, initialized, and then simply never
    /// touched again while still `Draft`: **there are no funds at stake to
    /// reclaim, because none ever left the buyer.** The contract's balance
    /// of `token` is provably zero — the buyer never approved or sent
    /// anything, and a `balance()` call on the token contract for this
    /// address confirms it independently of this contract's own state. The
    /// formal unwind does exist even at this stage — `cancel` is reachable
    /// from `Draft` and refunds the contract's whole balance to the buyer,
    /// which here refunds zero and just records the `Cancelled`
    /// transition — but it needs both the buyer's and the cooperative's
    /// consent, and consent is not needed to *protect* anyone: with no
    /// funds escrowed there is nothing for a reclamation path to reclaim.
    /// `reclaim_on_nondelivery` deliberately refuses `Draft` for the same
    /// reason. The only thing an abandoned Draft leaves behind is its
    /// storage entry, whose lifetime (and eventual archival) is covered by
    /// docs/storage-ttl.md — a dead record, not lost money.
    ///
    /// # Errors
    ///
    /// - [`Error::AlreadyInitialized`] — called on an already-initialized contract instance.
    /// - [`Error::ZeroAmount`] — `total_amount` is zero or negative.
    /// - [`Error::AmountTooLarge`] — `total_amount` exceeds `MAX_TOTAL_AMOUNT` (`i128::MAX / 10_000`).
    /// - [`Error::InvalidBps`] — `advance1_bps + advance2_bps > 10_000`.
    /// - [`Error::InvalidWindow`] — any of `claim_window_secs`, `remainder_window_secs`, or `delivery_window_secs` is zero.
    /// - [`Error::InvalidQuantity`] — `contracted_quantity` is zero.
    /// - [`Error::InvalidGradeSchedule`] — `grade_price_bps` is empty or contains an entry exceeding 10_000.
    /// - [`Error::GradeScheduleTooLong`] — `grade_price_bps` has more than `MAX_GRADE_ENTRIES` entries.
    /// - [`Error::InvalidOracleConfig`] — invalid asset selection, quote age or denomination.
    /// - [`Error::InvalidPriceIndexConfig`] — `price_index_config` is `Some` with `max_age_secs == 0` or a bps value over 10_000.
    /// **Signature (#270)**: the eight numeric/list terms travel as one
    /// named [`CommitmentTerms`] struct rather than eight positional
    /// parameters, so a swapped `advance1_bps`/`advance2_bps` — or
    /// `claim_window_secs`/`remainder_window_secs` — can no longer
    /// type-check, and generated clients name every field. The parties and
    /// the optional `oracle_config` stay standalone arguments: an
    /// `Address` cannot be confused for another `Address` by position in
    /// the way adjacent `u32`/`u64` terms can, and `OracleConfig` is a
    /// separate optional concern, not an agreed term. Per
    /// docs/versioning.md §2 this is a MINOR **BREAKING** change; the
    /// migration is one call-site reshape, with validation and stored
    /// state identical to before.
    pub fn initialize(
        env: Env,
        buyer: Address,
        cooperative: Address,
        warehouse_operator: Address,
        token: Address,
        terms: CommitmentTerms,
        // Immutable metadata stored on the commitment (#456).
        meta: CommitmentMeta,
        // Some if this deal needs the oracle_rate conversion path — see
        // the module doc. None for a plain deal.
        oracle_config: Option<OracleConfig>,
        // Some for an index-linked price adjustment within a band (#455).
        // None for a fixed-price deal.
        price_index_config: Option<PriceIndexConfig>,
    ) -> Result<(), Error> {
        Self::validate_init_params(&env, &terms, &oracle_config, &price_index_config)?;
        buyer.require_auth();
        Self::save_initial_commitment(
            &env,
            buyer,
            cooperative,
            warehouse_operator,
            token,
            terms,
            meta,
            oracle_config,
            price_index_config,
            None,
        );
        Ok(())
    }

    /// Creates a new season's commitment in `Draft` linked to a settled
    /// predecessor escrow (#450). No funds move yet.
    ///
    /// Verifies on-chain that `previous_escrow` is an initialized commitment
    /// in terminal `Status::Settled` whose `buyer` and `cooperative` match the
    /// rollover parties, records `Commitment::previous_escrow = Some(previous_escrow)`,
    /// and emits [`EscrowRolledOver`] linking the new instance to its predecessor.
    ///
    /// **Auth**: requires both `buyer` and `cooperative` consent
    /// (`require_once_each(&[&buyer, &cooperative])`).
    ///
    /// # Errors
    ///
    /// - [`Error::AlreadyInitialized`] — called on an already-initialized instance.
    /// - [`Error::PredecessorNotSettled`] — `previous_escrow` is self-referential,
    ///   uninitialized, unreachable, or not in `Status::Settled`.
    /// - [`Error::RolloverPartyMismatch`] — `buyer` or `cooperative` does not match
    ///   the settled predecessor commitment.
    /// - All term and oracle validation errors documented on [`Self::initialize`].
    pub fn initialize_rollover(
        env: Env,
        previous_escrow: Address,
        buyer: Address,
        cooperative: Address,
        warehouse_operator: Address,
        token: Address,
        terms: CommitmentTerms,
        oracle_config: Option<OracleConfig>,
    ) -> Result<(), Error> {
        Self::validate_init_params(&env, &terms, &oracle_config, &None)?;
        if previous_escrow == env.current_contract_address() {
            return Err(Error::PredecessorNotSettled);
        }
        let pred_view =
            match EscrowContractClient::new(&env, &previous_escrow).try_get_commitment_view() {
                Ok(Ok(view)) => view,
                _ => return Err(Error::PredecessorNotSettled),
            };
        if pred_view.status != Status::Settled {
            return Err(Error::PredecessorNotSettled);
        }
        if pred_view.parties.buyer != buyer || pred_view.parties.cooperative != cooperative {
            return Err(Error::RolloverPartyMismatch);
        }
        Self::require_once_each(&[&buyer, &cooperative]);

        Self::save_initial_commitment(
            &env,
            buyer.clone(),
            cooperative.clone(),
            warehouse_operator,
            token,
            terms,
            pred_view.meta,
            oracle_config,
            None,
            Some(previous_escrow.clone()),
        );
        EscrowRolledOver {
            previous_escrow,
            new_escrow: env.current_contract_address(),
            buyer,
            cooperative,
        }
        .publish(&env);
        Ok(())
    }

    /// Returns the settled predecessor escrow address recorded by
    /// `initialize_rollover`, or `None` for a first-season / standalone
    /// commitment (#450).
    ///
    /// No auth required — read-only view, callable by anyone.
    pub fn get_previous_escrow(env: Env) -> Result<Option<Address>, Error> {
        Ok(Self::load(&env)?.previous_escrow)
    }

    /// Configures an optional arbiter and negotiation window for this
    /// commitment (#444).
    ///
    /// One-time and immutable once set, callable from any active pre-dispute
    /// state (`Draft` through `Delivered`). Once configured, flagging a dispute
    /// starts a negotiation window of `config.negotiation_window_secs`; arbiter
    /// calls (`escalate_dispute` / `arbiter_rule`) are rejected while
    /// `now <= escalation_deadline` and open strictly after it
    /// (`now > escalation_deadline`).
    ///
    /// **Auth**: requires both `buyer` and `cooperative` consent
    /// (`require_once_each(&[&c.buyer, &c.cooperative])`).
    ///
    /// # Errors
    ///
    /// - [`Error::NotInitialized`] — `initialize` has not run yet.
    /// - [`Error::InvalidState`] — commitment is `Disputed` or in a terminal state.
    /// - [`Error::ArbiterAlreadyConfigured`] — an arbiter or arbiter panel was already configured.
    /// - [`Error::InvalidWindow`] — `config.negotiation_window_secs == 0`.
    /// - [`Error::InvalidArbiterConfig`] — `config.arbiter` is the buyer or the cooperative.
    pub fn configure_arbiter(env: Env, config: EscalationConfig) -> Result<(), Error> {
        let c = Self::load(&env)?;
        Self::can_configure_arbiter(&env, &c)?;
        if config.negotiation_window_secs == 0 {
            return Err(Error::InvalidWindow);
        }
        if config.arbiter == c.buyer || config.arbiter == c.cooperative {
            return Err(Error::InvalidArbiterConfig);
        }
        Self::require_once_each(&[&c.buyer, &c.cooperative]);
        env.storage()
            .instance()
            .set(&DataKey::EscalationConfig, &config);
        Ok(())
    }

    /// Returns the configured arbiter and negotiation window, if
    /// `configure_arbiter` has run (#444).
    ///
    /// No auth required — read-only view, callable by anyone.
    pub fn get_escalation_config(env: Env) -> Result<Option<EscalationConfig>, Error> {
        let _ = Self::load(&env)?;
        Ok(env.storage().instance().get(&DataKey::EscalationConfig))
    }

    /// The configured oracle, if `initialize` set one.
    ///
    /// No auth required — read-only view, callable by anyone.
    pub fn get_oracle_config(env: Env) -> Result<Option<OracleConfig>, Error> {
        let _ = Self::load(&env)?; // NotInitialized if the commitment itself doesn't exist
        Ok(env.storage().instance().get(&DataKey::OracleConfig))
    }

    /// The commitment's immutable metadata (crop, region, season, agreement
    /// hash), set at `initialize` (#456).
    ///
    /// No auth required — read-only view, callable by anyone.
    pub fn get_metadata(env: Env) -> Result<CommitmentMeta, Error> {
        Ok(Self::load(&env)?.meta)
    }

    /// The configured index-linked price adjustment, if `initialize` set one
    /// (#455).
    ///
    /// No auth required — read-only view, callable by anyone.
    pub fn get_price_index_config(env: Env) -> Result<Option<PriceIndexConfig>, Error> {
        let _ = Self::load(&env)?; // NotInitialized if the commitment itself doesn't exist
        Ok(env.storage().instance().get(&DataKey::PriceIndexConfig))
    }

    /// The index value snapshotted at `lock`, if any (#455). `None` when no
    /// price index is configured or the feed was stale/missing at lock time —
    /// in which case `settle` falls back to the fixed price.
    ///
    /// No auth required — read-only view, callable by anyone.
    pub fn get_price_index_base(env: Env) -> Result<Option<i128>, Error> {
        let _ = Self::load(&env)?; // NotInitialized if the commitment itself doesn't exist
        Ok(env.storage().instance().get(&DataKey::PriceIndexBase))
    }

    /// Replaces a broken oracle configuration with a new one, with two-party
    /// consent (issue #215). Addresses F1 (unreachable oracle) by letting the
    /// buyer and cooperative substitute a working `oracle_config` before
    /// `fx_resolved` is set.
    ///
    /// Only legal in `Status::Delivered` while `fx_resolved` is false.
    /// The new config is validated the same way `initialize` does
    /// (one asset, positive age and bounded denomination). Requires buyer
    /// and cooperative to co-sign. Switching provider, asset, second source or
    /// TWAP discards the previous delivery quote so it cannot be priced in the
    /// new units.
    pub fn replace_oracle_config(env: Env, new_config: OracleConfig) -> Result<(), Error> {
        let mut c = Self::load(&env)?;
        Self::can_replace_oracle_config(&env, &c)?;
        new_config.validate()?;
        Self::require_once_each(&[&c.buyer, &c.cooperative]);
        let old: OracleConfig = env
            .storage()
            .instance()
            .get(&DataKey::OracleConfig)
            .unwrap();
        if !old.same_rate_terms(&new_config) {
            c.fx_recorded_price = 0;
            c.fx_recorded_timestamp = 0;
            c.fx_quote_stale = false;
            Self::save(&env, &c);
        }
        let new_oracle_contract = new_config.oracle_contract.clone();
        env.storage()
            .instance()
            .set(&DataKey::OracleConfig, &new_config);
        OracleConfigReplaced {
            new_oracle_contract,
        }
        .publish(&env);
        Ok(())
    }

    /// Agrees a one-time manual fallback FX rate with all three named
    /// parties (#422). Usable only from `Status::Delivered`, only after the
    /// fallback grace period has strictly passed with no fresh quote, and
    /// only when no fallback rate has been agreed yet. Requires buyer,
    /// cooperative, **and** warehouse operator to co-sign (deduplicated via
    /// `require_once_each`) — this is unanimous three-party consent. Records the rate and the off-chain reference
    /// hash (e.g. a CBN published-rate hash), then emits `FallbackRateAgreed`.
    ///
    /// The agreed rate is one-time: `settle` may consume it exactly once,
    /// and only when a live oracle quote is unavailable (`!peg_ok` from
    /// `get_fx_health`). It can never override a fresh oracle rate.
    ///
    /// # Errors
    ///
    /// - [`Error::InvalidState`] — commitment is not in `Delivered`.
    /// - [`Error::FallbackGraceNotPassed`] — the grace period since the last
    ///   failed oracle probe has not strictly passed.
    /// - [`Error::FreshOracleAvailable`] — `get_fx_health` reports `peg_ok`,
    ///   so a live quote is still usable and the fallback is not needed.
    /// - [`Error::FallbackRateAlreadySet`] — a fallback rate has already been
    ///   agreed for this commitment.
    /// - [`Error::InvalidBps`] — `rate` is zero or negative, or
    ///   `source_ref_hash` is all zeros.
    pub fn agree_fallback_rate(
        env: Env,
        rate: i128,
        source_ref_hash: BytesN<32>,
    ) -> Result<(), Error> {
        let c = Self::load(&env)?;
        Self::can_agree_fallback_rate(&env, &c)?;
        // Grace period: must be strictly past `FX_FALLBACK_GRACE_SECS` since
        // `fx_quote_stale` was last flipped true by `refresh_fx_quote_status`,
        // which anchors the window in `FallbackGraceStarted`. No anchor yet
        // means no stale probe has been recorded, so the grace period cannot
        // have started — refuse.
        let now = env.ledger().timestamp();
        let grace_started: Option<u64> =
            env.storage().instance().get(&DataKey::FallbackGraceStarted);
        let Some(grace_started) = grace_started else {
            return Err(Error::FallbackGraceNotPassed);
        };
        if now <= grace_started.saturating_add(FX_FALLBACK_GRACE_SECS) {
            return Err(Error::FallbackGraceNotPassed);
        }
        // A fresh oracle quote is available: the fallback is not needed.
        let health = Self::get_fx_health_internal(&env)?;
        if health.peg_ok {
            return Err(Error::FreshOracleAvailable);
        }
        if rate <= 0 {
            return Err(Error::InvalidBps);
        }
        if source_ref_hash == BytesN::<32>::from_array(&env, &[0u8; 32]) {
            return Err(Error::InvalidBps);
        }
        Self::require_once_each(&[&c.buyer, &c.cooperative, &c.warehouse_operator]);
        let buyer = c.buyer.clone();

        env.storage().instance().set(
            &DataKey::FallbackRate,
            &FallbackRate {
                rate,
                source_ref_hash: source_ref_hash.clone(),
                agreed_at: now,
                used: false,
            },
        );
        FallbackRateAgreed {
            rate,
            source_ref_hash,
            agreed_by: buyer,
            agreed_at: now,
        }
        .publish(&env);
        Ok(())
    }

    /// Reads the current rate for this commitment's configured oracle
    /// asset, enforcing the staleness bound. A pure read against
    /// Reflector's own stored history, not a state transition — callable
    /// in any status, including after `Settled`.
    ///
    /// No auth required — permissionless read.
    pub fn oracle_rate(env: Env) -> Result<OracleRate, Error> {
        let _ = Self::load(&env)?;
        let config: OracleConfig = env
            .storage()
            .instance()
            .get(&DataKey::OracleConfig)
            .ok_or(Error::OracleNotConfigured)?;
        Self::read_oracle_rate(&env, &config)
    }

    /// Read-only FX health view (#424): reports the live oracle rate's
    /// freshness, divergence from the delivery-attested peg, and whether the
    /// rate sits inside the collar. Zero side effects — no storage writes,
    /// no events, no panics on missing or faulting oracle data.
    ///
    /// No auth required — permissionless read.
    pub fn get_fx_health(env: Env) -> Result<FxHealth, Error> {
        let _ = Self::load(&env)?; // NotInitialized if no commitment exists
        Self::get_fx_health_internal(&env)
    }

    /// Internal shared implementation of `get_fx_health`. Never propagates
    /// oracle errors: a missing/unavailable/faulting oracle degrades to a
    /// stale, out-of-collar health report instead of returning an error.
    fn get_fx_health_internal(env: &Env) -> Result<FxHealth, Error> {
        let config: Option<OracleConfig> = env.storage().instance().get(&DataKey::OracleConfig);

        let Some(config) = config else {
            return Ok(FxHealth {
                last_rate: 0,
                last_timestamp: 0,
                stale: true,
                divergence_bps: 0,
                in_collar: true,
                peg_ok: false,
            });
        };

        let rate = match Self::read_oracle_rate(env, &config) {
            Ok(r) => r,
            // Any oracle fault — missing, stale, future, unavailable, invalid
            // — degrades to a stale health report rather than surfacing as
            // an error (#424: never panics on missing/malformed data).
            Err(_) => {
                return Ok(FxHealth {
                    last_rate: 0,
                    last_timestamp: 0,
                    stale: true,
                    divergence_bps: 0,
                    in_collar: false,
                    peg_ok: false,
                });
            }
        };

        // Peg reference: the rate recorded at `confirm_delivery` time
        // (`fx_recorded_price`), when present. No peg recorded means nothing
        // to diverge from — divergence is 0, collar holds, peg_ok follows
        // the successful oracle read.
        let c = match env
            .storage()
            .instance()
            .get::<_, Commitment>(&DataKey::Commitment)
        {
            Some(c) => c,
            None => {
                return Ok(FxHealth {
                    last_rate: rate.price,
                    last_timestamp: rate.timestamp,
                    stale: false,
                    divergence_bps: 0,
                    in_collar: true,
                    peg_ok: true,
                });
            }
        };

        let peg = if c.fx_recorded_price != 0 {
            c.fx_recorded_price
        } else {
            return Ok(FxHealth {
                last_rate: rate.price,
                last_timestamp: rate.timestamp,
                stale: false,
                divergence_bps: 0,
                in_collar: true,
                peg_ok: true,
            });
        };

        let delta = rate.price as i128 - peg as i128;
        let divergence_bps = delta * 10_000 / peg;
        let in_collar = divergence_bps.abs() <= FX_COLLAR_BPS;
        let peg_ok = in_collar;

        Ok(FxHealth {
            last_rate: rate.price,
            last_timestamp: rate.timestamp,
            stale: false,
            divergence_bps,
            in_collar,
            peg_ok,
        })
    }

    /// Shared by the public `oracle_rate` wrapper above and
    /// `resolve_fx_shortfall` below, so the actual Reflector-calling and
    /// staleness-checking logic exists exactly once. Takes `&OracleConfig`
    /// rather than re-reading storage, since `resolve_fx_shortfall`
    /// already has its own copy in hand and needs the rest of it
    /// (`denominated_amount`) right after this call.
    ///
    /// Uses the generated `try_lastprice`, not the panicking `lastprice`
    /// (#245). A missing or crashing oracle, or a reply that doesn't decode
    /// as `Option<PriceData>`, comes back as `Error::OracleUnavailable`
    /// instead of aborting the caller's whole invocation.
    fn read_oracle_rate(env: &Env, config: &OracleConfig) -> Result<OracleRate, Error> {
        let primary = Self::read_fx_source(env, &config.oracle_contract, &config.asset()?, config);
        let Some(second) = config.second_source()? else {
            return primary;
        };
        let primary = primary.and_then(|r| Self::normalise_rate(env, &config.oracle_contract, r));
        let secondary = Self::read_fx_source(env, &second.oracle_contract, &second.asset, config)
            .and_then(|r| Self::normalise_rate(env, &second.oracle_contract, r));
        match (primary, secondary) {
            (Ok(a), Ok(b)) => Self::median_rate(a, b, second.max_divergence_bps),
            (Ok(only), Err(_)) | (Err(_), Ok(only)) => Ok(only),
            // Neither is usable. Staleness is the failure waiting cures, so
            // report it if either source has it; otherwise the primary's.
            (Err(_), Err(Error::OracleStale)) => Err(Error::OracleStale),
            (Err(e), Err(_)) => Err(e),
        }
    }

    /// One source's rate in that source's own decimals: its last price, or
    /// its time-weighted average when TWAP terms are configured (#420).
    fn read_fx_source(
        env: &Env,
        oracle_contract: &Address,
        asset: &ReflectorAsset,
        config: &OracleConfig,
    ) -> Result<OracleRate, Error> {
        match config.twap()? {
            Some(twap) => {
                Self::read_sep40_twap(env, oracle_contract, asset, config.max_age_secs, &twap)
            }
            None => Self::read_sep40_rate(env, oracle_contract, asset, config.max_age_secs),
        }
    }

    fn read_oracle_decimals(env: &Env, oracle_contract: &Address) -> Result<u32, Error> {
        match ReflectorPulseClient::new(env, oracle_contract).try_decimals() {
            Ok(Ok(decimals)) => Ok(decimals),
            Ok(Err(_)) | Err(_) => Err(Error::OracleUnavailable),
        }
    }

    /// Rescales a source's rate to `DUAL_SOURCE_DECIMALS` (#419).
    fn normalise_rate(
        env: &Env,
        oracle_contract: &Address,
        rate: OracleRate,
    ) -> Result<OracleRate, Error> {
        let decimals = Self::read_oracle_decimals(env, oracle_contract)?;
        let power = |exponent| {
            10i128
                .checked_pow(exponent)
                .ok_or(Error::OracleConversionOutOfRange)
        };
        let price = match decimals.checked_sub(DUAL_SOURCE_DECIMALS) {
            Some(excess) => rate.price / power(excess)?,
            None => rate
                .price
                .checked_mul(power(DUAL_SOURCE_DECIMALS - decimals)?)
                .ok_or(Error::OracleConversionOutOfRange)?,
        };
        // A price below the common scale's resolution floors to zero.
        if price == 0 {
            return Err(Error::OraclePriceInvalid);
        }
        Ok(OracleRate { price, ..rate })
    }

    /// Median of two same-scale rates, refusing if the gap exceeds
    /// `max_divergence_bps` of the lower one (#419). Measuring against the
    /// lower price makes the check independent of source order. The result
    /// carries the older of the two timestamps.
    fn median_rate(
        a: OracleRate,
        b: OracleRate,
        max_divergence_bps: u32,
    ) -> Result<OracleRate, Error> {
        let low = a.price.min(b.price);
        let gap = a.price.max(b.price) - low;
        let scaled_gap = gap
            .checked_mul(10_000)
            .ok_or(Error::OracleConversionOutOfRange)?;
        let allowed = low
            .checked_mul(i128::from(max_divergence_bps))
            .ok_or(Error::OracleConversionOutOfRange)?;
        if scaled_gap > allowed {
            return Err(Error::OraclePricesDiverged);
        }
        Ok(OracleRate {
            price: low + gap / 2,
            timestamp: a.timestamp.min(b.timestamp),
        })
    }

    /// Time-weighted average of a source's recent records (#420).
    ///
    /// Each record's price holds from its own timestamp until the next newer
    /// record (the newest one until now), so it is weighted by that span,
    /// clipped to the window. Staleness applies per record: no price counts
    /// for longer than `max_age_secs` after it was published, so a gap in the
    /// history is left out of the average rather than filled by whichever
    /// print happened to precede it. The newest record must itself be fresh,
    /// and the counted spans must add up to at least half the window.
    ///
    /// Records must come newest first, as Reflector returns them; any other
    /// order is refused as `OraclePriceInvalid`.
    fn read_sep40_twap(
        env: &Env,
        oracle_contract: &Address,
        price_asset: &ReflectorAsset,
        max_age_secs: u64,
        twap: &Twap,
    ) -> Result<OracleRate, Error> {
        let client = ReflectorPulseClient::new(env, oracle_contract);
        let quotes = match client.try_prices(price_asset, &twap.records) {
            Ok(Ok(quotes)) => quotes,
            Ok(Err(_)) | Err(_) => return Err(Error::OracleUnavailable),
        }
        .ok_or(Error::OraclePriceUnavailable)?;

        let now = env.ledger().timestamp();
        let window_start = now.saturating_sub(twap.window_secs);
        let mut newest = None;
        let mut held_until = now;
        let mut weighted_sum = 0i128;
        let mut covered = 0u64;
        // `try_iter`: elements decode lazily, and `iter` would trap on one
        // that isn't a `PriceData`.
        for quote in quotes.try_iter().take(twap.records as usize) {
            let quote = quote.map_err(|_| Error::OracleUnavailable)?;
            if newest.is_none() {
                Self::check_quote(&quote, now, max_age_secs)?;
                newest = Some(quote.timestamp);
            } else if quote.price <= 0 || quote.timestamp >= held_until {
                return Err(Error::OraclePriceInvalid);
            }
            let from = quote.timestamp.max(window_start);
            let until = held_until.min(quote.timestamp.saturating_add(max_age_secs));
            // Zero when the price lapsed before the window opened.
            let weight = until.saturating_sub(from);
            weighted_sum = quote
                .price
                .checked_mul(i128::from(weight))
                .and_then(|w| weighted_sum.checked_add(w))
                .ok_or(Error::OracleConversionOutOfRange)?;
            covered += weight;
            held_until = quote.timestamp;
            if held_until <= window_start {
                break;
            }
        }
        let timestamp = newest.ok_or(Error::OraclePriceUnavailable)?;
        if covered < twap.window_secs.div_ceil(2) {
            return Err(Error::OracleHistoryTooThin);
        }
        Ok(OracleRate {
            price: weighted_sum / i128::from(covered),
            timestamp,
        })
    }

    /// The checks every quote used as a current price must pass.
    fn check_quote(quote: &PriceData, now: u64, max_age_secs: u64) -> Result<(), Error> {
        if quote.price <= 0 {
            return Err(Error::OraclePriceInvalid);
        }
        if quote.timestamp > now {
            return Err(Error::OracleTimestampInFuture);
        }
        if now - quote.timestamp > max_age_secs {
            return Err(Error::OracleStale);
        }
        Ok(())
    }

    /// Shared SEP-40 read with a staleness bound, used both by the FX
    /// `oracle_config` path and by the index-linked `price_index_config`
    /// path (#455). Preserves every validation `read_oracle_rate` had:
    /// missing/crashing oracle, missing asset quote, non-positive price,
    /// future timestamp, and stale quote.
    fn read_sep40_rate(
        env: &Env,
        oracle_contract: &Address,
        price_asset: &ReflectorAsset,
        max_age_secs: u64,
    ) -> Result<OracleRate, Error> {
        let client = ReflectorPulseClient::new(env, oracle_contract);
        let quote = match client.try_lastprice(price_asset) {
            Ok(Ok(quote)) => quote,
            // Outer `Err`: the call itself failed (no contract there, the
            // callee panicked or returned an error). Inner `Err`: it
            // answered, but not with a value of the expected type.
            Ok(Err(_)) | Err(_) => return Err(Error::OracleUnavailable),
        }
        .ok_or(Error::OraclePriceUnavailable)?;
        Self::check_quote(&quote, env.ledger().timestamp(), max_age_secs)?;

        Ok(OracleRate {
            price: quote.price,
            timestamp: quote.timestamp,
        })
    }

    /// Cooperative-authored record of member farmers' entitlement shares
    /// — PRD's "member allocation ledger capture at lock-in." **Record-
    /// only in v1**: `settle` still pays the cooperative wallet a lump
    /// sum; this doesn't pro-rate an on-chain payout across members. That
    /// matches PRD §4.9's own stated v1 default (Transparency Ladder
    /// Rung 1 — "Payment settles to the cooperative wallet. Each
    /// member's entitlement is on chain and readable; members receive an
    /// SMS stating their share") — not an open question this contract
    /// deferred, but the documented default. Pro-rated on-chain payout
    /// (Rung 2+) would need real design work (N token transfers instead
    /// of one, rounding-remainder handling) and isn't built.
    ///
    /// One-time and immutable once set — no amend function exists.
    /// `members` must be non-empty, may hold at most
    /// `MAX_ALLOCATION_MEMBERS` entries, and the shares must sum to at
    /// most 10_000 bps.
    /// Deliberately **not** required before `lock`: a solo-farmer
    /// commitment with no cooperative pooling shouldn't be forced through
    /// a ledger step that doesn't apply to it, and gating `lock` on this
    /// would be a real behavior change affecting every existing
    /// commitment shape, not a decision this session is making
    /// unilaterally. Cooperative-gated, not buyer-consented — this is the
    /// cooperative's own membership data, not a term the buyer negotiates.
    ///
    /// **Independence from delivery grading**: the member list and its count
    /// are strictly internal to cooperative entitlement tracking and have no
    /// coupling with `confirm_delivery`'s `grade_index` (which indexes the
    /// quality pricing schedule `grade_price_bps`).
    pub fn set_allocation(env: Env, members: Vec<AllocationMember>) -> Result<(), Error> {
        let c = Self::load(&env)?;
        Self::can_set_allocation(&env, &c)?;
        if members.is_empty() {
            return Err(Error::InvalidAllocation);
        }
        if members.len() > MAX_ALLOCATION_MEMBERS {
            return Err(Error::AllocationTooLarge);
        }
        let mut total_bps: u32 = 0;
        for m in members.iter() {
            total_bps = total_bps.saturating_add(m.share_bps);
        }
        if total_bps > 10_000 {
            return Err(Error::InvalidAllocation);
        }
        c.cooperative.require_auth();

        // #391: with a registry configured, every member is claimed against
        // it before the allocation is stored. A member already counted by
        // another live commitment aborts the whole call — PRD §16.3's
        // cross-contract uniqueness check — so the allocation is never
        // recorded in a state the registry disagrees with.
        Self::register_allocation_members(&env, &members)?;

        let member_count = members.len();
        env.storage()
            .persistent()
            .set(&DataKey::Allocation, &members);
        Self::bump_allocation_ttl(&env);
        AllocationRecorded {
            member_count,
            total_share_bps: total_bps,
        }
        .publish(&env);
        Ok(())
    }

    /// Commit to the member wallet list so members can claim their own shares
    /// (Transparency Ladder Rung 2; `docs/transparency-ladder.md` §5).
    ///
    /// `root` is the Merkle root over the sorted member leaves, each
    /// `sha256(0x00 || member_hash || be32(share_bps) || wallet_xdr)` — see
    /// [`allocation_leaf`]. With a root set, `settle` holds back
    /// `total_share_bps` of the cooperative payment as a claimable pool and
    /// each member pulls their share with [`Self::claim_share`]. Without one,
    /// settlement is unchanged: one lump sum to the cooperative, Rung 1.
    ///
    /// Requires `set_allocation` to have run — the root commits to the same
    /// members, and `total_share_bps` is copied from the recorded allocation
    /// so `settle` never has to re-read the member list.
    ///
    /// `Draft` only, cooperative-gated (it commits the cooperative's own
    /// membership data, like `set_allocation`), and immutable once set.
    ///
    /// Only on a commitment that agreed `PayoutRung::MemberClaims` or
    /// `DirectByDefault` at `initialize` (#378); `PayoutRungMismatch`
    /// otherwise. Those rungs cannot `lock` without a root.
    pub fn set_allocation_root(env: Env, root: BytesN<32>) -> Result<(), Error> {
        let c = Self::load(&env)?;
        Self::require_status(&c, Method::SetAllocationRoot)?;
        // #378: the rung is agreed at `initialize`. A Rung 1 commitment pays
        // the cooperative one lump sum, so it has no member pool to commit to.
        if Self::payout_terms(&env).payout_rung == PayoutRung::Transparent {
            return Err(Error::PayoutRungMismatch);
        }
        if env.storage().instance().has(&DataKey::AllocationRoot) {
            return Err(Error::AllocationRootAlreadySet);
        }
        let members: Vec<AllocationMember> = env
            .storage()
            .persistent()
            .get(&DataKey::Allocation)
            .ok_or(Error::AllocationNotSet)?;
        c.cooperative.require_auth();

        let mut total_share_bps: u32 = 0;
        for m in members.iter() {
            total_share_bps = total_share_bps.saturating_add(m.share_bps);
        }
        let commitment = AllocationCommitment {
            root,
            member_count: members.len(),
            total_share_bps,
        };
        env.storage()
            .instance()
            .set(&DataKey::AllocationRoot, &commitment);
        AllocationRootSet {
            root: commitment.root,
            member_count: commitment.member_count,
            total_share_bps,
        }
        .publish(&env);
        Ok(())
    }

    /// The committed member wallet list, if `set_allocation_root` has run.
    ///
    /// A client building a claim reads this and checks it against the member
    /// list the API serves, so a wrong or compromised list is detected before
    /// anything is signed (`docs/transparency-ladder.md` §12).
    ///
    /// No auth required — read-only view.
    pub fn get_allocation_root(env: Env) -> Result<Option<AllocationCommitment>, Error> {
        let _ = Self::load(&env)?;
        Ok(env.storage().instance().get(&DataKey::AllocationRoot))
    }

    /// The claimable member pool, if settlement has funded one.
    ///
    /// No auth required — read-only view.
    pub fn get_member_pool(env: Env) -> Result<Option<MemberPool>, Error> {
        let _ = Self::load(&env)?;
        Ok(env.storage().instance().get(&DataKey::MemberPool))
    }

    /// Whether this member has already claimed.
    ///
    /// No auth required — read-only view.
    pub fn has_claimed(env: Env, member_hash: BytesN<32>) -> bool {
        env.storage()
            .persistent()
            .has(&DataKey::MemberClaimed(member_hash))
    }

    /// One member's entitlement, computed live from the commitment's current
    /// state (#385): their share, what they have received from advances, the
    /// range they are still projected to be owed, and what the contract has
    /// already paid them. See [`MemberEntitlement`].
    ///
    /// The figures use the contract's own payout arithmetic, so they match
    /// what it pays after grade, quantity and FX adjustments rather than a
    /// client's recomputation from the terms. Before delivery the projection
    /// is a range bounded by the grade schedule; once delivery is attested
    /// and every advance is resolved it is exact, and once the commitment has
    /// ended `min == max`. The range comes from the same bounds as
    /// `get_receivable_view`, widened by one unit per advance still
    /// claimable for the separate floor each payment rounds with.
    ///
    /// No auth required — read-only view. Never fails on account of the
    /// commitment's status.
    ///
    /// # Errors
    ///
    /// - [`Error::NotInitialized`] — `initialize` has not run yet.
    /// - [`Error::AllocationNotSet`] — no allocation has been recorded.
    /// - [`Error::MemberNotInAllocation`] — `member_hash` is not in it.
    pub fn get_member_entitlement(
        env: Env,
        member_hash: BytesN<32>,
    ) -> Result<MemberEntitlement, Error> {
        let c = Self::load(&env)?;
        let members: Vec<AllocationMember> = env
            .storage()
            .persistent()
            .get(&DataKey::Allocation)
            .ok_or(Error::AllocationNotSet)?;
        let mut listed_bps: u32 = 0;
        let mut share_bps: Option<u32> = None;
        for m in members.iter() {
            listed_bps = listed_bps.saturating_add(m.share_bps);
            if m.member_hash == member_hash {
                share_bps = Some(m.share_bps);
            }
        }
        let share_bps = share_bps.ok_or(Error::MemberNotInAllocation)?;
        let root: Option<AllocationCommitment> =
            env.storage().instance().get(&DataKey::AllocationRoot);
        // What the contract divides by: the root's copy once one is committed.
        let total_bps = root.as_ref().map_or(listed_bps, |r| r.total_share_bps);
        let terms = Self::payout_terms(&env);
        let share = |funded: i128| Self::share_of(funded, share_bps, total_bps);
        let part = |payment: i128| Self::members_part(&terms, total_bps, payment);

        // The members' part of every advance claimed so far: what the pool
        // took from each (Rungs 2/3), or what the cooperative owes them for
        // it (Rung 1). Per tranche, because each is floored separately.
        let extra = Self::load_extra_tranches(&env);
        let mut advances_funded: i128 = 0;
        // Advances still claimable, each a payment of its own still to come.
        let now = env.ledger().timestamp();
        let mut claimable: i128 = 0;
        for num in 1..=Self::total_tranche_count(&extra) {
            match Self::tranche_snapshot(&c, &extra, num) {
                Ok((bps, _, true, _)) => {
                    advances_funded =
                        advances_funded.saturating_add(part(Self::bps_amount(c.total_amount, bps)));
                }
                Ok((_, deadline, false, false)) if deadline == 0 || now <= deadline => {
                    claimable += 1;
                }
                _ => {}
            }
        }
        let advance_received = share(advances_funded);

        let pooled = root.is_some();
        let pool_funded: i128 = env
            .storage()
            .instance()
            .get(&DataKey::MemberPoolFunded)
            .unwrap_or(0);
        let (min, max) = if pooled && Self::status_is_terminal(&c.status) {
            // Ended: the pool holds every payment the members will ever get.
            let rest = (share(pool_funded) - advance_received).max(0);
            (rest, Some(rest))
        } else {
            // The cooperative's side is still to be paid `receivable` beyond
            // what it has had; the advances are part of what it has had.
            let receivable = Self::get_receivable_view(env.clone())?;
            let claimed_advances = Self::claimed_by_coop(&c, &extra);
            let lifetime_rest = |still: i128| {
                let rest = (receivable.settled.saturating_add(still) - claimed_advances).max(0);
                (share(advances_funded.saturating_add(part(rest))) - advance_received).max(0)
            };
            // Each payment still to come is floored on its own: allow one
            // unit of rounding for every advance that can still be claimed.
            let slack = claimable;
            (
                (lifetime_rest(receivable.min) - slack).max(0),
                receivable
                    .max
                    .map(|m| lifetime_rest(m).saturating_add(slack)),
            )
        };

        let claimed = if !pooled {
            0
        } else if env
            .storage()
            .persistent()
            .has(&DataKey::MemberClaimed(member_hash.clone()))
        {
            share(pool_funded)
        } else {
            env.storage()
                .persistent()
                .get(&DataKey::MemberPaid(member_hash))
                .unwrap_or(0)
        };

        Ok(MemberEntitlement {
            share_bps,
            payout_rung: terms.payout_rung,
            advance_received,
            projected_settlement_min: min,
            projected_settlement_max: max,
            claimed,
        })
    }

    /// What this member's share of the funded pool comes to, without claiming
    /// it (`docs/transparency-ladder.md` §7).
    ///
    /// Returns 0 when no pool is funded. Note this is the share of everything
    /// funded so far (advances and settlement, #384), so it does not change
    /// as others claim; it does not subtract what this member has already
    /// been paid. `get_member_entitlement` does.
    ///
    /// No auth required — read-only view.
    pub fn quote_share(env: Env, share_bps: u32) -> Result<i128, Error> {
        let _ = Self::load(&env)?;
        let Some(commitment) = env
            .storage()
            .instance()
            .get::<_, AllocationCommitment>(&DataKey::AllocationRoot)
        else {
            return Ok(0);
        };
        let Some(funded) = env
            .storage()
            .instance()
            .get::<_, i128>(&DataKey::MemberPoolFunded)
        else {
            return Ok(0);
        };
        Ok(Self::share_of(
            funded,
            share_bps,
            commitment.total_share_bps,
        ))
    }

    /// Claim one member's share of the member pool (Rung 2).
    ///
    /// `proof` is the bottom-up sibling path for this member's leaf. The
    /// contract rebuilds the leaf from the arguments, recomputes the root and
    /// refuses anything that does not match the committed one — so the claim
    /// is checkable by anyone against the cooperative's published list, and a
    /// member cannot claim more than the share the buyer agreed to.
    ///
    /// The pool is funded by every advance the cooperative claims as well as
    /// by `settle` (#384). Before the commitment ends a member may claim
    /// their share of the advances funded so far, and claim again later for
    /// what has been added since; each claim pays the member's share of
    /// everything funded, less what they have already been paid. Once the
    /// commitment has ended (normally `Settled`), the next claim is the
    /// member's last: it pays the rest and marks them claimed.
    ///
    /// Auth: `wallet`, the address in the leaf. A correct proof signed by
    /// anyone else is refused: the wallet is part of what the root commits to.
    ///
    /// Returns the amount transferred.
    ///
    /// # Errors
    ///
    /// - [`Error::InvalidState`] — nothing has been paid into the pool yet.
    /// - [`Error::AllocationRootNotSet`] — the commitment has no root.
    /// - [`Error::InvalidProof`] — the leaf and proof do not give the root.
    /// - [`Error::MemberAlreadyClaimed`] — the member's last claim is done.
    /// - [`Error::NothingToClaim`] — before the end, nothing new since this
    ///   member's last claim.
    /// - [`Error::ClaimWindowClosed`] — the commitment has ended and its
    ///   window has closed, or the pool was swept.
    pub fn claim_share(
        env: Env,
        member_hash: BytesN<32>,
        share_bps: u32,
        wallet: Address,
        proof: Vec<BytesN<32>>,
    ) -> Result<i128, Error> {
        let c = Self::load(&env)?;
        // Before settlement only an advance can have funded the pool (#384).
        if c.status != Status::Settled && !env.storage().instance().has(&DataKey::MemberPool) {
            return Err(Error::InvalidState);
        }
        let commitment: AllocationCommitment = env
            .storage()
            .instance()
            .get(&DataKey::AllocationRoot)
            .ok_or(Error::AllocationRootNotSet)?;
        // Authorized before any storage is touched, so a wrong signer is
        // refused without the contract doing the proof work.
        wallet.require_auth();

        let leaf = allocation_leaf(&env, &member_hash, share_bps, &wallet);
        if allocation_root_from_proof(&env, &leaf, &proof) != commitment.root {
            return Err(Error::InvalidProof);
        }
        let claimed_key = DataKey::MemberClaimed(member_hash.clone());
        if env.storage().persistent().has(&claimed_key) {
            return Err(Error::MemberAlreadyClaimed);
        }
        let mut pool: MemberPool = env
            .storage()
            .instance()
            .get(&DataKey::MemberPool)
            .ok_or(Error::ClaimWindowClosed)?;
        // The window only closes once the commitment has ended: before
        // that the pool cannot be swept, so a claim must not be refused.
        let ended = Self::status_is_terminal(&c.status);
        if ended && env.ledger().timestamp() > pool.claim_deadline {
            return Err(Error::ClaimWindowClosed);
        }
        let funded: i128 = env
            .storage()
            .instance()
            .get(&DataKey::MemberPoolFunded)
            .unwrap_or(pool.remaining);
        let paid_key = DataKey::MemberPaid(member_hash.clone());
        let early_claims = env.storage().instance().has(&DataKey::MemberEarlyClaims);
        let paid: i128 = if early_claims {
            env.storage().persistent().get(&paid_key).unwrap_or(0)
        } else {
            0
        };
        // Floored arithmetic guarantees the pool covers every share (§7), so
        // the cap at `remaining` is belt and braces, not a reachable branch.
        let amount = (Self::share_of(funded, share_bps, commitment.total_share_bps) - paid)
            .max(0)
            .min(pool.remaining);
        if !ended && amount == 0 {
            return Err(Error::NothingToClaim);
        }

        // Effects before interaction, as everywhere else in this contract.
        let max_ttl = env.storage().max_ttl();
        if ended {
            env.storage().persistent().set(&claimed_key, &true);
            env.storage()
                .persistent()
                .extend_ttl(&claimed_key, max_ttl / 2, max_ttl);
            pool.claimed_count = pool.claimed_count.saturating_add(1);
        } else {
            env.storage().persistent().set(&paid_key, &(paid + amount));
            env.storage()
                .persistent()
                .extend_ttl(&paid_key, max_ttl / 2, max_ttl);
            if !early_claims {
                env.storage()
                    .instance()
                    .set(&DataKey::MemberEarlyClaims, &true);
            }
        }
        pool.remaining -= amount;
        let remaining = pool.remaining;
        env.storage().instance().set(&DataKey::MemberPool, &pool);

        if amount > 0 {
            token::Client::new(&env, &c.token).transfer(
                &env.current_contract_address(),
                &wallet,
                &amount,
            );
        }
        ShareClaimed {
            member_hash,
            wallet,
            amount,
            pool_remaining: remaining,
        }
        .publish(&env);
        Ok(amount)
    }

    /// Pay whatever members never claimed to the cooperative, once the claim
    /// window has closed (`docs/transparency-ladder.md` §8).
    ///
    /// Permissionless: the recipient is fixed and anyone may finish the
    /// commitment's accounting. The cooperative then owes those members off
    /// chain — Rung 1, correctly, for the members the ladder could not reach.
    ///
    /// Also emits `AllocationRemainder` (#377) with the part of the sweep that
    /// is rounding remainder rather than unclaimed shares.
    ///
    /// Allowed once the commitment has ended in any way, not only `Settled`:
    /// a commitment cancelled or defaulted after an advance was claimed
    /// still holds that advance's members' part (#384), and the window for
    /// it runs from the end.
    ///
    /// Returns the amount swept.
    pub fn sweep_member_pool(env: Env) -> Result<i128, Error> {
        let c = Self::load(&env)?;
        if !Self::status_is_terminal(&c.status) {
            return Err(Error::InvalidState);
        }
        let commitment: AllocationCommitment = env
            .storage()
            .instance()
            .get(&DataKey::AllocationRoot)
            .ok_or(Error::AllocationRootNotSet)?;
        let pool: MemberPool = env
            .storage()
            .instance()
            .get(&DataKey::MemberPool)
            .ok_or(Error::ClaimWindowClosed)?;
        if env.ledger().timestamp() <= pool.claim_deadline {
            return Err(Error::ClaimWindowOpen);
        }
        let amount = pool.remaining;
        env.storage().instance().remove(&DataKey::MemberPool);
        if amount > 0 {
            token::Client::new(&env, &c.token).transfer(
                &env.current_contract_address(),
                &c.cooperative,
                &amount,
            );
        }
        // #377: the floored shares of every recorded member leave a remainder
        // of less than one unit each. It is part of `amount`; disclosing it
        // separately lets an auditor tell rounding from unclaimed shares.
        let funded: i128 = env
            .storage()
            .instance()
            .get(&DataKey::MemberPoolFunded)
            .unwrap_or(0);
        let members: Vec<AllocationMember> = env
            .storage()
            .persistent()
            .get(&DataKey::Allocation)
            .unwrap_or(Vec::new(&env));
        let remainder =
            allocation_remainder(funded, &members, commitment.total_share_bps).min(amount);
        AllocationRemainder {
            amount: remainder,
            recipient: c.cooperative.clone(),
        }
        .publish(&env);
        MemberPoolSwept {
            amount,
            unclaimed_members: commitment.member_count.saturating_sub(pool.claimed_count),
        }
        .publish(&env);
        Ok(amount)
    }

    /// Permissionless — Rung 3's push crank (#378, `docs/transparency-ladder.md`
    /// §3): pays a page of members their shares without them having to claim.
    ///
    /// Each entry is a leaf of the allocation root with its proof — the same
    /// values `claim_share` takes — so the caller chooses who is paid next
    /// but never where to or how much: the destination and the share are the
    /// ones the root commits to. An entry is paid when its proof checks, the
    /// member has not been paid yet, and either
    /// - its wallet is the one the member bound with `bind_member_wallet`
    ///   (`SharePushed`), or
    /// - its wallet is the cooperative's own address — the cooperative
    ///   committed itself as the wallet of a member who has none, so the share
    ///   falls back to it (`ShareToCooperative`).
    ///
    /// Any other entry is skipped, not failed, and stays claimable with
    /// `claim_share`: a push that cannot reach one member must not block the
    /// page, and a transfer that fails (a missing trustline) is skipped the
    /// same way. `Settled`, Rung 3 and an open claim window only; at most
    /// `MAX_PUSH_SHARES` entries.
    ///
    /// Returns how many entries were paid.
    pub fn push_shares(env: Env, entries: Vec<MemberShare>) -> Result<u32, Error> {
        let c = Self::load(&env)?;
        if c.status != Status::Settled {
            return Err(Error::InvalidState);
        }
        if Self::payout_terms(&env).payout_rung != PayoutRung::DirectByDefault {
            return Err(Error::PayoutRungMismatch);
        }
        if entries.len() > MAX_PUSH_SHARES {
            return Err(Error::PushBatchTooLarge);
        }
        let commitment: AllocationCommitment = env
            .storage()
            .instance()
            .get(&DataKey::AllocationRoot)
            .ok_or(Error::AllocationRootNotSet)?;
        let mut pool: MemberPool = env
            .storage()
            .instance()
            .get(&DataKey::MemberPool)
            .ok_or(Error::ClaimWindowClosed)?;
        if env.ledger().timestamp() > pool.claim_deadline {
            return Err(Error::ClaimWindowClosed);
        }
        let funded: i128 = env
            .storage()
            .instance()
            .get(&DataKey::MemberPoolFunded)
            .unwrap_or(pool.remaining);
        let token = token::Client::new(&env, &c.token);
        let this = env.current_contract_address();
        let max_ttl = env.storage().max_ttl();
        let early_claims = env.storage().instance().has(&DataKey::MemberEarlyClaims);
        let mut pushed = 0u32;
        for e in entries.iter() {
            let to_cooperative = e.wallet == c.cooperative;
            if !to_cooperative {
                let bound: Option<MemberWallet> = env
                    .storage()
                    .persistent()
                    .get(&DataKey::MemberWallet(e.member_hash.clone()));
                if bound.map(|b| b.wallet) != Some(e.wallet.clone()) {
                    continue;
                }
            }
            let leaf = allocation_leaf(&env, &e.member_hash, e.share_bps, &e.wallet);
            if allocation_root_from_proof(&env, &leaf, &e.proof) != commitment.root {
                continue;
            }
            let claimed_key = DataKey::MemberClaimed(e.member_hash.clone());
            if env.storage().persistent().has(&claimed_key) {
                continue;
            }
            // An advance share the member already claimed is not paid twice.
            let paid: i128 = if early_claims {
                env.storage()
                    .persistent()
                    .get(&DataKey::MemberPaid(e.member_hash.clone()))
                    .unwrap_or(0)
            } else {
                0
            };
            let amount = (Self::share_of(funded, e.share_bps, commitment.total_share_bps) - paid)
                .max(0)
                .min(pool.remaining);
            // Soroban never re-enters a contract already on the call stack,
            // so paying before recording cannot be raced; it is what lets a
            // failed transfer be skipped without undoing anything.
            if amount > 0 && !matches!(token.try_transfer(&this, &e.wallet, &amount), Ok(Ok(()))) {
                continue;
            }
            env.storage().persistent().set(&claimed_key, &true);
            env.storage()
                .persistent()
                .extend_ttl(&claimed_key, max_ttl / 2, max_ttl);
            pool.remaining -= amount;
            pool.claimed_count = pool.claimed_count.saturating_add(1);
            pushed += 1;
            if to_cooperative {
                ShareToCooperative {
                    member_hash: e.member_hash,
                    amount,
                }
                .publish(&env);
            } else {
                SharePushed {
                    member_hash: e.member_hash,
                    wallet: e.wallet,
                    amount,
                }
                .publish(&env);
            }
        }
        env.storage().instance().set(&DataKey::MemberPool, &pool);
        Ok(pushed)
    }

    /// Opts a member's wallet in to Rung 3 pushes (#379). Requires both
    /// `wallet`'s auth — whoever controls it proves it is live and agrees to
    /// receive — and the cooperative's, which vouches that `member_hash` is
    /// its member. Neither alone can bind, and a stranger who learns a
    /// member hash can do nothing with it.
    ///
    /// Binding routes no money: `push_shares` pays a leaf only when the
    /// leaf's own wallet is the bound one, and the leaf is fixed by the root
    /// the buyer agreed to (`docs/transparency-ladder.md` §6). Re-binding
    /// takes the same two signatures and `wallet_rebind_cooldown_secs` since
    /// the last binding. `wallet` may be an account or a contract wallet, but
    /// not this contract or the cooperative. Only the salted hash, the
    /// wallet and the binding time are stored. Rung 3 only, from `Draft`
    /// through `Settled`.
    ///
    /// # Errors
    ///
    /// - [`Error::InvalidState`] — outside `Draft` through `Settled`.
    /// - [`Error::PayoutRungMismatch`] — the commitment is not Rung 3.
    /// - [`Error::InvalidMemberWallet`] — `wallet` is this contract or the cooperative.
    /// - [`Error::WalletRebindTooSoon`] — bound less than the cooldown ago.
    pub fn bind_member_wallet(
        env: Env,
        member_hash: BytesN<32>,
        wallet: Address,
    ) -> Result<(), Error> {
        let c = Self::load(&env)?;
        Self::require_status(&c, Method::BindMemberWallet)?;
        let terms = Self::payout_terms(&env);
        if terms.payout_rung != PayoutRung::DirectByDefault {
            return Err(Error::PayoutRungMismatch);
        }
        if wallet == env.current_contract_address() || wallet == c.cooperative {
            return Err(Error::InvalidMemberWallet);
        }
        let now = env.ledger().timestamp();
        let key = DataKey::MemberWallet(member_hash.clone());
        if let Some(bound) = env.storage().persistent().get::<_, MemberWallet>(&key) {
            if now
                < bound
                    .bound_at
                    .saturating_add(terms.wallet_rebind_cooldown_secs)
            {
                return Err(Error::WalletRebindTooSoon);
            }
        }
        Self::require_once_each(&[&wallet, &c.cooperative]);

        env.storage().persistent().set(
            &key,
            &MemberWallet {
                wallet: wallet.clone(),
                bound_at: now,
            },
        );
        let max_ttl = env.storage().max_ttl();
        env.storage()
            .persistent()
            .extend_ttl(&key, max_ttl / 2, max_ttl);
        MemberWalletBound {
            member_hash,
            wallet,
        }
        .publish(&env);
        Ok(())
    }

    /// The wallet a member bound for Rung 3 pushes (#379), if any.
    ///
    /// No auth required — read-only view.
    pub fn get_member_wallet(env: Env, member_hash: BytesN<32>) -> Option<MemberWallet> {
        env.storage()
            .persistent()
            .get(&DataKey::MemberWallet(member_hash))
    }

    /// Agree the member-uniqueness registry this commitment reports to
    /// (#391, PRD §16.3).
    ///
    /// With a registry configured, `set_allocation` registers every member
    /// against it and is refused if any of them is already counted by another
    /// live commitment — the cross-contract uniqueness check PRD §16.3 asks
    /// for. Without one, nothing changes: the allocation is recorded exactly
    /// as before, which is the Rung 1 behaviour every existing commitment has.
    ///
    /// `Draft` only, buyer + cooperative consent, and immutable once set:
    /// repointing it mid-commitment would strand every member already
    /// registered under the old registry.
    pub fn set_member_registry(env: Env, registry: Address) -> Result<(), Error> {
        let c = Self::load(&env)?;
        Self::require_status(&c, Method::SetMemberRegistry)?;
        if env.storage().instance().has(&DataKey::MemberRegistry) {
            return Err(Error::MemberRegistryAlreadySet);
        }
        Self::require_once_each(&[&c.buyer, &c.cooperative]);
        env.storage()
            .instance()
            .set(&DataKey::MemberRegistry, &registry);
        Ok(())
    }

    /// The configured member-uniqueness registry, if any (#391).
    ///
    /// No auth required — read-only view.
    pub fn get_member_registry(env: Env) -> Result<Option<Address>, Error> {
        let _ = Self::load(&env)?;
        Ok(env.storage().instance().get(&DataKey::MemberRegistry))
    }

    /// Consent, on this commitment's behalf, to one member being counted by
    /// both this commitment and `other` at once (#391).
    ///
    /// This is half of the two-party override for legitimate multi-crop
    /// membership — a farmer in a maize cooperative and a separate cassava
    /// cooperative is not double-counting anything. The member is only
    /// admitted to the second commitment once `other` has granted the matching
    /// half, so neither cooperative can unilaterally admit a member the other
    /// is already counting.
    ///
    /// Cooperative-gated: the membership data is the cooperative's own, the
    /// same party `set_allocation` is gated on.
    pub fn consent_multi_commitment(
        env: Env,
        member_hash: BytesN<32>,
        other: Address,
    ) -> Result<(), Error> {
        let c = Self::load(&env)?;
        let registry: Address = env
            .storage()
            .instance()
            .get(&DataKey::MemberRegistry)
            .ok_or(Error::MemberRegistryNotSet)?;
        c.cooperative.require_auth();
        MemberRegistryClient::new(&env, &registry).grant_override(
            &env.current_contract_address(),
            &member_hash,
            &other,
        );
        Ok(())
    }

    /// Release a page of this commitment's members from the registry once the
    /// commitment has reached a terminal status (#391).
    ///
    /// Permissionless: a finished commitment has no interest left to protect,
    /// and the entries are pure storage rent once it can never count a member
    /// again. Paged because an allocation may hold up to
    /// `MAX_ALLOCATION_MEMBERS` members and each release is a ledger write —
    /// releasing all of them inside `settle` would put settlement one
    /// allocation-size change away from exceeding the per-transaction write
    /// limit, for bookkeeping that does not affect settlement at all.
    ///
    /// Returns how many entries this page actually removed. Re-running a page
    /// is harmless and returns 0, so a crank needs no cursor of its own.
    ///
    /// Note that a missed release is not a stuck member: the registry treats a
    /// slot held by a terminal commitment as free and lets the next
    /// commitment take it over. This reclaims storage; it does not guard
    /// correctness.
    pub fn release_members(env: Env, offset: u32, limit: u32) -> Result<u32, Error> {
        let c = Self::load(&env)?;
        if !Self::status_is_terminal(&c.status) {
            return Err(Error::MemberReleaseNotTerminal);
        }
        let registry: Address = env
            .storage()
            .instance()
            .get(&DataKey::MemberRegistry)
            .ok_or(Error::MemberRegistryNotSet)?;
        let members: Vec<AllocationMember> = env
            .storage()
            .persistent()
            .get(&DataKey::Allocation)
            .ok_or(Error::AllocationNotSet)?;
        let page = Self::member_hash_page(&env, &members, offset, limit);
        if page.is_empty() {
            return Ok(0);
        }
        Ok(MemberRegistryClient::new(&env, &registry)
            .release_many(&env.current_contract_address(), &page))
    }

    /// The recorded allocation ledger, if `set_allocation` has run.
    ///
    /// No auth required — read-only view, callable by anyone.
    pub fn get_allocation(env: Env) -> Result<Vec<AllocationMember>, Error> {
        let _ = Self::load(&env)?; // NotInitialized if the commitment itself doesn't exist
        env.storage()
            .persistent()
            .get(&DataKey::Allocation)
            .ok_or(Error::AllocationNotSet)
    }

    /// Extends the delivery window by mutual consent while the commitment is
    /// still pre-delivery and the original deadline has not passed. The
    /// deadline is monotonic: a consent call can only add time, never revoke
    /// time that was already promised to the cooperative.
    pub fn extend_delivery_deadline(env: Env, new_deadline: u64) -> Result<(), Error> {
        let mut c = Self::load(&env)?;
        Self::can_extend_delivery_deadline(&c, env.ledger().timestamp(), new_deadline)?;
        Self::require_once_each(&[&c.buyer, &c.cooperative]);
        c.delivery_deadline = new_deadline;
        Self::save(&env, &c);
        Ok(())
    }

    /// Draft -> Locked. Pulls the buyer's **deposit** into the contract —
    /// `advance1_bps + advance2_bps` of `total_amount`, not the full
    /// amount. See module docs for why this changed from earlier versions
    /// of this contract, which escrowed everything here.
    ///
    /// Requires buyer auth.
    ///
    /// **Refused once `delivery_deadline` has strictly passed (#277)**: the
    /// delivery window counts from `initialize`, not from this call (see
    /// `Commitment::delivery_deadline` for why), so locking after it would
    /// buy the buyer a same-second `reclaim_on_nondelivery` and a free
    /// `Forfeited` against a cooperative that never had time to deliver.
    /// The deadline second itself is still in time — `now > delivery_deadline`
    /// is the only rejection (`RemainderWindowPassed`/`ClaimWindowPassed`
    /// use the same inclusive cut-off), so
    /// `lock_exactly_at_the_delivery_deadline_still_succeeds` pins the
    /// boundary from both sides. Rejecting here is the guard half of the
    /// fix; the alternative considered and not taken was re-anchoring
    /// `delivery_deadline` to `max(delivery_deadline, lock time + window)`,
    /// which would have let a buyer extend the cooperative's deadline
    /// unilaterally.
    ///
    /// No prior SEP-41 `approve()` needed — verified live against real
    /// testnet, not assumed. Soroban's single-transaction nested-
    /// authorization model means the buyer's signature on the top-level
    /// `lock` invocation already covers the nested `token::Client::transfer`
    /// call's own `require_auth()` below; this differs from the classic
    /// ERC-20-style approve/transferFrom pattern a reader coming from EVM
    /// might expect. (An earlier version of this comment claimed approve
    /// was required — that was never checked against real behavior; this
    /// replaces it with what was actually verified.)
    ///
    /// **Auth**: buyer (`buyer.require_auth()`).
    /// **Precondition**: commitment must be in `Draft`.
    /// **State changes**: transitions to `Locked`; transfers `advance1_bps + advance2_bps`
    /// of `total_amount` from buyer into the contract. If `set_cover` attached a
    /// parametric cover, also puts it in force, which transfers the premium from
    /// the buyer to the cover contract; the lock fails if that does.
    ///
    /// # Errors
    ///
    /// - [`Error::NotInitialized`] — `initialize` has not run yet.
    /// - [`Error::InvalidState`] — commitment is not in `Draft`.
    /// - [`Error::CoverNotActivated`] — the attached cover refused to come into force.
    pub fn lock(env: Env) -> Result<(), Error> {
        let mut c = Self::load(&env)?;
        Self::can_lock(&env, &c, env.ledger().timestamp())?;
        c.buyer.require_auth();

        // Snapshot the price-index base at lock time (#455). A stale or
        // missing quote leaves the base unset, so settlement falls back to
        // the fixed price instead of refusing to lock.
        if let Some(pc) = env
            .storage()
            .instance()
            .get::<_, PriceIndexConfig>(&DataKey::PriceIndexConfig)
        {
            if let Ok(rate) = Self::read_sep40_rate(
                &env,
                &pc.oracle_contract,
                &ReflectorAsset::Other(pc.price_asset.clone()),
                pc.max_age_secs,
            ) {
                env.storage()
                    .instance()
                    .set(&DataKey::PriceIndexBase, &rate.price);
            }
        }

        let deposit = Self::deposit_amount(&c);

        // State is updated and saved *before* the external transfer
        // (checks-effects-interactions), so the effect is committed even
        // if the transfer itself later fails: Soroban then rolls the whole
        // invocation back, including this save, so an `Err` still leaves
        // nothing behind.
        //
        // Two layers defend a mid-transfer re-entry, and `tests/reentrancy.rs`
        // pins which one actually applies. On soroban-env-host 29.0.1 the
        // host rejects any call back into a contract already on the call
        // stack ("Contract re-entry is not allowed") *before* this
        // contract's frame runs, so a hostile token's callback is stopped at
        // the host — the saved `Locked` status is never even read. The
        // ordering is retained as defence in depth: if a future host or a
        // different token standard ever allowed that callback through, the
        // re-entrant call would see `Locked` already and be rejected by the
        // guard above instead of pulling the deposit a second time. The
        // standard SAC/native token used here has no callback hook at all;
        // this remains hardening against a future token type, not a response
        // to a demonstrated exploit against the current one.
        Self::set_status(&env, &mut c, Status::Locked);
        Self::save(&env, &c);

        if deposit > 0 {
            token::Client::new(&env, &c.token).transfer(
                &c.buyer,
                env.current_contract_address(),
                &deposit,
            );
        }
        if let Some(cover) = Self::attached_cover(&env) {
            if CoverClient::new(&env, &cover)
                .try_activate(&c.buyer)
                .is_err()
            {
                return Err(Error::CoverNotActivated);
            }
        }
        // #429: supply the part of the deposit not needed before the next
        // tranche. Tranche 1 can be released the moment `lock` returns, so it
        // stays liquid; the rest — capped at `max_utilisation_bps` — earns
        // yield until a claim, reclaim or terminal path pulls it back.
        if let Some(cfg) = Self::yield_config(&env) {
            let tranche1 = Self::bps_amount(c.total_amount, c.advance1_bps);
            let idle = (deposit - tranche1).min(Self::bps_amount(deposit, cfg.max_utilisation_bps));
            if idle > 0 {
                let mut ys = Self::load_yield(&env);
                Self::pool_supply(&env, &c, &cfg, &mut ys, idle);
                Self::save_yield(&env, &ys);
            }
        }
        Ok(())
    }

    /// Draft -> Cancelled. Permissionless expiry path that closes an unlocked
    /// `Draft` commitment strictly after `draft_deadline` (#454).
    ///
    /// No auth required — permissionless: no funds were ever escrowed in
    /// `Draft`, and the outcome depends solely on whether `draft_deadline` has
    /// strictly passed (`now > draft_deadline`). At `now == draft_deadline`,
    /// this refuses with `DraftNotExpired` while `lock` remains legal.
    ///
    /// If the cooperative previously recorded a pre-lock allocation ledger via
    /// `set_allocation`, this removes `DataKey::Allocation` from persistent
    /// storage so no abandoned allocation reservation lingers on-chain.
    /// Emits `StatusChanged` (`Draft -> Cancelled`) and `DraftExpired`.
    ///
    /// # Errors
    ///
    /// - [`Error::NotInitialized`] — `initialize` has not run yet.
    /// - [`Error::InvalidState`] — commitment is not in `Draft`.
    /// - [`Error::DraftExpiryNotSet`] — initialized with `draft_expiry_secs == 0`.
    /// - [`Error::DraftNotExpired`] — `now <= draft_deadline`.
    pub fn expire_draft(env: Env) -> Result<(), Error> {
        let mut c = Self::load(&env)?;
        Self::can_expire_draft(&c, env.ledger().timestamp())?;

        let allocation_released = env.storage().persistent().has(&DataKey::Allocation);
        if allocation_released {
            env.storage().persistent().remove(&DataKey::Allocation);
        }

        let draft_deadline = c.draft_deadline;
        Self::set_status(&env, &mut c, Status::Cancelled);
        Self::save(&env, &c);
        DraftExpired {
            draft_deadline,
            allocation_released,
        }
        .publish(&env);
        Ok(())
    }

    // The cover is a separate contract (`contracts/cover`) that holds its
    // own money under its own terms. Once one is attached, `lock` puts it in
    // force in the same transaction or fails, so neither party can end up in
    // a locked deal without the cover both agreed to. Nothing else in this
    // contract reads it: no payout, deadline or status depends on a cover.
    //
    // This contract does not inspect the cover's terms. Both parties sign
    // its address, so each must check what is deployed there first.
    /// Attaches a parametric cover to this commitment, replaces it, or
    /// detaches it with `None` (#435).
    ///
    /// **Auth**: buyer and cooperative, deduplicated.
    /// **Precondition**: commitment must be in `Draft`.
    /// **State changes**: records the address. Emits [`CoverSet`]. No funds move.
    ///
    /// # Errors
    ///
    /// - [`Error::NotInitialized`] — `initialize` has not run yet.
    /// - [`Error::InvalidState`] — commitment is not in `Draft`.
    pub fn set_cover(env: Env, cover: Option<Address>) -> Result<(), Error> {
        let c = Self::load(&env)?;
        Self::can_set_cover(&c)?;
        Self::require_once_each(&[&c.buyer, &c.cooperative]);
        let storage = env.storage().instance();
        match &cover {
            Some(address) => storage.set(&DataKey::Cover, address),
            None => storage.remove(&DataKey::Cover),
        }
        CoverSet { cover }.publish(&env);
        Ok(())
    }

    /// No auth required — read-only view: the attached parametric cover, if any.
    pub fn get_cover(env: Env) -> Option<Address> {
        Self::attached_cover(&env)
    }

    /// Locked -> Advance1Released. Opens tranche 1's claim window — does
    /// **not** move funds. The cooperative claims via `claim_advance_1`,
    /// or the buyer reclaims via `reclaim_advance_1` after the window
    /// passes unclaimed.
    ///
    /// Deliberately not auth-gated: it starts a clock, it doesn't move
    /// money or grant anyone anything they weren't already entitled to
    /// under the agreed terms.
    ///
    /// Security-reviewed on the record (#2): that reasoning holds under
    /// adversarial timing — a third party can pick the instant the window
    /// opens but gains nothing by it (no funds move, the deadline is
    /// written exactly once so the clock can never be restarted or
    /// extended, the lapse beneficiary stays the buyer, and the
    /// cooperative always gets the full `claim_window_secs` from whenever
    /// the window opened). The full reader audit and the pinned scenarios
    /// live in `docs/permissionless-release-review.md` and
    /// `contracts/escrow/tests/permissionless_release_review.rs`.
    /// Auth-gating would add a timing veto the non-custodial design
    /// deliberately gives nobody (PRD §4.5) while adding a liveness
    /// dependency, not safety.
    ///
    /// **What it changes**: advances status to `Advance1Released`, sets
    /// `Commitment::advance1_deadline` to `now + claim_window_secs`. No
    /// token transfers.
    ///
    /// # Errors
    ///
    /// - `NotInitialized` — `initialize` has not run yet.
    /// - `InvalidState` — status is not `Locked`.
    pub fn release_advance_1(env: Env) -> Result<(), Error> {
        Self::open_tranche(&env, Tranche::One)
    }

    /// Cooperative claims tranche 1, if within the window. Requires
    /// cooperative auth.
    ///
    /// Boundary (#111): "within" is inclusive of the deadline instant —
    /// `claim_tranche` rejects only when `timestamp > advance1_deadline`, so
    /// `advance1_deadline` itself is still claimable, and it is the last
    /// instant that is. Pinned by `tests/deadline_boundary.rs`.
    ///
    /// **What it changes**: sets `Commitment::advance1_claimed = true`,
    /// transfers `advance1_bps * total_amount / 10_000` from escrow to
    /// the cooperative. Status does not change.
    ///
    /// # Errors
    ///
    /// - `NotInitialized` — `initialize` has not run yet.
    /// - `NotYetOpened` — `release_advance_1` has not been called; the
    ///   window has never opened (`advance1_deadline == 0`).
    /// - `AlreadyClaimed` — tranche 1 has already been claimed.
    /// - `AlreadyExpired` — tranche 1 has already been reclaimed by the buyer.
    /// - `ClaimWindowPassed` — `now > advance1_deadline`; the window has closed.
    pub fn claim_advance_1(env: Env) -> Result<(), Error> {
        Self::claim_tranche_by_index(&env, 1)
    }

    /// Claims every currently open, unclaimed tranche in one call (#457).
    /// Requires cooperative auth — once, for the whole batch.
    ///
    /// Reuses `claim_tranche`'s own guards for each tranche: a tranche that
    /// was never opened is skipped, an already claimed/expired tranche is
    /// skipped, and a tranche whose claim window has passed fails the whole
    /// call (`ClaimWindowPassed`) — atomic by Soroban transaction revert.
    /// Returns `NotYetOpened` if neither tranche was ever opened, and
    /// `AlreadyClaimed` if every opened tranche was already resolved.
    ///
    /// # Errors
    ///
    /// - `NotInitialized` — `initialize` has not run yet.
    /// - `InvalidState` — the commitment is Cancelled, Forfeited or Defaulted.
    /// - `NotYetOpened` — neither tranche window has ever opened.
    /// - `AlreadyClaimed` — every opened tranche is already claimed or expired.
    /// - `AlreadyExpired`, `ClaimWindowPassed` — per-tranche guard from
    ///   `claim_advance_1`/`claim_advance_2`, aborting the whole batch.
    pub fn claim_all_open_tranches(env: Env) -> Result<(), Error> {
        let mut c = Self::load(&env)?;
        Self::ensure_claim_status(&c)?;
        c.cooperative.require_auth();

        let mut any_opened = false;
        let mut claimed_any = false;
        for t in [Tranche::One, Tranche::Two] {
            let (deadline, claimed, expired) = match t {
                Tranche::One => (c.advance1_deadline, c.advance1_claimed, c.advance1_expired),
                Tranche::Two => (c.advance2_deadline, c.advance2_claimed, c.advance2_expired),
            };
            if deadline == 0 {
                continue;
            }
            any_opened = true;
            if claimed || expired {
                continue;
            }
            Self::claim_tranche_inner(&env, &mut c, t)?;
            claimed_any = true;
        }

        if !any_opened {
            return Err(Error::NotYetOpened);
        }
        if !claimed_any {
            return Err(Error::AlreadyClaimed);
        }
        Ok(())
    }

    /// Buyer reclaims tranche 1, if the window has passed unclaimed.
    /// Requires buyer auth.
    ///
    /// Boundary (#111): the exact complement of `claim_advance_1` —
    /// `reclaim_tranche` rejects while `timestamp <= advance1_deadline`, so
    /// the deadline instant belongs to the cooperative's claim and the buyer's
    /// reclaim first becomes possible at `advance1_deadline + 1`. No timestamp
    /// ever admits both, and none admits neither.
    ///
    /// **What it changes**: sets `Commitment::advance1_expired = true`,
    /// transfers `advance1_bps * total_amount / 10_000` from escrow back to
    /// the buyer. Status does not change.
    ///
    /// # Errors
    ///
    /// - `NotInitialized` — `initialize` has not run yet.
    /// - `NotYetOpened` — `release_advance_1` has not been called.
    /// - `AlreadyClaimed` — tranche 1 has already been claimed by the cooperative.
    /// - `AlreadyExpired` — `reclaim_advance_1` has already been called.
    /// - `ClaimWindowNotPassed` — `now <= advance1_deadline`; the cooperative's
    ///   claim window is still open.
    pub fn reclaim_advance_1(env: Env) -> Result<(), Error> {
        Self::reclaim_tranche_by_index(&env, 1)
    }

    /// Advance1Released -> CheckpointPassed. Requires the warehouse
    /// operator's attestation — this is a judgment call, not a mechanical
    /// state advance, so unlike opening an advance tranche it *is*
    /// auth-gated. Independent of whether tranche 1 has actually been
    /// claimed yet — crop progress doesn't wait on paperwork.
    ///
    /// **Auth**: warehouse operator (`warehouse_operator.require_auth()`).
    /// **Precondition**: commitment must be in `Advance1Released`.
    /// **State changes**: transitions to `CheckpointPassed`.
    ///
    /// # Errors
    ///
    /// - [`Error::NotInitialized`] — `initialize` has not run yet.
    /// - [`Error::InvalidState`] — commitment is not in `Advance1Released`.
    pub fn mark_checkpoint(env: Env) -> Result<(), Error> {
        let mut c = Self::load(&env)?;
        Self::can_mark_checkpoint(&c)?;
        c.warehouse_operator.require_auth();
        Self::set_status(&env, &mut c, Status::CheckpointPassed);
        Self::save(&env, &c);
        Ok(())
    }

    /// CheckpointPassed -> Advance2Released. Same mechanics as
    /// `release_advance_1`, for tranche 2. Permissionless like
    /// `release_advance_1` — deliberately not auth-gated, it only starts
    /// a clock. The #2 security review covers both calls together (they
    /// share `open_tranche`); see `release_advance_1`'s doc comment and
    /// `docs/permissionless-release-review.md`. Note that tranche 2's
    /// clock additionally cannot be pulled early at all: reaching
    /// `CheckpointPassed` requires the warehouse operator's auth-gated
    /// `mark_checkpoint` first.
    ///
    /// **What it changes**: advances status to `Advance2Released`, sets
    /// `Commitment::advance2_deadline` to `now + claim_window_secs`. No
    /// token transfers.
    ///
    /// # Errors
    ///
    /// - `NotInitialized` — `initialize` has not run yet.
    /// - `InvalidState` — status is not `CheckpointPassed`.
    pub fn release_advance_2(env: Env) -> Result<(), Error> {
        Self::open_tranche(&env, Tranche::Two)
    }

    /// Cooperative claims tranche 2, if within the window. Requires
    /// cooperative auth — same mechanics as `claim_advance_1`, including its
    /// inclusive `advance2_deadline` boundary (#111).
    ///
    /// **What it changes**: sets `Commitment::advance2_claimed = true`,
    /// transfers `advance2_bps * total_amount / 10_000` from escrow to the
    /// cooperative. Status does not change.
    ///
    /// # Errors
    ///
    /// - `NotInitialized` — `initialize` has not run yet.
    /// - `NotYetOpened` — `release_advance_2` has not been called.
    /// - `AlreadyClaimed` — tranche 2 has already been claimed.
    /// - `AlreadyExpired` — tranche 2 has already been reclaimed by the buyer.
    /// - `ClaimWindowPassed` — `now > advance2_deadline`; the window has closed.
    pub fn claim_advance_2(env: Env) -> Result<(), Error> {
        Self::claim_tranche_by_index(&env, 2)
    }

    /// Buyer reclaims tranche 2, if the window has passed unclaimed.
    /// Requires buyer auth — same mechanics as `reclaim_advance_1`, including
    /// the exclusive `advance2_deadline` boundary (#111).
    ///
    /// **What it changes**: sets `Commitment::advance2_expired = true`,
    /// transfers `advance2_bps * total_amount / 10_000` from escrow back to
    /// the buyer. Status does not change.
    ///
    /// # Errors
    ///
    /// - `NotInitialized` — `initialize` has not run yet.
    /// - `NotYetOpened` — `release_advance_2` has not been called.
    /// - `AlreadyClaimed` — tranche 2 has already been claimed by the cooperative.
    /// - `AlreadyExpired` — `reclaim_advance_2` has already been called.
    /// - `ClaimWindowNotPassed` — `now <= advance2_deadline`; the cooperative's
    ///   claim window is still open.
    pub fn reclaim_advance_2(env: Env) -> Result<(), Error> {
        Self::reclaim_tranche_by_index(&env, 2)
    }

    /// Adds a consented mid-season advance tranche and funds it in the same
    /// call (#440). The buyer and the cooperative must both authorize the
    /// addition; the buyer's tokens move into escrow immediately and the new
    /// tranche's claim window opens for `claim_window_secs` starting now.
    ///
    /// **Auth**: `require_once_each` of buyer + cooperative — both parties
    /// must consent to the extra advance and the buyer pays for it.
    /// **Precondition**: commitment is active with funds at stake and not yet
    /// delivered (`Locked` through `ReadyForDelivery`), and fewer than
    /// [`MAX_TRANCHES`] tranches exist.
    /// **State changes**: appends a tranche at index `3, 4, ...`, records
    /// its deadline as `now + claim_window_secs`, transfers
    /// `bps * total_amount / 10_000` from the buyer to the contract, and
    /// leaves `status` unchanged. Returns the new 1-based tranche index.
    ///
    /// # Errors
    ///
    /// - [`Error::NotInitialized`] — `initialize` has not run yet.
    /// - [`Error::InvalidState`] — status is not `Locked` through `ReadyForDelivery`.
    /// - [`Error::TrancheCapReached`] — the commitment already has [`MAX_TRANCHES`] tranches.
    /// - [`Error::InvalidBps`] — `bps` is zero or the total advance bps would exceed 10_000.
    /// - [`Error::InvalidWindow`] — `claim_window_secs` is zero.
    pub fn add_tranche(env: Env, bps: u32, claim_window_secs: u64) -> Result<u32, Error> {
        let mut c = Self::load(&env)?;
        let mut extra = Self::load_extra_tranches(&env);
        Self::require_status(&c, Method::AddTranche)?;
        if Self::total_tranche_count(&extra) >= MAX_TRANCHES {
            return Err(Error::TrancheCapReached);
        }
        if bps == 0 || u64::from(Self::total_advance_bps(&c, &extra)) + u64::from(bps) > 10_000 {
            return Err(Error::InvalidBps);
        }
        if claim_window_secs == 0 {
            return Err(Error::InvalidWindow);
        }
        Self::require_once_each(&[&c.buyer, &c.cooperative]);

        let deadline = env.ledger().timestamp() + claim_window_secs;
        let amount = Self::bps_amount(c.total_amount, bps);
        let tranche_no = Self::total_tranche_count(&extra) + 1;

        // Effects before interaction — see `lock`'s comment for why.
        extra.push_back(ExtraTranche {
            bps,
            deadline,
            claimed: false,
            expired: false,
        });
        Self::save_extra_tranches(&env, &extra);
        if amount > 0 {
            token::Client::new(&env, &c.token).transfer(
                &c.buyer,
                env.current_contract_address(),
                &amount,
            );
        }
        TrancheAdded {
            tranche: tranche_no,
            bps,
            amount,
            deadline,
        }
        .publish(&env);
        Ok(tranche_no)
    }

    /// Cooperative claims any advance tranche by its 1-based index: 1 and 2
    /// are the fixed tranches, 3+ are consented tranches added by
    /// `add_tranche`. Requires cooperative auth. The deadline boundary is
    /// inclusive for every tranche.
    ///
    /// # Errors
    ///
    /// - [`Error::NotInitialized`] — `initialize` has not run yet.
    /// - [`Error::InvalidTranche`] — no tranche exists at `tranche`.
    /// - [`Error::NotYetOpened`] — a fixed tranche has not been released yet.
    /// - [`Error::AlreadyClaimed`] — this tranche was already claimed.
    /// - [`Error::AlreadyExpired`] — this tranche was already reclaimed.
    /// - [`Error::ClaimWindowPassed`] — `now > deadline`.
    pub fn claim_advance(env: Env, tranche: u32) -> Result<(), Error> {
        Self::claim_tranche_by_index(&env, tranche)
    }

    /// Buyer reclaims any advance tranche by its 1-based index after its
    /// claim window has passed unclaimed. Requires buyer auth. The boundary
    /// is exclusive: reclaim starts strictly after the deadline.
    ///
    /// # Errors
    ///
    /// - [`Error::NotInitialized`] — `initialize` has not run yet.
    /// - [`Error::InvalidTranche`] — no tranche exists at `tranche`.
    /// - [`Error::NotYetOpened`] — a fixed tranche has not been released yet.
    /// - [`Error::AlreadyClaimed`] — this tranche was already claimed.
    /// - [`Error::AlreadyExpired`] — this tranche was already reclaimed.
    /// - [`Error::ClaimWindowNotPassed`] — `now <= deadline`.
    pub fn reclaim_advance(env: Env, tranche: u32) -> Result<(), Error> {
        Self::reclaim_tranche_by_index(&env, tranche)
    }

    /// Advance2Released -> ReadyForDelivery. The cooperative signaling
    /// "setting out for delivery" — opens the remainder-payment window
    /// (`remainder_window_secs` from now). Auth-gated, unlike
    /// `release_advance_*`: this one has real stakes for the buyer (it
    /// starts the clock that can end in `Defaulted`), so it shouldn't be
    /// triggerable by just anyone.
    ///
    /// **A zero remainder is funded here, not by a token transfer (#275).**
    /// `lock` escrows `advance1_bps + advance2_bps` of `total_amount` and
    /// `fund_remainder` escrows the rest; when an advance split sums to
    /// exactly 10 000 bps the deposit *is* `total_amount`, so there is no
    /// remainder to send. Requiring `fund_remainder` anyway would let a
    /// fully-prepaid buyer be marked `Defaulted` — and lose the whole
    /// deposit to the cooperative — by not making a call that moves zero
    /// tokens before `remainder_deadline`. So when the remainder is zero,
    /// this call sets `remainder_funded` itself, which keeps
    /// `expire_remainder_window`'s buyer-default (`RemainderAlreadyFunded`)
    /// and `confirm_delivery`'s gate (`RemainderNotFunded`) meaningful: the
    /// first is unreachable, the second already satisfied. No
    /// `RemainderFunded` event is emitted for it, because no funds were
    /// funded — the state is observable in `get_commitment`.
    pub fn ready_for_delivery(env: Env) -> Result<(), Error> {
        let mut c = Self::load(&env)?;
        let extra = Self::load_extra_tranches(&env);
        Self::can_ready_for_delivery(&c)?;
        c.cooperative.require_auth();
        c.remainder_deadline = env.ledger().timestamp() + c.remainder_window_secs;
        // #275: nothing left to escrow, so nothing to default on.
        if Self::remainder_amount_with(&c, &extra) == 0 {
            c.remainder_funded = true;
        }
        Self::set_status(&env, &mut c, Status::ReadyForDelivery);
        Self::save(&env, &c);
        Ok(())
    }

    /// Buyer escrows `total_amount - deposit` — the second half of
    /// two-phase funding. Must happen within the window
    /// `ready_for_delivery` opened, or it's a default (see
    /// `expire_remainder_window`). Requires buyer auth — this is new
    /// money the buyer specifically owes.
    ///
    /// The window's end is **inclusive of `remainder_deadline` itself**:
    /// `now > remainder_deadline` is the only rejection, so a payment
    /// landing in the deadline second still counts.
    /// `expire_remainder_window` needs strictly more than the deadline,
    /// which is what keeps the boundary from being ambiguous — the two
    /// calls are never both legal at the same timestamp.
    ///
    /// **A zero remainder is already funded (#275)**: when
    /// `advance1_bps + advance2_bps == 10_000`, `lock` has escrowed the
    /// whole `total_amount`, `ready_for_delivery` marked the remainder
    /// funded on the buyer's behalf, and this call refuses with
    /// `RemainderAlreadyFunded` instead of transferring zero tokens. The
    /// deal can go straight to `confirm_delivery` — no no-op call is
    /// required, and none can be held against the buyer.
    pub fn fund_remainder(env: Env) -> Result<(), Error> {
        let mut c = Self::load(&env)?;
        let extra = Self::load_extra_tranches(&env);
        Self::can_fund_remainder(&c, env.ledger().timestamp())?;
        c.buyer.require_auth();

        let remainder = Self::remainder_amount_with(&c, &extra);

        // Effects before interaction — see `lock`'s comment for why.
        c.remainder_funded = true;
        Self::save(&env, &c);

        if remainder > 0 {
            token::Client::new(&env, &c.token).transfer(
                &c.buyer,
                env.current_contract_address(),
                &remainder,
            );
        }
        RemainderFunded {
            from: c.buyer.clone(),
            amount: remainder,
        }
        .publish(&env);
        Ok(())
    }

    /// The buyer-default path: `remainder_deadline` has *strictly* passed
    /// (`now > remainder_deadline`) with the remainder never funded — in
    /// the deadline second itself this refuses with
    /// `RemainderWindowNotPassed`, so the buyer's own funding window is
    /// never cut short by a second. Sweeps whatever's currently escrowed
    /// (the deposit, or whatever of it the cooperative hasn't already
    /// claimed) to the cooperative and sets `Defaulted` — uncontested by
    /// construction, so unlike `cancel`/`reassign_buyer` this needs no
    /// consent from anyone.
    ///
    /// Permissionless, deliberately: the outcome (sweep to cooperative)
    /// doesn't depend on who calls it, only on whether the deadline has
    /// passed, the same reasoning `reclaim_tranche` would use if it
    /// weren't already scoped to benefit the buyer specifically. Anyone —
    /// including an off-chain watcher — can trigger it once the fact of
    /// the matter (deadline passed, unfunded) is true.
    ///
    /// **Unreachable for a fully-prepaid commitment (#275)**: when the
    /// advance bps sum to 10 000 there is no remainder, `ready_for_delivery`
    /// marks it funded, and this call refuses with
    /// `RemainderAlreadyFunded` — the buyer can never be defaulted for not
    /// sending zero tokens.
    pub fn expire_remainder_window(env: Env) -> Result<(), Error> {
        Self::do_expire_remainder_window(&env, None)
    }

    /// Permissionless buyer-default expiry with optional caller bounty (#453).
    ///
    /// Same guard and terminal transition (`ReadyForDelivery -> Defaulted`) as
    /// [`Self::expire_remainder_window`], plus pays `caller_bounty_bps` of the
    /// swept escrow balance to `caller` when `caller_bounty_bps > 0` (capped at
    /// `MAX_CALLER_BOUNTY_BPS`). When `caller_bounty_bps == 0`, zero bounty is
    /// paid and 100% of the balance goes to the cooperative — identical to
    /// `expire_remainder_window`.
    ///
    /// Permissionless — no auth required. The exact-boundary guard
    /// (`now > remainder_deadline`) ensures a keeper can never trigger a sweep
    /// before the buyer's inclusive funding window closes.
    ///
    /// # Errors
    ///
    /// - [`Error::NotInitialized`] — `initialize` has not run yet.
    /// - [`Error::InvalidState`] — commitment is not in `ReadyForDelivery`.
    /// - [`Error::RemainderAlreadyFunded`] — remainder was already funded.
    /// - [`Error::RemainderWindowNotPassed`] — `now <= remainder_deadline`.
    /// - [`Error::InvalidBountyRecipient`] — `caller` is this escrow contract itself.
    pub fn expire_remainder_with_bounty(env: Env, caller: Address) -> Result<(), Error> {
        Self::do_expire_remainder_window(&env, Some(caller))
    }

    /// The seller-non-delivery path: `delivery_deadline` has *strictly*
    /// passed (`now > delivery_deadline`; the deadline second itself still
    /// refuses with `DeliveryDeadlineNotPassed`) without `confirm_delivery`
    /// ever having run. Returns whatever's currently escrowed to the buyer
    /// and sets `Forfeited`.
    ///
    /// Buyer-gated, not permissionless — unlike `expire_remainder_window`,
    /// the beneficiary here is a specific party (the buyer) reclaiming
    /// what's rightfully theirs, the same reasoning `reclaim_tranche` uses.
    ///
    /// Not reachable from `Draft`: nothing's ever been escrowed at that
    /// point, so there's nothing to reclaim and no real event has
    /// occurred worth recording as a forfeiture. Since `lock` refuses once
    /// `delivery_deadline` has passed (#277), there is also no way to reach
    /// `Locked` with the delivery window already closed, so this sweep can
    /// only ever fire against a window the cooperative actually had.
    pub fn reclaim_on_nondelivery(env: Env) -> Result<(), Error> {
        let mut c = Self::load(&env)?;
        Self::can_reclaim_on_nondelivery(&c, env.ledger().timestamp())?;
        c.buyer.require_auth();

        // Effects before interaction — see `lock`'s comment for why.
        Self::set_status(&env, &mut c, Status::Forfeited);
        Self::save(&env, &c);

        let balance = Self::escrow_principal(&env, &c);
        Self::disburse(
            &env,
            &c,
            soroban_sdk::vec![
                &env,
                Self::leg(
                    PayoutParty::Buyer,
                    &c.buyer,
                    balance,
                    symbol_short!("forfeit")
                ),
            ],
        );
        Ok(())
    }

    /// Permissionless fallback that forfeits the escrowed funds to the buyer
    /// when the cooperative never called `reclaim_on_nondelivery` and the
    /// buyer's key is lost or inaccessible. Callable by anyone after
    /// `delivery_deadline + remainder_window_secs` (the grace period).
    /// Without this hatch, a lost buyer key would lock funds forever.
    pub fn expire_delivery_window(env: Env) -> Result<(), Error> {
        Self::do_expire_delivery_window(&env, None)
    }

    /// Permissionless forfeiture fallback with optional caller bounty (#453).
    ///
    /// Same guard (`now > delivery_deadline + remainder_window_secs`) and
    /// terminal transition (`Forfeited`) as [`Self::expire_delivery_window`],
    /// plus pays `caller_bounty_bps` of the swept balance to `caller` when
    /// configured. Because the grace window gives the buyer a full
    /// `remainder_window_secs` to call `reclaim_on_nondelivery` without paying
    /// a bounty, keepers cannot front-run an active buyer.
    ///
    /// Permissionless — no auth required.
    ///
    /// # Errors
    ///
    /// - [`Error::NotInitialized`] — `initialize` has not run yet.
    /// - [`Error::InvalidState`] — commitment is not in `Locked`..=`ReadyForDelivery`.
    /// - [`Error::DeliveryGraceWindowNotPassed`] — `now <= delivery_deadline + remainder_window_secs`.
    /// - [`Error::InvalidBountyRecipient`] — `caller` is this escrow contract itself.
    pub fn expire_delivery_with_bounty(env: Env, caller: Address) -> Result<(), Error> {
        Self::do_expire_delivery_window(&env, Some(caller))
    }

    /// ReadyForDelivery -> Delivered. Warehouse-operator-attested, same
    /// reasoning as `mark_checkpoint`. Requires the remainder to already
    /// be funded — delivery shouldn't be confirmable while the buyer
    /// still owes money on the deal.
    ///
    /// Applies the PRD §7 shortfall/grade adjustment schedule: `delivered_quantity`
    /// is compared against `contracted_quantity` (proportional, capped at
    /// 100% — over-delivery isn't paid extra in v1, matching "excess
    /// otherwise released to cooperative" off-chain), `grade_index` selects
    /// an entry from the pre-agreed `grade_price_bps` table, and the two
    /// multiply together into `settlement_bps`, which `settle` pays out
    /// against. The warehouse operator's attestation is authoritative here
    /// — a grade or quantity dispute is the operator's own appeals
    /// process, not a HarvestLock dispute (PRD's edge-case table).
    ///
    /// **Storage access pattern**:
    /// Reads the `Commitment` struct exactly once from instance storage upon
    /// entry via `Self::load`. All validation checks, shortfall scaling, and
    /// `settlement_bps` multiplier calculations execute strictly in memory.
    /// Writes the updated `Commitment` struct exactly once to instance storage
    /// via `Self::save` upon state transition to `Status::Delivered`. No
    /// redundant reads or writes occur across the quantity/grade calculation
    /// or final state-write.
    ///
    /// # Panics
    ///
    /// The checked conversions panic if either derived basis-point value
    /// exceeds `u32`; validated quantity and grade bounds keep both values
    /// within 10,000.
    ///
    /// **Auth**: warehouse operator (`warehouse_operator.require_auth()`).
    /// **Precondition**: commitment must be in `ReadyForDelivery` and remainder already funded.
    /// **State changes**: transitions to `Delivered`; records `delivered_quantity`, `grade_index`,
    /// and `settlement_bps` for use by `settle`.
    ///
    /// # Errors
    ///
    /// - [`Error::NotInitialized`] — `initialize` has not run yet.
    /// - [`Error::InvalidState`] — commitment is not in `ReadyForDelivery`.
    /// - [`Error::RemainderNotFunded`] — buyer has not yet funded the remainder.
    /// - [`Error::InvalidGradeIndex`] — `grade_index` is out of bounds for `grade_price_bps`.
    pub fn confirm_delivery(
        env: Env,
        delivered_quantity: u32,
        grade_index: u32,
    ) -> Result<(), Error> {
        Self::confirm_delivery_impl(&env, delivered_quantity, grade_index, None)
    }

    /// Warehouse operator attests delivery and commits quality evidence with
    /// it (#411).
    ///
    /// Identical to [`Self::confirm_delivery`] — same auth, preconditions,
    /// deadline, settlement math and state changes — plus `evidence`: the
    /// moisture reading, the aflatoxin result and the hash of the supporting
    /// documents. The evidence is stored once, returned in
    /// `get_commitment_view`'s `delivery.evidence`, and carried in the
    /// `DeliveryConfirmed` event, so a later grade dispute argues over facts
    /// already on record.
    ///
    /// The evidence is checked before `require_auth`, like `grade_index`, so
    /// an out-of-bounds reading fails without spending the operator's
    /// signature.
    ///
    /// **Auth**: warehouse operator (`warehouse_operator.require_auth()`).
    /// **Precondition**: commitment must be in `ReadyForDelivery` and remainder already funded.
    /// **State changes**: transitions to `Delivered`; records `delivered_quantity`, `grade_index`,
    /// `settlement_bps` and the evidence.
    ///
    /// # Errors
    ///
    /// - [`Error::NotInitialized`] — `initialize` has not run yet.
    /// - [`Error::InvalidState`] — commitment is not in `ReadyForDelivery`.
    /// - [`Error::RemainderNotFunded`] — buyer has not yet funded the remainder.
    /// - [`Error::DeliveryDeadlinePassed`] — `delivery_deadline` has strictly passed.
    /// - [`Error::InvalidGradeIndex`] — `grade_index` is out of bounds for `grade_price_bps`.
    /// - [`Error::InvalidDeliveryEvidence`] — `moisture_bp` over 10_000,
    ///   `aflatoxin_ppb` over 1_000_000_000, or an all-zero `evidence_hash`.
    pub fn confirm_delivery_with_evidence(
        env: Env,
        delivered_quantity: u32,
        grade_index: u32,
        evidence: DeliveryEvidence,
    ) -> Result<(), Error> {
        Self::confirm_delivery_impl(&env, delivered_quantity, grade_index, Some(evidence))
    }

    /// Shared body of `confirm_delivery` and `confirm_delivery_with_evidence`.
    fn confirm_delivery_impl(
        env: &Env,
        delivered_quantity: u32,
        grade_index: u32,
        evidence: Option<DeliveryEvidence>,
    ) -> Result<(), Error> {
        let env = env.clone();
        let mut c = Self::load(&env)?;
        Self::can_confirm_delivery(&c)?;
        // Deadline guard: the operator's attestation window ends at
        // `delivery_deadline`; strictly after it only `reclaim_on_nondelivery`
        // is legal. The deadline second itself still belongs to the operator.
        if env.ledger().timestamp() > c.delivery_deadline {
            return Err(Error::DeliveryDeadlinePassed);
        }
        let Some(grade_bps) = c.grade_price_bps.get(grade_index) else {
            return Err(Error::InvalidGradeIndex);
        };
        if let Some(e) = &evidence {
            e.validate()?;
        }
        c.warehouse_operator.require_auth();

        let quantity_bps = u32::try_from(
            i128::from(delivered_quantity.min(c.contracted_quantity)) * 10_000
                / i128::from(c.contracted_quantity),
        )
        .expect("quantity basis points are bounded by 10,000");
        c.delivered_quantity = delivered_quantity;
        c.grade_index = grade_index;
        c.settlement_bps = u32::try_from(i128::from(quantity_bps) * i128::from(grade_bps) / 10_000)
            .expect("settlement basis points are bounded by 10,000");
        // Record the oracle rate at confirmation time, fixing the FX snapshot
        // for the life of the commitment (PRD §4.2 option (b) first-caller fix).
        // If the oracle is stale or unavailable at delivery time, skip recording
        // the rate — `resolve_fx_shortfall` will fall back to reading a fresh
        // quote. This keeps `confirm_delivery` from blocking delivery when the
        // oracle is temporarily unavailable.
        let has_oracle = env.storage().instance().has(&DataKey::OracleConfig);
        if has_oracle {
            let oracle_config: OracleConfig = env
                .storage()
                .instance()
                .get(&DataKey::OracleConfig)
                .unwrap();
            match Self::read_oracle_rate(&env, &oracle_config) {
                Ok(rate) => {
                    c.fx_recorded_price = rate.price;
                    c.fx_recorded_timestamp = rate.timestamp;
                }
                Err(_) => {
                    // If the oracle rate can't be read at confirmation time
                    // (stale, unavailable, or contract error), skip recording the
                    // rate. `resolve_fx_shortfall` will fall back to reading a
                    // fresh quote. This keeps `confirm_delivery` from blocking
                    // delivery when the oracle is temporarily unavailable.
                }
            }
        }
        // #451: if a floor price is active on a non-oracle deal and tranches
        // are already resolved, check whether escrowed funds cover the floor
        // obligation; if not, open a remainder-style top-up window.
        let floor_topup_event = if !has_oracle
            && c.floor_price_per_unit > 0
            && Self::tranches_resolved(&env, &c).is_ok()
        {
            let bal = token::Client::new(&env, &c.token).balance(&env.current_contract_address());
            Self::maybe_open_floor_topup(&env, &mut c, bal)?
        } else {
            None
        };
        Self::set_status(&env, &mut c, Status::Delivered);
        Self::save(&env, &c);
        if let Some(e) = &evidence {
            env.storage().instance().set(&DataKey::DeliveryEvidence, e);
        }
        DeliveryConfirmed {
            grade_index,
            delivered_quantity,
            settlement_bps: c.settlement_bps,
            evidence,
        }
        .publish(&env);
        if let Some((amount, deadline)) = floor_topup_event {
            FloorTopupRequired { amount, deadline }.publish(&env);
        }
        Ok(())
    }

    /// Buyer funds the floor-price top-up owed before `settle` can run (#451).
    ///
    /// Requires buyer auth (`c.buyer.require_auth()`). Deadline-inclusive
    /// (`now <= floor_topup_deadline`), matching `fund_remainder` and
    /// `fund_fx_shortfall`.
    ///
    /// # Errors
    ///
    /// - [`Error::NotInitialized`] — `initialize` has not run yet.
    /// - [`Error::InvalidState`] — commitment is not in `Delivered`.
    /// - [`Error::NoFloorTopup`] — no floor top-up is owed.
    /// - [`Error::FloorTopupAlreadyFunded`] — floor top-up was already funded.
    /// - [`Error::FloorTopupWindowPassed`] — `now > floor_topup_deadline`.
    pub fn fund_floor_topup(env: Env) -> Result<(), Error> {
        let mut c = Self::load(&env)?;
        Self::can_fund_floor_topup(&c, env.ledger().timestamp())?;
        c.buyer.require_auth();

        let amount = c.floor_topup_amount;
        c.floor_topup_funded = true;
        Self::save(&env, &c);

        token::Client::new(&env, &c.token).transfer(
            &c.buyer,
            env.current_contract_address(),
            &amount,
        );
        FloorTopupFunded {
            from: c.buyer.clone(),
            amount,
        }
        .publish(&env);
        Ok(())
    }

    /// Permissionless buyer-default expiry when a floor-price top-up goes
    /// unfunded past `floor_topup_deadline` (#451, #453).
    ///
    /// Permissionless — no auth required. Strictly deadline-exclusive
    /// (`now > floor_topup_deadline`). Sweeps the contract's current balance
    /// to the cooperative (paying optional `caller_bounty_bps` to `caller` if
    /// `Some`) and transitions `Delivered -> Defaulted`.
    ///
    /// # Errors
    ///
    /// - [`Error::NotInitialized`] — `initialize` has not run yet.
    /// - [`Error::InvalidState`] — commitment is not in `Delivered`.
    /// - [`Error::NoFloorTopup`] — no floor top-up is owed.
    /// - [`Error::FloorTopupAlreadyFunded`] — floor top-up was already funded.
    /// - [`Error::FloorTopupWindowNotPassed`] — `now <= floor_topup_deadline`.
    /// - [`Error::InvalidBountyRecipient`] — `caller` is this escrow contract itself.
    pub fn expire_floor_topup_window(env: Env, caller: Option<Address>) -> Result<(), Error> {
        let mut c = Self::load(&env)?;
        Self::can_expire_floor_topup_window(&c, env.ledger().timestamp())?;
        Self::validate_bounty_recipient(&env, &caller)?;

        Self::set_status(&env, &mut c, Status::Defaulted);
        Self::save(&env, &c);

        Self::sweep_with_optional_bounty(
            &env,
            &c,
            PayoutParty::Cooperative,
            &c.cooperative,
            symbol_short!("exp_flr"),
            caller,
        );
        Ok(())
    }

    /// Delivered -> Settled. Splits the contract's remaining token balance
    /// (the funded remainder — advances already left the contract via
    /// `claim_tranche`/`reclaim_tranche` by this point) between the
    /// cooperative and a shortfall refund to the buyer, per
    /// `confirm_delivery`'s `settlement_bps`.
    ///
    /// "Advance not clawed back" (PRD §7, partial delivery): whatever the
    /// cooperative already claimed via `claim_advance_1`/`claim_advance_2`
    /// stays theirs regardless of the final `settlement_bps` — this only
    /// adjusts the *remainder* payment. `adjusted_total = total_amount *
    /// settlement_bps / 10_000` is the full contract value the delivery
    /// actually earned; subtracting what the cooperative already claimed
    /// gives what's still owed to them from the remainder (floored at
    /// zero, since claimed advances are never clawed back even if a severe
    /// shortfall means they technically over-earned already). Whatever of
    /// the remainder balance isn't owed goes back to the buyer as a
    /// shortfall refund.
    ///
    /// **Requires both advance tranches already resolved** (each either
    /// claimed or expired) before it will run. This was *not* the first
    /// design tried: an earlier version had `settle` silently sweep any
    /// still-unresolved tranche into the cooperative's payment. That's
    /// wrong — if a tranche's claim window had already lapsed but the
    /// buyer simply hadn't gotten around to calling `reclaim_advance_*`
    /// yet, that sweep would hand the buyer's already-vested reclaim right
    /// to the cooperative instead, with no adversarial timing required to
    /// trigger it, just an inactive buyer. Requiring explicit resolution
    /// first means every stroop's destination is always decided by an
    /// actual `claim`/`reclaim` call, never inferred by `settle`.
    ///
    /// **Oracle-configured commitments** (PRD §4.2, option (b)): once
    /// `resolve_fx_shortfall` has run, `adjusted_total` below uses its
    /// fresh-rate-converted `fx_adjusted_total` instead of re-deriving
    /// from `total_amount` — see that function's doc comment for the
    /// conversion itself. `settle` refuses to run at all until
    /// `resolve_fx_shortfall` has resolved (`FxNotResolved`) and any
    /// shortfall it found has actually been paid in
    /// (`FxShortfallUnfunded`) — same "explicit resolution required,
    /// never inferred" principle the tranche-resolution requirement
    /// above already established for this function.
    ///
    /// Permissionless — no auth required: the payout math depends only on
    /// already-recorded state, not on who triggers it.
    ///
    /// # Errors
    ///
    /// - [`Error::NotInitialized`] — `initialize` has not run yet.
    /// - [`Error::InvalidState`] — commitment is not in `Delivered`.
    /// - [`Error::TrancheUnresolved`] — either advance tranche has not been claimed or expired.
    /// - [`Error::FxNotResolved`] — oracle-configured commitment: `resolve_fx_shortfall` has not run.
    /// - [`Error::FxShortfallUnfunded`] — oracle-configured commitment: a shortfall was found and has not been paid in.
    /// Settles the commitment: pays the cooperative its share and refunds
    /// the buyer any residual escrow balance.
    ///
    /// **Requires both advance tranches already resolved** (each either
    /// claimed or expired) before it will run. This was *not* the first
    /// design tried: an earlier version had `settle` silently sweep any
    /// still-unresolved tranche into the cooperative's payment. That's
    /// wrong — if a tranche's claim window had already lapsed but the
    /// buyer simply hadn't gotten around to calling `reclaim_advance_*`
    /// yet, that sweep would hand the buyer's already-vested reclaim right
    /// to the cooperative instead, with no adversarial timing required to
    /// trigger it, just an inactive buyer. Requiring explicit resolution
    /// first means every stroop's destination is always decided by an
    /// actual `claim`/`reclaim` call, never inferred by `settle`.
    ///
    /// **Oracle-configured commitments** (PRD §4.2, option (b)): once
    /// `resolve_fx_shortfall` has run, `adjusted_total` below uses its
    /// fresh-rate-converted `fx_adjusted_total` instead of re-deriving
    /// from `total_amount` — see that function's doc comment for the
    /// conversion itself. `settle` refuses to run at all until
    /// `resolve_fx_shortfall` has resolved (`FxNotResolved`) and any
    /// shortfall it found has actually been paid in
    /// (`FxShortfallUnfunded`) — same "explicit resolution required,
    /// never inferred" principle the tranche-resolution requirement
    /// above already established for this function.
    ///
    /// Permissionless — no auth required: the payout math depends only on
    /// already-recorded state, not on who triggers it.
    ///
    /// # Errors
    ///
    /// - [`Error::NotInitialized`] — `initialize` has not run yet.
    /// - [`Error::InvalidState`] — commitment is not in `Delivered`.
    /// - [`Error::TrancheUnresolved`] — either advance tranche has not been claimed or expired.
    /// - [`Error::FxNotResolved`] — oracle-configured commitment: `resolve_fx_shortfall` has not run.
    /// - [`Error::FxShortfallUnfunded`] — oracle-configured commitment: a shortfall was found and has not been paid in.
    pub fn settle(env: Env) -> Result<(), Error> {
        Self::settle_with_options(env, None, None)
    }

    /// Settles the commitment with optional multi-asset swap (#423).
    ///
    /// When `payout_asset` is `Some`, the cooperative's share is routed
    /// through the configured swap router into that asset, subject to
    /// `max_slippage_bps`. If the swap would breach slippage or the router
    /// cannot answer, `settle_with_options` falls back to paying the
    /// cooperative in the escrow token and emits `SwapFellBackToToken`.
    /// When `payout_asset` is `None` (the default), behaviour is unchanged:
    /// both legs pay in the escrow token.
    ///
    /// `max_slippage_bps` is in basis points of the expected swap output
    /// (0 = exact match required, 10_000 = no effective bound). Defaults to
    /// 0 when not supplied.
    ///
    /// Permissionless — no auth required: the swap uses only already-recorded
    /// settlement state and router configuration.
    ///
    /// # Errors
    ///
    /// - All [`can_settle`] errors.
    /// - [`Error::InvalidSlippageBps`] — `max_slippage_bps > 10_000`.
    /// - [`Error::SwapNotConfigured`] — `payout_asset` is `Some` but no
    ///   `RouterConfig` is recorded.
    pub fn settle_with_options(
        env: Env,
        payout_asset: Option<Address>,
        max_slippage_bps: Option<u32>,
    ) -> Result<(), Error> {
        let mut c = Self::load(&env)?;
        Self::can_settle(&env, &c)?;
        let slippage_bps = max_slippage_bps.unwrap_or(0);
        if slippage_bps > 10_000 {
            return Err(Error::InvalidSlippageBps);
        }
        // #417: the depeg circuit breaker, if configured. `Some` only when a
        // peg hold has run out with the token still off its peg.
        let depeg = Self::settlement_depeg(&env)?;
        let owed_from_remainder = Self::settlement_owed(&env, &c);

        // Effects before interaction — CEI.
        Self::set_status(&env, &mut c, Status::Settled);
        Self::save(&env, &c);

        let remainder_balance = Self::escrow_principal(&env, &c);
        let coop_payment =
            Self::settlement_payment(&env, depeg, owed_from_remainder, remainder_balance);
        let buyer_refund = remainder_balance - coop_payment;
        // #388 Rung 2: with an allocation root committed, the members' part of
        // the cooperative's payment stays in the contract for them to claim.
        // Without one this returns `coop_payment` untouched — Rung 1, which is
        // every commitment that has not opted in.
        let coop_payment = Self::fund_member_pool(&env, &c, coop_payment, None);

        // Attempt the swap payout when requested and the coop is owed
        // something. On slippage breach or router failure, fall back to
        // paying the coop in the escrow token.
        if let Some(payout_asset_addr) = payout_asset {
            if coop_payment > 0 {
                match Self::try_settle_swap(
                    &env,
                    &c,
                    coop_payment,
                    &payout_asset_addr,
                    slippage_bps,
                ) {
                    Ok((swapped_out, fallback_used)) => {
                        if fallback_used {
                            let consumed = Self::mark_fallback_used(&env).unwrap_or(false);
                            if consumed {
                                if let Some(fr) = env
                                    .storage()
                                    .instance()
                                    .get::<_, FallbackRate>(&DataKey::FallbackRate)
                                {
                                    FallbackRateUsed {
                                        rate: fr.rate,
                                        to: c.cooperative.clone(),
                                        amount: coop_payment,
                                    }
                                    .publish(&env);
                                }
                            }
                        }
                        SwapExecuted {
                            to: c.cooperative.clone(),
                            amount_in: coop_payment,
                            amount_out: swapped_out,
                            payout_asset: payout_asset_addr,
                        }
                        .publish(&env);
                        // Buyer refund still goes out in the escrow token.
                        Self::disburse(
                            &env,
                            &c,
                            soroban_sdk::vec![
                                &env,
                                Self::leg(
                                    PayoutParty::Buyer,
                                    &c.buyer,
                                    buyer_refund,
                                    symbol_short!("refund"),
                                ),
                            ],
                        );
                        return Ok(());
                    }
                    Err(Error::SwapSlippageBreached) => {
                        SwapFellBackToToken {
                            coop_payment,
                            reason: symbol_short!("slippage"),
                        }
                        .publish(&env);
                    }
                    Err(Error::RouterUnavailable) => {
                        SwapFellBackToToken {
                            coop_payment,
                            reason: symbol_short!("router"),
                        }
                        .publish(&env);
                    }
                    Err(Error::SwapNotConfigured) => {
                        SwapFellBackToToken {
                            coop_payment,
                            reason: symbol_short!("router"),
                        }
                        .publish(&env);
                    }
                    Err(e) => return Err(e),
                }
            }
        }

        // Default path: both legs in the escrow token (unchanged behaviour
        // when `payout_asset` is `None`).
        Self::disburse(
            &env,
            &c,
            soroban_sdk::vec![
                &env,
                Self::leg(
                    PayoutParty::Cooperative,
                    &c.cooperative,
                    coop_payment,
                    symbol_short!("coop_pay"),
                ),
                Self::leg(
                    PayoutParty::Buyer,
                    &c.buyer,
                    buyer_refund,
                    symbol_short!("refund"),
                ),
            ],
        );
        Ok(())
    }

    /// Attempts to pay the cooperative's share through the configured swap
    /// router into `payout_asset`, subject to `max_slippage_bps`. Returns
    /// the actual amount out on success, or [`Error::SwapSlippageBreached`]
    /// / [`Error::RouterUnavailable`] on degradation (#423).
    ///
    /// CEI: the commitment is already `Settled` and saved before this is
    /// called, so a router callback cannot re-enter `settle`.
    fn try_settle_swap(
        env: &Env,
        c: &Commitment,
        amount_in: i128,
        payout_asset: &Address,
        max_slippage_bps: u32,
    ) -> Result<(i128, bool), Error> {
        let router_cfg: RouterConfig = env
            .storage()
            .instance()
            .get(&DataKey::RouterConfig)
            .ok_or(Error::SwapNotConfigured)?;
        if router_cfg.payout_asset != *payout_asset {
            return Err(Error::SwapNotConfigured);
        }

        // Expected rate: live oracle if available, else the agreed fallback
        // rate. Neither may be zero or negative.
        let (rate, fallback_used) = Self::settle_swap_rate(env, c)?;
        if rate <= 0 {
            return Err(Error::OraclePriceInvalid);
        }

        // Read the payout asset's decimals for output scaling. Best effort:
        // if we can't read it, treat the swap as unavailable rather than
        // guessing a scale.
        let token_decimals = match token::Client::new(env, payout_asset).try_decimals() {
            Ok(Ok(d)) => d,
            _ => return Err(Error::RouterUnavailable),
        };

        // `expected_out = amount_in * rate / 10^oracle_decimals`, rescaled to
        // the payout asset's decimals. Uses the oracle's raw `price` units
        // (same convention as `OracleRate.price`).
        let oracle_decimals = Self::oracle_decimals(env, c)?;
        let fx_in_denominated = Self::checked_fx_conversion(amount_in, rate, oracle_decimals)?;
        let expected_out = if token_decimals >= 7 {
            fx_in_denominated
                .checked_mul(
                    10i128
                        .checked_pow(token_decimals - 7)
                        .ok_or(Error::OracleConversionOutOfRange)?,
                )
                .ok_or(Error::OracleConversionOutOfRange)?
        } else {
            fx_in_denominated
                / 10i128
                    .checked_pow(7 - token_decimals)
                    .ok_or(Error::OracleConversionOutOfRange)?
        };

        // `min_out = expected_out * (10_000 - slippage_bps) / 10_000`.
        let min_out = expected_out
            .checked_mul(10_000i128 - i128::from(max_slippage_bps))
            .and_then(|v| v.checked_div(10_000))
            .ok_or(Error::OracleConversionOutOfRange)?;

        let me = env.current_contract_address();

        // Authorize the router to pull `amount_in` of the settlement token
        // from this contract, in the same call frame.
        env.authorize_as_current_contract(soroban_sdk::vec![
            env,
            soroban_sdk::auth::InvokerContractAuthEntry::Contract(
                soroban_sdk::auth::SubContractInvocation {
                    context: soroban_sdk::auth::ContractContext {
                        contract: c.token.clone(),
                        fn_name: soroban_sdk::symbol_short!("transfer"),
                        args: (me.clone(), router_cfg.router.clone(), amount_in).into_val(env),
                    },
                    sub_invocations: soroban_sdk::Vec::new(env),
                },
            ),
        ]);

        // Invoke the router: `swap(from, to, amount_in, min_out) -> amount_out`.
        let actual_out: i128 = match env.try_invoke_contract::<i128, soroban_sdk::Error>(
            &router_cfg.router,
            &soroban_sdk::Symbol::new(env, "swap"),
            (me.clone(), c.cooperative.clone(), amount_in, min_out).into_val(env),
        ) {
            Ok(Ok(v)) => v,
            _ => return Err(Error::RouterUnavailable),
        };

        if actual_out < min_out {
            return Err(Error::SwapSlippageBreached);
        }

        Ok((actual_out, fallback_used))
    }

    /// Returns the FX rate to use for a settle swap: the live oracle rate if
    /// `peg_ok`, else the one-time fallback rate if agreed, else an error.
    fn settle_swap_rate(env: &Env, _c: &Commitment) -> Result<(i128, bool), Error> {
        let health = Self::get_fx_health_internal(env);
        match health {
            Ok(h) if h.peg_ok => return Ok((h.last_rate, false)),
            _ => {}
        }
        // Fall back to the agreed one-time rate.
        let fallback: Option<FallbackRate> = env.storage().instance().get(&DataKey::FallbackRate);
        let Some(fr) = fallback else {
            return Err(Error::FallbackRateNotSet);
        };
        if fr.used {
            return Err(Error::FallbackRateNotSet);
        }
        Ok((fr.rate, true))
    }

    /// Reads the oracle's `decimals()` for the configured oracle contract,
    /// mapping any failure to [`Error::OracleUnavailable`].
    fn oracle_decimals(env: &Env, _c: &Commitment) -> Result<u32, Error> {
        let config: OracleConfig = env
            .storage()
            .instance()
            .get(&DataKey::OracleConfig)
            .ok_or(Error::OracleNotConfigured)?;
        match ReflectorPulseClient::new(env, &config.oracle_contract).try_decimals() {
            Ok(Ok(d)) => Ok(d),
            Ok(Err(_)) | Err(_) => Err(Error::OracleUnavailable),
        }
    }

    /// Marks the one-time fallback rate as `used` and returns `true` iff it
    /// was not already used (i.e. this call consumed it). Returns `Ok(false)`
    /// when no fallback rate is on record (#422).
    fn mark_fallback_used(env: &Env) -> Result<bool, Error> {
        let Some(mut fr) = env
            .storage()
            .instance()
            .get::<_, FallbackRate>(&DataKey::FallbackRate)
        else {
            return Ok(false);
        };
        if fr.used {
            return Ok(false);
        }
        fr.used = true;
        env.storage().instance().set(&DataKey::FallbackRate, &fr);
        Ok(true)
    }

    /// PRD §4.2 option (b), the actual conversion step: reads a fresh
    /// oracle rate, reprices `oracle_config.denominated_amount` (adjusted
    /// by `settlement_bps`, same shortfall/grade math `settle` itself
    /// uses) into the settlement token, and compares that against what's
    /// actually escrowed. Whatever gap remains — the buyer's FX risk,
    /// made concrete — becomes `fx_shortfall_amount` for `fund_fx_shortfall`
    /// to collect.
    ///
    /// Worked example, using this session's live-tested numbers: a deal
    /// worth 1,000,000 NGN (`denominated_amount = 10_000_000_000_000` at
    /// the 7-decimal convention), fully delivered at full grade
    /// (`settlement_bps = 10_000`), Reflector quoting `price =
    /// 66_700_000_000` at `decimals = 14` (≈1 NGN = 0.000667 USD, i.e.
    /// ≈1,500 NGN/USD): `ngn_owed = 10_000_000_000_000` (unchanged, full
    /// bps), `fx_adjusted_total = 10_000_000_000_000 * 66_700_000_000 /
    /// 10^14 = 6_670_000_000` — 667 USDC, matching ₦1,000,000 at
    /// ≈1,500 NGN/USD by hand. If `total_amount` had been funded
    /// assuming a slightly better rate, escrow might hold only
    /// 6_500_000_000 (650 USDC) — a genuine 17 USDC shortfall the buyer
    /// now owes, exactly the FX-risk gap PRD §4.2 names.
    ///
    /// **The oracle's `decimals` divisor is trusted to be constant** (#63): it
    /// is read live from the oracle rather than pinned in `OracleConfig`,
    /// because it is a property of the oracle, not the commitment. Reflector's
    /// real contract makes `decimals` immutable (write-once at `config`, no
    /// setter; SEP-40 likewise says it "should never change"), so the trust
    /// is well-placed for the deployed oracle. If it were ever violated the
    /// conversion would silently rescale by a power of ten when representable;
    /// unrepresentable arithmetic returns `OracleConversionOutOfRange` rather
    /// than trapping. See `docs/reflector-decimals-assumption.md` and the
    /// `a_plausible_decimals_change_silently_rescales_resolve_fx_shortfall`
    /// test that pins it.
    ///
    /// **The settlement token's decimals are read, not assumed** (#258).
    /// `denominated_amount` is in the 7-decimal convention `total_amount`
    /// uses for native XLM; a SEP-41 token may use 6, 18, or any other
    /// `decimals()`. The conversion therefore rescales the 7-decimal result
    /// to the token's live `decimals()` before comparing it against escrowed
    /// balances. Unlike the oracle's scale this is a property of the token
    /// contract, read per call — a token proxy that changed its decimals
    /// would be a different, equally trust-the-provider assumption.
    ///
    /// Requires both tranches already resolved (same guard `settle`
    /// itself has) before reading `claimed_by_coop` — computing this
    /// against a still-open tranche would use figures that could still
    /// change by the time `settle` actually runs. Permissionless, same
    /// reasoning as `release_advance_*`: this only computes and records
    /// a number, it doesn't move funds or grant anyone anything they
    /// weren't already entitled to. One-time (`FxAlreadyResolved`) —
    /// see the module doc for why re-resolving isn't allowed.
    ///
    /// On success, clears `fx_quote_stale` (#1): a commitment whose
    /// resolution just ran is by definition no longer waiting on a fresh
    /// quote. (The stale-refusal itself still can't set anything — an
    /// invocation returning `Err` rolls back every write — which is
    /// exactly what `refresh_fx_quote_status` exists for.)
    pub fn resolve_fx_shortfall(env: Env) -> Result<(), Error> {
        let mut c = Self::load(&env)?;
        Self::can_resolve_fx_shortfall(&env, &c)?;
        let oracle_config: OracleConfig = env
            .storage()
            .instance()
            .get(&DataKey::OracleConfig)
            .ok_or(Error::OracleNotConfigured)?;

        // Use the oracle rate recorded at confirm_delivery time, fixing the
        // FX snapshot for the commitment's life (PRD §4.2 option (b)
        // first-caller fix). Fall back to a live read only if no snapshot
        // was recorded (e.g. confirm_delivery ran before the oracle had a
        // valid quote).
        let rate = if c.fx_recorded_price != 0 {
            OracleRate {
                price: c.fx_recorded_price,
                timestamp: c.fx_recorded_timestamp,
            }
        } else {
            Self::read_oracle_rate(&env, &oracle_config)?
        };
        // `try_decimals`, not `decimals` (#245): `lastprice` just succeeded
        // above, but the oracle can still fail on this second call, and
        // that should also be a contract error rather than a host abort.
        // With two sources the rate is already normalised, and asking the
        // primary here would let its outage block a secondary-only rate (#419).
        let oracle_decimals = if oracle_config.secondary_oracle.is_some() {
            DUAL_SOURCE_DECIMALS
        } else {
            Self::read_oracle_decimals(&env, &oracle_config.oracle_contract)?
        };
        let token_decimals = token::Client::new(&env, &c.token).decimals();

        let ngn_owed = Self::bps_amount(oracle_config.denominated_amount, c.settlement_bps);
        // `ngn_owed` is in `denominated_amount`'s 7-decimal units. Apply the
        // oracle rate first: the result is still in 7-decimal settlement-token
        // units. Then rescale those 7-decimal units to the settlement token's
        // own `decimals()` (#258). Native XLM and USDC SACs are both 7-decimal,
        // which hid this: a 6- or 18-decimal SEP-41 token would otherwise be
        // off by a power of ten in every FX settlement. Rescaling after the
        // oracle division (rather than multiplying the numerator by
        // `10^token_decimals` and dividing at the end) keeps an 18-decimal
        // token's conversion from overflowing i128 on realistic amounts; the
        // cost is flooring once at 7-decimal precision before scaling.
        // #421: convert at the collared rate, never at a rate outside the
        // band both parties agreed at lock.
        let clamped_rate = oracle_config.clamp_rate(rate.price);
        let fx_in_denominated_decimals =
            Self::checked_fx_conversion(ngn_owed, clamped_rate, oracle_decimals)?;
        let fx_converted = if token_decimals >= 7 {
            fx_in_denominated_decimals
                .checked_mul(
                    10i128
                        .checked_pow(token_decimals - 7)
                        .ok_or(Error::OracleConversionOutOfRange)?,
                )
                .ok_or(Error::OracleConversionOutOfRange)?
        } else {
            fx_in_denominated_decimals
                / 10i128
                    .checked_pow(7 - token_decimals)
                    .ok_or(Error::OracleConversionOutOfRange)?
        };
        // #451: floor price guarantees at least `min(floor_price_per_unit *
        // delivered_quantity, total_amount)` even when FX or grade drops below.
        let floor_total = Self::floor_amount(&c);
        let fx_adjusted_total = fx_converted.max(floor_total);

        let extra = Self::load_extra_tranches(&env);
        let claimed_by_coop = Self::claimed_by_coop(&c, &extra);
        // Reclaimed tranches were returned to the buyer and are no longer in
        // escrow, so the coop has no claim on them; subtract them so we do not
        // charge the buyer a shortfall for funds they already recovered.
        let reclaimed_by_buyer = Self::reclaimed_by_buyer(&c, &extra);
        let owed_from_remainder = (fx_adjusted_total - claimed_by_coop - reclaimed_by_buyer).max(0);
        let fx_owed = (fx_converted - claimed_by_coop - reclaimed_by_buyer).max(0);
        let floor_owed = if c.floor_price_per_unit > 0 {
            (floor_total - claimed_by_coop).max(0)
        } else {
            0
        };
        let owed_from_remainder = fx_owed.max(floor_owed);
        let available_balance = Self::escrow_principal(&env, &c);
        let shortfall = (owed_from_remainder - available_balance).max(0);

        c.fx_adjusted_total = fx_adjusted_total;
        c.fx_resolved = true;
        c.fx_quote_stale = false;
        c.fx_shortfall_amount = shortfall;
        if shortfall > 0 {
            c.fx_shortfall_funded = false;
            c.fx_shortfall_deadline = env.ledger().timestamp() + c.remainder_window_secs;
        } else {
            // Nothing owed -- trivially "funded" so settle()'s guard
            // (`fx_shortfall_amount > 0 && !fx_shortfall_funded`) reads
            // naturally without a separate "or amount is zero" branch.
            c.fx_shortfall_funded = true;
        }
        Self::save(&env, &c);
        FxResolved {
            rate: clamped_rate,
            raw_rate: rate.price,
            rate_timestamp: rate.timestamp,
            fx_adjusted_total,
            shortfall,
            deadline: c.fx_shortfall_deadline,
        }
        .publish(&env);
        Ok(())
    }

    /// Records whether settlement's FX resolution is currently blocked
    /// on a stale oracle quote (#1) — the "waiting on a fresh quote"
    /// signal, made readable instead of inferable only from a failed
    /// `resolve_fx_shortfall` call.
    ///
    /// Why this exists as its own call: Soroban rolls back every state
    /// write an invocation makes when it returns `Err`, so
    /// `resolve_fx_shortfall`'s `OracleStale` refusal cannot persist any
    /// marker of its own — by the time a caller sees that error, nothing
    /// was recorded. This probe is the write that refusal can't be: it
    /// runs the same staleness check and records the answer in
    /// `Commitment::fx_quote_stale`, which `get_commitment` surfaces to
    /// the API/indexers/UI.
    ///
    /// Sets the flag when the quote is stale (or two sources diverge, or a
    /// TWAP window is too thinly covered); clears it when a fresh
    /// quote is read — so the flag self-corrects the moment Reflector
    /// publishes a fresh one, with no reverse transition to learn. A
    /// missing quote (`OraclePriceUnavailable`) propagates as an error
    /// instead of setting anything: "the oracle doesn't quote this asset
    /// at all" is a permanent configuration gap, not "come back later",
    /// and conflating the two would tell a watcher to wait for something
    /// that may never arrive.
    ///
    /// An unreachable or crashing oracle (#245) now comes back as
    /// `Error::OracleUnavailable`, not a host abort, and like
    /// `OraclePriceUnavailable` it also writes nothing. Two reasons to
    /// return the error rather than set `fx_quote_stale` or add a new flag:
    /// (a) `oracle_config` has no setter, so an address with no contract
    /// behind it is just as permanent a misconfiguration as an unquoted
    /// asset, and telling a watcher to wait would be wrong; (b) a new
    /// `Commitment` field would change `get_commitment`'s return shape (an
    /// ABI change under docs/versioning.md §2) for information the caller
    /// already gets from the error code. What changes for callers is that
    /// the probe now *returns* that error code instead of aborting, so the
    /// API can record why settlement is stuck instead of just "unreadable".
    ///
    /// The flag is **informational only**: no guard reads it, and
    /// `resolve_fx_shortfall` still enforces staleness itself — its
    /// worst-case failure is a misleading display, never a wrong payout.
    /// Deliberately a boolean flag alongside `fx_resolved`, not a new
    /// `Status` variant: "waiting on a fresh quote" is a condition on one
    /// sub-step of settlement, not a position in the deal's lifecycle —
    /// the commitment is still `Delivered`, and a new variant would force
    /// every status-matching guard, `StatusChanged` consumer, and
    /// off-chain reputation mapping to learn about an oracle-side delay
    /// none of them act on. (A new variant is also technically barred in
    /// a subtler way than the churn: the dispute mechanism restores an
    /// arbitrary pre-dispute `Status`, and every additional variant is
    /// one more restore target the freeze/resume pair would have to
    /// reason about.) The lighter option issue #1 named, with none of
    /// the state-machine complexity it asked about.
    ///
    /// Permissionless — no auth required, same reasoning as
    /// `resolve_fx_shortfall`: it records an oracle fact, moves nothing,
    /// grants nothing, and takes no outcome parameter (the answer is
    /// whatever the configured oracle says). Refuses with `InvalidState`
    /// outside `Delivered` (the only status in which the flag can
    /// matter), `OracleNotConfigured` when this commitment needs no
    /// conversion, and `FxAlreadyResolved` once the one-time resolution
    /// has run — there is nothing left to wait for.
    pub fn refresh_fx_quote_status(env: Env) -> Result<(), Error> {
        let mut c = Self::load(&env)?;
        Self::can_refresh_fx_quote_status(&env, &c)?;
        let oracle_config: OracleConfig = env
            .storage()
            .instance()
            .get(&DataKey::OracleConfig)
            .ok_or(Error::OracleNotConfigured)?;

        let prev_stale = c.fx_quote_stale;
        let now = env.ledger().timestamp();
        match Self::read_oracle_rate(&env, &oracle_config) {
            Ok(_) => c.fx_quote_stale = false,
            Err(Error::OracleStale) => {
                c.fx_quote_stale = true;
                // Anchor the fallback grace window when the quote first goes
                // stale (#422): `agree_fallback_rate` may only be called
                // after `FX_FALLBACK_GRACE_SECS` elapse from this moment.
                if !prev_stale {
                    env.storage()
                        .instance()
                        .set(&DataKey::FallbackGraceStarted, &now);
                }
            }
            // Divergence and thin history mean "wait for the oracle", not "misconfigured": the
            // feeds can converge (#419) and history fills in (#420).
            Err(Error::OraclePricesDiverged | Error::OracleHistoryTooThin) => {
                c.fx_quote_stale = true
            }
            Err(e) => return Err(e),
        }
        let new_stale = c.fx_quote_stale;
        Self::save(&env, &c);
        if new_stale != prev_stale {
            FxQuoteStaleChanged { stale: new_stale }.publish(&env);
        }
        Ok(())
    }

    /// Buyer pays in the shortfall `resolve_fx_shortfall` computed.
    /// Buyer-gated, matching `fund_remainder`'s own reasoning: this is
    /// new money the buyer specifically owes, not a mechanical step
    /// anyone could trigger.
    ///
    /// Deadline-**inclusive**, exactly like `fund_remainder`:
    /// `now > fx_shortfall_deadline` is the only rejection, so the
    /// deadline second itself is still the buyer's to pay in.
    pub fn fund_fx_shortfall(env: Env) -> Result<(), Error> {
        let mut c = Self::load(&env)?;
        Self::can_fund_fx_shortfall(&c, env.ledger().timestamp())?;
        c.buyer.require_auth();

        let amount = c.fx_shortfall_amount;
        // Effects before interaction — see `lock`'s comment for why.
        c.fx_shortfall_funded = true;
        Self::save(&env, &c);

        token::Client::new(&env, &c.token).transfer(
            &c.buyer,
            env.current_contract_address(),
            &amount,
        );
        FxShortfallFunded {
            from: c.buyer.clone(),
            amount,
        }
        .publish(&env);
        Ok(())
    }

    /// The FX-shortfall buyer-default path: `fx_shortfall_deadline` has
    /// *strictly* passed (`now > fx_shortfall_deadline`; the deadline
    /// second itself still refuses with `FxShortfallWindowNotPassed`) with
    /// the top-up never funded. Sweeps whatever's currently
    /// escrowed to the cooperative and sets `Status::Defaulted` — the
    /// *same* status `expire_remainder_window`'s buyer-default already
    /// uses, by explicit product decision (see module doc), which means
    /// the API's existing reputation consequence (immediate permanent
    /// bar) applies here with no changes needed there at all.
    ///
    /// Permissionless, same reasoning as `expire_remainder_window`: the
    /// outcome doesn't depend on who calls it, only on whether the
    /// deadline has passed.
    pub fn expire_fx_shortfall_window(env: Env) -> Result<(), Error> {
        Self::do_expire_fx_shortfall_window(&env, None)
    }

    /// Permissionless FX-shortfall buyer-default expiry with optional caller
    /// bounty (#453).
    ///
    /// Same guard (`now > fx_shortfall_deadline`) and terminal transition
    /// (`Delivered -> Defaulted`) as [`Self::expire_fx_shortfall_window`], plus
    /// pays `caller_bounty_bps` of the swept balance to `caller` when
    /// `caller_bounty_bps > 0`. Zero-bounty behavior is identical to
    /// `expire_fx_shortfall_window`.
    ///
    /// Permissionless — no auth required.
    ///
    /// # Errors
    ///
    /// - [`Error::NotInitialized`] — `initialize` has not run yet.
    /// - [`Error::InvalidState`] — commitment is not in `Delivered`.
    /// - [`Error::FxNotResolved`] — `resolve_fx_shortfall` has not run.
    /// - [`Error::NoFxShortfall`] — resolved shortfall was zero.
    /// - [`Error::FxShortfallAlreadyFunded`] — shortfall was already funded.
    /// - [`Error::FxShortfallWindowNotPassed`] — `now <= fx_shortfall_deadline`.
    /// - [`Error::InvalidBountyRecipient`] — `caller` is this escrow contract itself.
    pub fn expire_fx_shortfall_with_bounty(env: Env, caller: Address) -> Result<(), Error> {
        Self::do_expire_fx_shortfall_window(&env, Some(caller))
    }

    /// Mutual cancellation — PRD §7: "Defined unwind: advance settled per
    /// agreed schedule, remaining escrow returned, no penalty, logged."
    /// Allowed from any pre-delivery state (`Draft` through
    /// `ReadyForDelivery`). Not from `Delivered` onward — at that point
    /// `settle` is the correct path, an unwind doesn't apply anymore.
    ///
    /// Requires **both** the buyer's and the cooperative's auth in the same
    /// call, since this is mutual, not unilateral — unlike `reclaim_*`,
    /// which is the buyer's unilateral right once a claim window lapses on
    /// its own.
    ///
    /// "Advance settled per agreed schedule, no penalty": whatever's
    /// already been claimed stays with the cooperative — this doesn't claw
    /// anything back. "Remaining escrow returned": whatever's still in the
    /// contract (zero, if nothing was ever locked) goes back to the buyer,
    /// via the same balance-based transfer `settle` uses, so it's correct
    /// regardless of claim/reclaim history or how much of the deposit vs.
    /// remainder had been funded. "Logged": the state transition and the
    /// transfer both land on the ledger from this call — the transition
    /// additionally emits `status_changed` like every other transition
    /// (`set_status`), so an indexer sees the cancellation without having
    /// to inspect the balance change.
    pub fn cancel(env: Env) -> Result<(), Error> {
        let mut c = Self::load(&env)?;
        Self::can_cancel(&c)?;
        Self::require_once_each(&[&c.buyer, &c.cooperative]);

        // Effects before interaction — see `lock`'s comment for why.
        Self::set_status(&env, &mut c, Status::Cancelled);
        Self::save(&env, &c);

        let balance = Self::escrow_principal(&env, &c);
        Self::disburse(
            &env,
            &c,
            soroban_sdk::vec![
                &env,
                Self::leg(
                    PayoutParty::Buyer,
                    &c.buyer,
                    balance,
                    symbol_short!("cancel")
                ),
            ],
        );
        Ok(())
    }

    /// Mutual cancellation with the PRD §7 defined unwind schedule (#452).
    ///
    /// Requires **both** the buyer's and the cooperative's auth in the same
    /// call (deduplicated via `require_once_each`). Reachable from the same
    /// pre-delivery states as `cancel` (`Draft` through `ReadyForDelivery`).
    ///
    /// Records `unwind` (how already-claimed advances are treated:
    /// [`UnwindTerms::Forgiven`], [`UnwindTerms::OffsetAgainstSuccessor`], or
    /// [`UnwindTerms::RepaidByDate`]) in instance storage, transitions the
    /// commitment to `Status::Cancelled`, returns all remaining escrowed funds
    /// to the buyer (same balance conservation as `cancel`), and emits
    /// `StatusChanged`, `Payout` (when balance > 0), and `CancelledWithUnwind`.
    /// Off-chain reputation reporting treats this outcome as **no penalty** to
    /// either party (`docs/terminal-outcomes.md` & `docs/events.md`).
    ///
    /// # Errors
    ///
    /// - [`Error::NotInitialized`] — `initialize` has not run yet.
    /// - [`Error::InvalidState`] — commitment is not in `Draft`..=`ReadyForDelivery`.
    /// - [`Error::InvalidUnwindTerms`] — `RepaidByDate(ts)` is not strictly in
    ///   the future (`ts <= now`), or `OffsetAgainstSuccessor(addr)` points to
    ///   this escrow contract itself.
    pub fn cancel_with_unwind(env: Env, unwind: UnwindTerms) -> Result<(), Error> {
        let mut c = Self::load(&env)?;
        Self::can_cancel_with_unwind(&c)?;
        match &unwind {
            UnwindTerms::Forgiven => {}
            UnwindTerms::OffsetAgainstSuccessor(successor) => {
                if *successor == env.current_contract_address() {
                    return Err(Error::InvalidUnwindTerms);
                }
            }
            UnwindTerms::RepaidByDate(repay_by) => {
                if *repay_by <= env.ledger().timestamp() {
                    return Err(Error::InvalidUnwindTerms);
                }
            }
        }
        Self::require_once_each(&[&c.buyer, &c.cooperative]);

        let claimed_advances = Self::claimed_by_coop(&c, &Self::load_extra_tranches(&env));
        env.storage().instance().set(&DataKey::UnwindTerms, &unwind);
        Self::set_status(&env, &mut c, Status::Cancelled);
        Self::save(&env, &c);

        let balance = Self::escrow_principal(&env, &c);
        Self::disburse(
            &env,
            &c,
            soroban_sdk::vec![
                &env,
                Self::leg(
                    PayoutParty::Buyer,
                    &c.buyer,
                    balance,
                    symbol_short!("cancel")
                ),
            ],
        );
        CancelledWithUnwind {
            unwind,
            claimed_advances,
            returned_escrow: balance,
        }
        .publish(&env);
        Ok(())
    }

    /// Returns the unwind schedule recorded by `cancel_with_unwind`, if any
    /// (#452).
    ///
    /// No auth required — read-only view, callable by anyone.
    pub fn get_unwind_terms(env: Env) -> Result<Option<UnwindTerms>, Error> {
        let _ = Self::load(&env)?;
        Ok(env.storage().instance().get(&DataKey::UnwindTerms))
    }

    /// Buyer-position assignability (PRD §4.8): transfers `buyer` to
    /// `new_buyer`. Deliberately **not** a market — there's no order book,
    /// no listing, no on-chain price discovery here, just a novation of
    /// who holds the position. No funds move; this only ever rewrites who
    /// `buyer` refers to for every future `reclaim_*`/`cancel`/
    /// `fund_remainder` auth check.
    ///
    /// Requires **three** signatures in the same call, not two: the
    /// current buyer's (they're giving up the position), the
    /// cooperative's (PRD's explicit "with cooperative consent"), and the
    /// new buyer's. That third one isn't named in the PRD line this
    /// implements, but leaving it out would let the current buyer and
    /// cooperative saddle a third party with a position — including its
    /// obligations — without that party ever agreeing to take it on. Two
    /// consents where the PRD asked for two would be the smaller change;
    /// three is the safer one, and safety wins here.
    ///
    /// Reachable from the same states as `cancel` (`Draft` through
    /// `ReadyForDelivery`) and for the same reason: past `Delivered`,
    /// `buyer` no longer gates any remaining action (`settle` doesn't
    /// check it), so reassigning it after that point would be a no-op
    /// dressed up as a real transfer.
    /// An address that is an arbiter of this commitment is refused with
    /// [`Error::InvalidArbiterConfig`]: it would judge its own dispute.
    ///
    /// Emits [`BuyerReassigned`] after the write so observers learn both the
    /// outgoing and incoming buyer in a single indexed event (#206).
    pub fn reassign_buyer(env: Env, new_buyer: Address) -> Result<(), Error> {
        let mut c = Self::load(&env)?;
        Self::can_reassign_buyer(&c)?;
        if Self::is_arbiter(&env, &new_buyer) {
            return Err(Error::InvalidArbiterConfig);
        }
        Self::require_once_each(&[&c.buyer, &c.cooperative, &new_buyer]);
        Self::replace_buyer(&env, &mut c, new_buyer);
        Ok(())
    }

    // This is where the cooperative's veto over its counterparty lives once
    // a position can be sold: it approves an address after its own checks on
    // that party, instead of signing each transfer. An approval stays until
    // it is revoked, names one address, and applies to this commitment only.
    /// Adds `candidate` to the list of addresses `transfer_buyer` may move
    /// the buyer position to, or removes it (#434).
    ///
    /// **Auth**: cooperative (`cooperative.require_auth()`).
    /// **Precondition**: `Draft` through `ReadyForDelivery`, or `Disputed`.
    /// **State changes**: none to the commitment. Emits [`BuyerApprovalSet`].
    ///
    /// # Errors
    ///
    /// - [`Error::NotInitialized`] — `initialize` has not run yet.
    /// - [`Error::InvalidState`] — the position can no longer move.
    pub fn set_buyer_approval(env: Env, candidate: Address, approved: bool) -> Result<(), Error> {
        let c = Self::load(&env)?;
        Self::can_set_buyer_approval(&c)?;
        c.cooperative.require_auth();

        let key = DataKey::ApprovedBuyer(candidate.clone());
        let storage = env.storage().persistent();
        if approved {
            storage.set(&key, &true);
            let max_ttl = env.storage().max_ttl();
            storage.extend_ttl(&key, max_ttl / 2, max_ttl);
        } else {
            storage.remove(&key);
        }
        BuyerApprovalSet {
            candidate,
            approved,
        }
        .publish(&env);
        Ok(())
    }

    /// No auth required — read-only view, callable by anyone.
    ///
    /// Whether the cooperative currently approves `candidate` as a buyer for
    /// `transfer_buyer`. The current buyer is not listed unless it was
    /// approved, and an address `reassign_buyer` installs never is.
    pub fn is_buyer_approved(env: Env, candidate: Address) -> bool {
        env.storage()
            .persistent()
            .has(&DataKey::ApprovedBuyer(candidate))
    }

    // The incoming buyer still signs, for the reason `reassign_buyer` gives:
    // the position carries obligations, and being approved by the
    // cooperative is not the same as agreeing to take them on.
    /// Transfers the buyer position to an address the cooperative approved
    /// beforehand (#434). Same effect, statuses and [`BuyerReassigned`] event
    /// as `reassign_buyer`; the only difference is that the recorded approval
    /// stands in for the cooperative's live signature. This is the call the
    /// position token in `contracts/position` makes on every transfer.
    ///
    /// **Auth**: current buyer and `new_buyer`, deduplicated.
    /// **Precondition**: `Draft` through `ReadyForDelivery`.
    /// **State changes**: rewrites `Commitment::buyer`. No funds move.
    ///
    /// # Errors
    ///
    /// - [`Error::NotInitialized`] — `initialize` has not run yet.
    /// - [`Error::InvalidState`] — the position can no longer move.
    /// - [`Error::BuyerNotApproved`] — the cooperative has not approved `new_buyer`.
    /// - [`Error::InvalidArbiterConfig`] — `new_buyer` is an arbiter of this commitment.
    pub fn transfer_buyer(env: Env, new_buyer: Address) -> Result<(), Error> {
        let mut c = Self::load(&env)?;
        Self::can_transfer_buyer(&c)?;
        if !Self::is_buyer_approved(env.clone(), new_buyer.clone()) {
            return Err(Error::BuyerNotApproved);
        }
        if Self::is_arbiter(&env, &new_buyer) {
            return Err(Error::InvalidArbiterConfig);
        }
        Self::require_once_each(&[&c.buyer, &new_buyer]);
        Self::replace_buyer(&env, &mut c, new_buyer);
        Ok(())
    }

    /// Transfers the `warehouse_operator` position to `new_operator`. The
    /// current operator relinquishes all future `confirm_delivery` rights;
    /// `new_operator` acquires them. No funds move.
    ///
    /// auth: current buyer + cooperative + incoming operator (three-party
    /// consent, `BuyerCooperativeAndNewOperator`). Requiring all three
    /// prevents: the current buyer + cooperative from silently saddling an
    /// unwilling third party with the attestation obligation (#203), and the
    /// current operator from jumping ship without the buyer's knowledge.
    ///
    /// Reachable from `Draft` through `ReadyForDelivery` (the same window as
    /// `reassign_buyer`): past `Delivered`, `warehouse_operator` gates no
    /// remaining action, so a novation there would be a no-op. A member of the
    /// arbiter panel is refused with [`Error::InvalidArbiterConfig`] (#442).
    pub fn reassign_operator(env: Env, new_operator: Address) -> Result<(), Error> {
        let mut c = Self::load(&env)?;
        Self::can_reassign_operator(&c)?;
        if Self::is_panel_arbiter(&env, &new_operator) {
            return Err(Error::InvalidArbiterConfig);
        }
        Self::require_once_each(&[&c.buyer, &c.cooperative, &new_operator]);

        c.warehouse_operator = new_operator;
        Self::save(&env, &c);
        Ok(())
    }

    /// Dispute flagging (PRD's must-have "dispute flagging with defined
    /// escalation"). Any **one** of the three named parties — `flagger`
    /// must equal `buyer`, `cooperative`, or `warehouse_operator` — can
    /// freeze the commitment by moving it to `Status::Disputed`, which
    /// blocks every other state-changing call by construction: every one
    /// of them matches a specific required status (or set of statuses)
    /// and `Disputed` is never among them.
    ///
    /// This contract still doesn't arbitrate *what* the dispute is about
    /// — see the module doc's explanation of why that's a deliberate
    /// non-goal, not an oversight. What this buys is the "flagging" half
    /// only: a unilateral pause, so a contested situation doesn't let
    /// some other deadline-triggered function (e.g. `settle`,
    /// `expire_remainder_window`) run to a conclusion while it's being
    /// sorted out off-chain. Reachable from any state with funds already
    /// at stake or a claim outstanding (`Locked` through `Delivered`) —
    /// not `Draft` (nothing escrowed yet to freeze) and not any terminal
    /// status or `Disputed` itself.
    ///
    /// **Known limitation, not fixed here**: freezing `status` does not
    /// pause any other *absolute* deadline already ticking on this
    /// commitment (an advance's claim deadline, `remainder_deadline`,
    /// `delivery_deadline`, `fx_shortfall_deadline`). If one of those
    /// passes while a dispute is open, the corresponding
    /// `claim_*`/`expire_*`/`reclaim_*` becomes immediately callable the
    /// moment the dispute resolves or its own window lapses, even though
    /// no one could act on it during the freeze. Shifting every other
    /// deadline by the dispute's duration would close this cleanly but
    /// is real added complexity for a mechanism nobody has used yet —
    /// left open on purpose, same bias against building ahead of real
    /// usage this project applies elsewhere; revisit if a real dispute
    /// ever actually collides with another deadline this way.
    ///
    /// Requires the flagger's own auth (`flagger.require_auth()`), and
    /// `flagger` must be the buyer, the cooperative, or the warehouse
    /// operator.
    ///
    /// **Auth**: any one named party (`flagger.require_auth()`; `flagger` must equal `buyer`,
    /// `cooperative`, or `warehouse_operator`).
    /// **Precondition**: commitment must be in `Locked`, `Advance1Released`, `CheckpointPassed`,
    /// `Advance2Released`, `ReadyForDelivery`, or `Delivered`.
    /// **State changes**: transitions to `Disputed`; records `dispute_pre_status` and sets
    /// `dispute_deadline` to `now + remainder_window_secs`.
    ///
    /// # Errors
    ///
    /// - [`Error::NotInitialized`] — `initialize` has not run yet.
    /// - [`Error::InvalidState`] — commitment is not in a disputable status (see precondition above).
    /// - [`Error::NotAParty`] — `flagger` is not the buyer, cooperative, or warehouse operator.
    /// - [`Error::DisputeCapReached`] — `MAX_DISPUTE_FLAGS` expired dispute windows have already occurred.
    /// - [`Error::EvidenceCapReached`] — `evidence_hash` is `Some` and `MAX_DISPUTE_EVIDENCE` digests are already anchored.
    pub fn flag_dispute(
        env: Env,
        flagger: Address,
        reason_code: Option<u32>,
        evidence_hash: Option<BytesN<32>>,
    ) -> Result<(), Error> {
        Self::flag_dispute_internal(
            &env,
            flagger,
            DisputeReason::Other,
            reason_code,
            evidence_hash,
        )
    }

    /// Flags a dispute with an explicit [`DisputeReason`] code (#449).
    ///
    /// Same freeze semantics as [`Self::flag_dispute`], additionally recording
    /// `reason` in [`DisputeContext`] so `arbiter_rule` enforces the exact
    /// per-reason allowed [`RulingOutcome`] set. Passing [`DisputeReason::Grade`]
    /// is rejected immediately with [`Error::GradeDisputeUseOperatorAppeals`]
    /// to direct callers to the warehouse operator's grading appeals process
    /// (`docs/dispute-scope.md`).
    ///
    /// **Auth**: any one named party (`flagger.require_auth()`; `flagger` must
    /// equal `buyer`, `cooperative`, or `warehouse_operator`).
    ///
    /// # Errors
    ///
    /// - [`Error::NotInitialized`] — `initialize` has not run yet.
    /// - [`Error::InvalidState`] — commitment is not in a disputable status.
    /// - [`Error::NotAParty`] — `flagger` is not a named party.
    /// - [`Error::DisputeCapReached`] — `MAX_DISPUTE_FLAGS` lapsed disputes reached.
    /// - [`Error::GradeDisputeUseOperatorAppeals`] — `reason` is `DisputeReason::Grade`.
    pub fn flag_dispute_with_reason(
        env: Env,
        flagger: Address,
        reason: DisputeReason,
    ) -> Result<(), Error> {
        Self::flag_dispute_internal(&env, flagger, reason, None, None)
    }

    /// Returns the active dispute's metadata (`reason`, `escalation_deadline`,
    /// `escalated`), or `None` when the commitment is not currently `Disputed`
    /// (#444, #449).
    ///
    /// No auth required — read-only view, callable by anyone.
    pub fn get_dispute_context(env: Env) -> Result<Option<DisputeContext>, Error> {
        let _ = Self::load(&env)?;
        Ok(env.storage().instance().get(&DataKey::DisputeContext))
    }

    /// Marks an active dispute as escalated to the configured arbiter once the
    /// negotiation window has strictly passed (`now > escalation_deadline`)
    /// and emits [`DisputeEscalated`] (#444).
    ///
    /// Boundary rule: at `now == escalation_deadline` the negotiation window
    /// is still open and this call refuses with
    /// [`Error::NegotiationWindowNotPassed`]; escalation opens strictly after
    /// it (`escalation_deadline + 1`). Unanimous party resolution via
    /// [`Self::resolve_dispute`] remains allowed even after escalation.
    ///
    /// **Auth**: permissionless — no auth required: escalation is a mechanical
    /// clock transition that moves no funds and changes no party rights beyond
    /// recording that the negotiation window lapsed.
    ///
    /// # Errors
    ///
    /// - [`Error::NotInitialized`] — `initialize` has not run yet.
    /// - [`Error::InvalidState`] — commitment is not in `Disputed`.
    /// - [`Error::ArbiterNotConfigured`] — no arbiter escalation config is set.
    /// - [`Error::NegotiationWindowNotPassed`] — `now <= escalation_deadline`.
    /// - [`Error::DisputeAlreadyEscalated`] — escalation was already recorded.
    pub fn escalate_dispute(env: Env) -> Result<(), Error> {
        let c = Self::load(&env)?;
        let now = env.ledger().timestamp();
        let (arbiter_cfg, mut ctx) = Self::can_escalate_dispute(&env, &c, now)?;
        ctx.escalated = true;
        env.storage().instance().set(&DataKey::DisputeContext, &ctx);
        DisputeEscalated {
            arbiter: arbiter_cfg.arbiter,
            reason: ctx.reason,
            escalated_at: now,
        }
        .publish(&env);
        Ok(())
    }

    /// Issues a binding arbiter ruling on an active dispute once the
    /// negotiation window has strictly passed (`now > escalation_deadline`)
    /// (#444, #449).
    ///
    /// Enforces the per-reason allowed outcome matrix
    /// ([`DisputeReason::allows_outcome`]) and conserves escrowed funds strictly
    /// within the named parties (`buyer` and `cooperative`):
    /// - `Resume`: restores `dispute_pre_status`, transfers 0 tokens.
    /// - `CancelAndRefund`: transitions to `Cancelled`, refunds full escrow
    ///   balance to `buyer`.
    /// - `ForfeitToBuyer`: transitions to `Forfeited`, refunds full escrow
    ///   balance to `buyer`.
    /// - `DefaultToCooperative`: transitions to `Defaulted`, sweeps full escrow
    ///   balance to `cooperative`.
    /// - `SplitFunds`: transitions to `Settled`, transfers `coop_bps / 10_000`
    ///   of the current escrow balance to `cooperative` and the remainder to
    ///   `buyer` (`coop_amount + buyer_amount == balance`).
    /// - `SettleAsAttested`: transitions to `Settled`, paying exactly what
    ///   `settle` would pay on the operator's attestation (#441).
    ///
    /// The escrow balance is the deal's principal only. Arbitration fees and a
    /// bond held under `configure_arbitration` go back to whoever paid them,
    /// and principal parked in a yield pool is withdrawn first.
    ///
    /// `coop_bps` must be `<= 10_000` for `SplitFunds`, and `0` for all other
    /// outcomes. If `escalate_dispute` has not already run for this dispute,
    /// this call emits [`DisputeEscalated`] before applying the ruling and
    /// emitting [`DisputeRuled`].
    ///
    /// **Auth**: requires the configured arbiter's auth
    /// (`arbiter_config.arbiter.require_auth()`).
    ///
    /// # Errors
    ///
    /// - [`Error::NotInitialized`] — `initialize` has not run yet.
    /// - [`Error::InvalidState`] — commitment is not in `Disputed`.
    /// - [`Error::ArbiterNotConfigured`] — no arbiter escalation config is set.
    /// - [`Error::NegotiationWindowNotPassed`] — `now <= escalation_deadline`.
    /// - [`Error::DisallowedDisputeOutcome`] — `outcome` is not allowed for the
    ///   active dispute's `DisputeReason`.
    /// - [`Error::InvalidBps`] — `coop_bps > 10_000` on `SplitFunds`, or
    ///   `coop_bps != 0` on any non-split outcome.
    /// - [`Error::DeliveryNotAttested`] — `SettleAsAttested` on a dispute
    ///   flagged before `Delivered`.
    /// - [`Error::TrancheUnresolved`], [`Error::FxNotResolved`],
    ///   [`Error::FxShortfallUnfunded`], [`Error::FloorTopupUnfunded`],
    ///   [`Error::PegHoldActive`], [`Error::DepegDetected`], or a peg oracle
    ///   error — `SettleAsAttested` while `settle` itself would be refused.
    pub fn arbiter_rule(env: Env, outcome: RulingOutcome, coop_bps: u32) -> Result<(), Error> {
        let mut c = Self::load(&env)?;
        let now = env.ledger().timestamp();
        let (arbiter_cfg, ctx) = Self::can_arbiter_rule_base(&env, &c, now)?;
        Self::validate_ruling(&env, &c, ctx.reason, outcome, coop_bps)?;
        arbiter_cfg.arbiter.require_auth();

        if !ctx.escalated {
            DisputeEscalated {
                arbiter: arbiter_cfg.arbiter.clone(),
                reason: ctx.reason,
                escalated_at: now,
            }
            .publish(&env);
        }

        let (target_status, coop_amount, buyer_amount) =
            Self::apply_ruling(&env, &mut c, outcome, coop_bps)?;

        DisputeRuled {
            arbiter: arbiter_cfg.arbiter,
            reason: ctx.reason,
            outcome,
            target_status,
            coop_amount,
            buyer_amount,
        }
        .publish(&env);
        Ok(())
    }

    /// Configures an optional k-of-n arbiter panel with commit-reveal voting
    /// (#442). One-time, immutable, and only in `Draft`.
    ///
    /// Flagging a dispute then opens three windows in a row: negotiation,
    /// commit, reveal. `dispute_deadline` is pushed out to at least the end of
    /// the reveal window, so the timeout cannot overtake the vote.
    ///
    /// **Auth**: requires both `buyer` and `cooperative` consent.
    ///
    /// # Errors
    ///
    /// - [`Error::NotInitialized`] — `initialize` has not run yet.
    /// - [`Error::InvalidState`] — commitment is not in `Draft`.
    /// - [`Error::ArbiterAlreadyConfigured`] — a panel or a single arbiter was already configured.
    /// - [`Error::InvalidArbiterConfig`] — the panel is empty, larger than
    ///   `MAX_PANEL_ARBITERS`, holds a duplicate or a named party, or
    ///   `threshold` is outside `1..=arbiters.len()`.
    /// - [`Error::InvalidWindow`] — a window is `0` or above `MAX_PANEL_WINDOW_SECS`.
    pub fn configure_arbiter_panel(env: Env, config: PanelConfig) -> Result<(), Error> {
        let c = Self::load(&env)?;
        Self::can_configure_arbiter_panel(&env, &c)?;
        let n = config.arbiters.len();
        if n == 0 || n > MAX_PANEL_ARBITERS || config.threshold == 0 || config.threshold > n {
            return Err(Error::InvalidArbiterConfig);
        }
        for (i, a) in config.arbiters.iter().enumerate() {
            if a == c.buyer
                || a == c.cooperative
                || a == c.warehouse_operator
                || config.arbiters.first_index_of(&a) != Some(i as u32)
            {
                return Err(Error::InvalidArbiterConfig);
            }
        }
        for window in [
            config.negotiation_window_secs,
            config.commit_window_secs,
            config.reveal_window_secs,
        ] {
            if window == 0 || window > MAX_PANEL_WINDOW_SECS {
                return Err(Error::InvalidWindow);
            }
        }
        Self::require_once_each(&[&c.buyer, &c.cooperative]);
        env.storage().instance().set(&DataKey::PanelConfig, &config);
        Ok(())
    }

    /// Returns the configured arbiter panel, if any (#442).
    ///
    /// No auth required — read-only view, callable by anyone.
    pub fn get_panel_config(env: Env) -> Result<Option<PanelConfig>, Error> {
        let _ = Self::load(&env)?;
        Ok(Self::panel_config(&env))
    }

    /// Returns the active dispute's panel windows and ballots, or `None` when
    /// not `Disputed` or no panel is configured (#442).
    ///
    /// No auth required — read-only view, callable by anyone.
    pub fn get_panel_state(env: Env) -> Result<Option<PanelState>, Error> {
        let _ = Self::load(&env)?;
        Ok(env.storage().instance().get(&DataKey::PanelState))
    }

    /// Commits one arbiter's hidden vote for the active dispute (#442). A
    /// commitment is final: it cannot be replaced.
    ///
    /// `commitment` must be [`panel_commitment`] of the vote, or it can never
    /// be revealed.
    ///
    /// **Auth**: `arbiter`, which must be on the panel.
    ///
    /// # Errors
    ///
    /// - [`Error::NotInitialized`] — `initialize` has not run yet.
    /// - [`Error::InvalidState`] — commitment is not in `Disputed`.
    /// - [`Error::ArbiterNotConfigured`] — no panel is configured.
    /// - [`Error::NegotiationWindowNotPassed`] — `now <= commit_opens`.
    /// - [`Error::PanelCommitClosed`] — `now > commit_deadline`.
    /// - [`Error::PanelVoteAlreadyCast`] — this arbiter (or the whole panel) has already committed.
    /// - [`Error::NotAPanelArbiter`] — `arbiter` is not on the panel.
    pub fn commit_panel_vote(
        env: Env,
        arbiter: Address,
        commitment: BytesN<32>,
    ) -> Result<(), Error> {
        let c = Self::load(&env)?;
        let (cfg, mut state) = Self::can_commit_panel_vote(&env, &c, env.ledger().timestamp())?;
        if !cfg.arbiters.contains(&arbiter) {
            return Err(Error::NotAPanelArbiter);
        }
        if state.ballots.iter().any(|b| b.arbiter == arbiter) {
            return Err(Error::PanelVoteAlreadyCast);
        }
        arbiter.require_auth();
        state.ballots.push_back(PanelBallot {
            arbiter: arbiter.clone(),
            commitment: commitment.clone(),
            vote: Vec::new(&env),
        });
        env.storage().instance().set(&DataKey::PanelState, &state);
        PanelVoteCommitted {
            arbiter,
            commitment,
        }
        .publish(&env);
        Ok(())
    }

    /// Opens one arbiter's committed vote (#442). The vote must be one the
    /// dispute's reason allows; an invalid vote cannot be revealed and so
    /// never counts.
    ///
    /// **Auth**: `arbiter`, which must be on the panel.
    ///
    /// # Errors
    ///
    /// - [`Error::NotInitialized`] — `initialize` has not run yet.
    /// - [`Error::InvalidState`] — commitment is not in `Disputed`.
    /// - [`Error::ArbiterNotConfigured`] — no panel is configured.
    /// - [`Error::PanelRevealNotOpen`] — `now <= commit_deadline`.
    /// - [`Error::PanelRevealClosed`] — `now > reveal_deadline`.
    /// - [`Error::NotAPanelArbiter`] — `arbiter` is not on the panel.
    /// - [`Error::PanelVoteNotCommitted`] — `arbiter` never committed.
    /// - [`Error::PanelVoteAlreadyCast`] — this vote (or every vote) is already revealed.
    /// - [`Error::PanelCommitmentMismatch`] — vote and salt do not match the commitment.
    /// - [`Error::DisallowedDisputeOutcome`], [`Error::InvalidBps`],
    ///   [`Error::DeliveryNotAttested`] — the vote is not a valid ruling here;
    ///   see [`Self::arbiter_rule`].
    pub fn reveal_panel_vote(
        env: Env,
        arbiter: Address,
        vote: PanelVote,
        salt: BytesN<32>,
    ) -> Result<(), Error> {
        let c = Self::load(&env)?;
        let (cfg, mut state) = Self::can_reveal_panel_vote(&env, &c, env.ledger().timestamp())?;
        if !cfg.arbiters.contains(&arbiter) {
            return Err(Error::NotAPanelArbiter);
        }
        let Some(index) = state.ballots.iter().position(|b| b.arbiter == arbiter) else {
            return Err(Error::PanelVoteNotCommitted);
        };
        let mut ballot = state.ballots.get_unchecked(index as u32);
        if !ballot.vote.is_empty() {
            return Err(Error::PanelVoteAlreadyCast);
        }
        let expected = panel_commitment(
            &env,
            &env.current_contract_address(),
            &arbiter,
            state.commit_deadline,
            vote,
            &salt,
        );
        if expected != ballot.commitment {
            return Err(Error::PanelCommitmentMismatch);
        }
        Self::validate_vote(&c, Self::dispute_reason(&env), vote.outcome, vote.coop_bps)?;
        arbiter.require_auth();
        ballot.vote.push_back(vote);
        state.ballots.set(index as u32, ballot);
        env.storage().instance().set(&DataKey::PanelState, &state);
        PanelVoteRevealed {
            arbiter,
            outcome: vote.outcome,
            coop_bps: vote.coop_bps,
        }
        .publish(&env);
        Ok(())
    }

    /// Counts the revealed votes and applies the panel's ruling (#442).
    ///
    /// Callable after `reveal_deadline`, or as soon as the commit window is
    /// over and every committed vote is revealed. An outcome wins with at
    /// least `threshold` matching votes and strictly more than any other.
    /// Without a winner nothing changes: the timeout
    /// ([`Self::expire_dispute_window`]) ends the dispute as if there were no
    /// panel. With one, the timeout is refused until this call has run.
    ///
    /// **Auth**: permissionless — no auth required: the result is fixed by the
    /// revealed votes, whoever submits it.
    ///
    /// # Errors
    ///
    /// - [`Error::NotInitialized`] — `initialize` has not run yet.
    /// - [`Error::InvalidState`] — commitment is not in `Disputed`.
    /// - [`Error::ArbiterNotConfigured`] — no panel is configured.
    /// - [`Error::PanelVotingOpen`] — a vote can still be cast or revealed.
    /// - [`Error::PanelNoRuling`] — no outcome won, or the winning
    ///   `SettleAsAttested` cannot be applied because `settle` would be refused.
    pub fn tally_panel(env: Env) -> Result<(), Error> {
        let mut c = Self::load(&env)?;
        let (vote, votes) = Self::can_tally_panel(&env, &c, env.ledger().timestamp())?;
        let reason = Self::dispute_reason(&env);
        let (target_status, coop_amount, buyer_amount) =
            Self::apply_ruling(&env, &mut c, vote.outcome, vote.coop_bps)?;
        PanelRuled {
            reason,
            outcome: vote.outcome,
            votes,
            target_status,
            coop_amount,
            buyer_amount,
        }
        .publish(&env);
        Ok(())
    }

    /// Anchors an additional 32-byte evidence digest on chain while the
    /// commitment is in `Status::Disputed` (#445).
    ///
    /// Only the 32-byte hash (e.g. SHA-256 of an off-chain evidence bundle) is
    /// recorded on chain; raw documents stay off-chain so PII remains erasable
    /// under NDPA. Total anchored digests across the commitment are capped at
    /// `MAX_DISPUTE_EVIDENCE`.
    ///
    /// **Auth**: any one named party (`caller.require_auth()`; `caller` must
    /// equal `buyer`, `cooperative`, or `warehouse_operator`).
    /// **Precondition**: commitment must be in `Disputed`, `caller` must be a
    /// named party, and fewer than `MAX_DISPUTE_EVIDENCE` digests anchored.
    ///
    /// # Errors
    ///
    /// - [`Error::NotInitialized`] — `initialize` has not run yet.
    /// - [`Error::InvalidState`] — commitment is not in `Disputed`.
    /// - [`Error::NotAParty`] — `caller` is not the buyer, cooperative, or warehouse operator.
    /// - [`Error::EvidenceCapReached`] — `MAX_DISPUTE_EVIDENCE` digests have already been anchored.
    pub fn add_evidence(env: Env, caller: Address, evidence_hash: BytesN<32>) -> Result<(), Error> {
        let c = Self::load(&env)?;
        Self::can_add_evidence(&env, &c, &caller)?;
        caller.require_auth();
        Self::append_evidence(&env, caller, evidence_hash)?;
        Ok(())
    }

    /// Returns all dispute evidence digests anchored on chain for this
    /// commitment (#445). Returns an empty vector if none have been added yet.
    ///
    /// No auth required — read-only view, callable by anyone.
    pub fn get_dispute_evidence(env: Env) -> Result<Vec<DisputeEvidence>, Error> {
        let _ = Self::load(&env)?;
        Ok(Self::load_evidence(&env))
    }

    /// Resolves a dispute by unanimous consent — **all three** named
    /// parties' auth, not a majority or any single one, since resuming
    /// is the mirror of `flag_dispute`'s unilateral freeze and shouldn't
    /// itself be unilateral. Restores `status` to exactly whatever it
    /// was the moment `flag_dispute` ran. If arbitration was initiated or
    /// accepted before this early settlement, escrowed arbitration fees are
    /// refunded to the parties who paid them and any posted arbiter bond is
    /// returned to the arbiter (#446).
    ///
    /// **Deadline-free on purpose**: unlike `expire_dispute_window`, this
    /// carries no `dispute_deadline` check at all, so it stays callable in
    /// the deadline second itself and after it. Unanimous consent is the
    /// only gate — the timeout exists to break a deadlock, never to take
    /// the decision away from three parties who have already agreed.
    ///
    /// **Auth**: all three named parties (`buyer`, `cooperative`, `warehouse_operator`),
    /// deduplicated — a single address holding multiple roles only signs once.
    /// **Precondition**: commitment must be in `Disputed`.
    /// **State changes**: restores `status` to `dispute_pre_status`; clears `dispute_pre_status`,
    /// `dispute_deadline`, and any active arbitration state.
    ///
    /// # Errors
    ///
    /// - [`Error::NotInitialized`] — `initialize` has not run yet.
    /// - [`Error::InvalidState`] — commitment is not in `Disputed`.
    pub fn resolve_dispute(env: Env) -> Result<(), Error> {
        let mut c = Self::load(&env)?;
        Self::can_resolve_dispute(&c)?;
        Self::require_once_each(&[&c.buyer, &c.cooperative, &c.warehouse_operator]);

        let arb = Self::load_arbitration(&env);
        let restored = c.dispute_pre_status;
        c.dispute_pre_status = Status::Draft;
        c.dispute_deadline = 0;
        Self::clear_dispute_records(&env);
        if arb.phase != ArbitrationPhase::None {
            Self::save_arbitration(&env, &ArbitrationState::inactive());
        }
        Self::set_status(&env, &mut c, restored);
        Self::save(&env, &c);

        if arb.phase != ArbitrationPhase::None {
            Self::refund_arbitration_on_early_exit(&env, &c, &arb);
        }
        DisputeEnded {
            outcome: DisputeOutcome::Resolved,
            restored,
        }
        .publish(&env);
        Ok(())
    }

    /// Terminates a disputed commitment by dividing the remaining escrow
    /// balance between the cooperative and the buyer according to an agreed
    /// basis-point split (`cooperative_bps` out of `10_000`) (#443).
    ///
    /// Rounding rule: the cooperative receives
    /// `floor(escrow_balance * cooperative_bps / 10_000)` and the buyer
    /// receives `escrow_balance - cooperative_amount`, so every remaining
    /// escrow stroop is strictly conserved and any 1-stroop floor remainder
    /// goes to the buyer (matching `settle`). Already-claimed advances are
    /// never clawed back.
    ///
    /// If arbitration fees or an arbiter no-show bond were escrowed before
    /// the parties agreed to this split (#446), the fees are refunded to the
    /// parties who paid them and the bond is returned to the arbiter — those
    /// arbitration funds are segregated from `escrow_balance` and are never
    /// folded into the split.
    ///
    /// **Auth**: buyer and cooperative (`require_once_each(&[&c.buyer, &c.cooperative])`).
    /// **Precondition**: commitment must be in `Disputed` and `cooperative_bps <= 10_000`.
    /// **State changes**: transitions to terminal `Status::SettledBySplit`;
    /// clears dispute and active arbitration state; transfers split payouts.
    ///
    /// # Errors
    ///
    /// - [`Error::NotInitialized`] — `initialize` has not run yet.
    /// - [`Error::InvalidState`] — commitment is not in `Disputed`.
    /// - [`Error::InvalidBps`] — `cooperative_bps` exceeds `10_000`.
    pub fn resolve_dispute_split(env: Env, cooperative_bps: u32) -> Result<(), Error> {
        let mut c = Self::load(&env)?;
        Self::can_resolve_dispute_split(&c)?;
        if cooperative_bps > 10_000 {
            return Err(Error::InvalidBps);
        }
        Self::require_once_each(&[&c.buyer, &c.cooperative]);

        let arb = Self::load_arbitration(&env);
        Self::execute_split_settlement(
            &env,
            &mut c,
            cooperative_bps,
            DisputeOutcome::Split,
            &arb,
            false,
        );
        Ok(())
    }

    /// The dispute-side escape hatch, same shape as
    /// `expire_remainder_window`/`expire_fx_shortfall_window`:
    /// permissionless, deadline-gated. If the three parties can't reach
    /// the unanimous consent `resolve_dispute` requires before
    /// `dispute_deadline`, this restores the pre-dispute status so the freeze
    /// can't become permanent. If arbitration fees were partially or fully
    /// funded without an arbiter accepting before expiry, those fees are
    /// refunded to the parties who paid them (#446). While an arbiter has
    /// accepted and holds an active bond (`ArbitrationPhase::Accepted`), this
    /// call refuses with `Error::ArbitrationActive` until the arbiter rules,
    /// the parties settle, or `forfeit_arbiter_bond` runs after
    /// `ruling_deadline`.
    ///
    /// Deadline-**exclusive**: `now > dispute_deadline` is required, so in
    /// the deadline second itself this still refuses with
    /// `DisputeWindowNotPassed` while `resolve_dispute` remains available.
    ///
    /// **Auth**: none — permissionless.
    /// **Precondition**: commitment must be in `Disputed`, no accepted
    /// arbitration active, and `now > dispute_deadline`.
    /// **State changes**: restores `status` to `dispute_pre_status`; clears
    /// `dispute_pre_status`, `dispute_deadline`, and any unaccepted arbitration
    /// funding; increments `dispute_count`.
    ///
    /// # Errors
    ///
    /// - [`Error::NotInitialized`] — `initialize` has not run yet.
    /// - [`Error::InvalidState`] — commitment is not in `Disputed`.
    /// - [`Error::ArbitrationActive`] — an accepted arbiter holds an active bond.
    /// - [`Error::DisputeWindowNotPassed`] — `dispute_deadline` has not strictly passed yet.
    /// - [`Error::PanelRulingPending`] — the arbiter panel reached a ruling; call `tally_panel`.
    pub fn expire_dispute_window(env: Env) -> Result<(), Error> {
        let mut c = Self::load(&env)?;
        Self::can_expire_dispute_window(&env, &c, env.ledger().timestamp())?;

        let arb = Self::load_arbitration(&env);
        let restored = c.dispute_pre_status;
        c.dispute_pre_status = Status::Draft;
        c.dispute_deadline = 0;
        c.dispute_count += 1;
        Self::clear_dispute_records(&env);
        if arb.phase != ArbitrationPhase::None {
            Self::save_arbitration(&env, &ArbitrationState::inactive());
        }
        Self::set_status(&env, &mut c, restored);
        Self::save(&env, &c);

        if arb.phase != ArbitrationPhase::None {
            Self::refund_arbitration_on_early_exit(&env, &c, &arb);
        }
        DisputeEnded {
            outcome: DisputeOutcome::Expired,
            restored,
        }
        .publish(&env);
        Ok(())
    }

    /// Configures optional on-chain arbitration parameters (`arbiter`, fee,
    /// buyer/cooperative fee split, no-show bond, and ruling window) once in
    /// `Status::Draft` before funds are locked (#446).
    ///
    /// One-time and immutable once recorded. Commitments that do not call
    /// this operate without an arbiter and pay zero arbitration storage cost.
    ///
    /// **Auth**: buyer and cooperative (`require_once_each(&[&c.buyer, &c.cooperative])`).
    /// **Precondition**: commitment must be in `Draft`, arbitration not yet
    /// configured, and all `ArbiterConfig` bounds valid.
    ///
    /// # Errors
    ///
    /// - [`Error::NotInitialized`] — `initialize` has not run yet.
    /// - [`Error::InvalidState`] — commitment is not in `Draft`.
    /// - [`Error::ArbiterAlreadyConfigured`] — arbitration was already configured.
    /// - [`Error::InvalidArbiterConfig`] — invalid fee/bond amount, `buyer_fee_bps > 10_000`, `ruling_window_secs == 0`, or `arbiter` equals `buyer` or `cooperative`.
    pub fn configure_arbitration(env: Env, config: ArbiterConfig) -> Result<(), Error> {
        let c = Self::load(&env)?;
        Self::can_configure_arbitration(&env, &c)?;
        if config.fee_amount < 0
            || config.fee_amount > MAX_TOTAL_AMOUNT
            || config.bond_amount < 0
            || config.bond_amount > MAX_TOTAL_AMOUNT
            || config.buyer_fee_bps > 10_000
            || config.ruling_window_secs == 0
            || config.arbiter == c.buyer
            || config.arbiter == c.cooperative
        {
            return Err(Error::InvalidArbiterConfig);
        }
        Self::require_once_each(&[&c.buyer, &c.cooperative]);

        env.storage()
            .instance()
            .set(&DataKey::ArbiterConfig, &config);
        ArbiterConfigured {
            arbiter: config.arbiter,
            fee_amount: config.fee_amount,
            buyer_fee_bps: config.buyer_fee_bps,
            bond_amount: config.bond_amount,
            ruling_window_secs: config.ruling_window_secs,
        }
        .publish(&env);
        Ok(())
    }

    /// Returns the configured [`ArbiterConfig`], if `configure_arbitration` has run (#446).
    ///
    /// No auth required — read-only view, callable by anyone.
    pub fn get_arbiter_config(env: Env) -> Result<Option<ArbiterConfig>, Error> {
        let _ = Self::load(&env)?;
        Ok(env.storage().instance().get(&DataKey::ArbiterConfig))
    }

    /// Returns the current [`ArbitrationState`] for this commitment (#446).
    /// Returns an inactive state (`ArbitrationPhase::None`, zeroed amounts)
    /// when no arbitration is active.
    ///
    /// No auth required — read-only view, callable by anyone.
    pub fn get_arbitration_state(env: Env) -> Result<ArbitrationState, Error> {
        let _ = Self::load(&env)?;
        Ok(Self::load_arbitration(&env))
    }

    /// Funds `payer`'s agreed share of the arbiter fee while `Disputed` (#446).
    ///
    /// Buyer's share is `floor(fee_amount * buyer_fee_bps / 10_000)` and
    /// cooperative's share is `fee_amount - buyer_share`, so the two shares
    /// sum to `fee_amount` with zero rounding dust. If one party's share is 0,
    /// funding the non-zero share satisfies the full fee immediately; if both
    /// shares are 0, either party calling this opens the case for arbiter
    /// acceptance. Once both shares are funded, `phase` transitions to
    /// `ArbitrationPhase::FeeFunded`.
    ///
    /// **Auth**: `payer.require_auth()` (`payer` must be `buyer` or `cooperative`).
    /// **Precondition**: commitment must be in `Disputed`, `ArbiterConfig` set,
    /// `payer` is `buyer` or `cooperative`, and `payer`'s share is not already funded.
    ///
    /// # Errors
    ///
    /// - [`Error::NotInitialized`] — `initialize` has not run yet.
    /// - [`Error::InvalidState`] — commitment is not in `Disputed`.
    /// - [`Error::ArbiterNotConfigured`] — no `ArbiterConfig` was set.
    /// - [`Error::NotAParty`] — `payer` is neither `buyer` nor `cooperative`.
    /// - [`Error::ArbiterFeeAlreadyFunded`] — `payer`'s share (or the full fee) is already funded.
    pub fn fund_arbiter_fee(env: Env, payer: Address) -> Result<(), Error> {
        let c = Self::load(&env)?;
        Self::can_fund_arbiter_fee(&env, &c, &payer)?;
        let cfg: ArbiterConfig = env
            .storage()
            .instance()
            .get(&DataKey::ArbiterConfig)
            .ok_or(Error::ArbiterNotConfigured)?;
        payer.require_auth();

        let buyer_share = Self::bps_amount(cfg.fee_amount, cfg.buyer_fee_bps);
        let coop_share = cfg.fee_amount - buyer_share;

        let mut arb = Self::load_arbitration(&env);
        let amount = if c.buyer == c.cooperative {
            let mut due = 0i128;
            if !arb.buyer_fee_funded {
                arb.buyer_fee_funded = true;
                arb.buyer_fee_paid = buyer_share;
                due += buyer_share;
            }
            if !arb.cooperative_fee_funded {
                arb.cooperative_fee_funded = true;
                arb.cooperative_fee_paid = coop_share;
                due += coop_share;
            }
            due
        } else if payer == c.buyer {
            arb.buyer_fee_funded = true;
            arb.buyer_fee_paid = buyer_share;
            if coop_share == 0 {
                arb.cooperative_fee_funded = true;
            }
            buyer_share
        } else {
            arb.cooperative_fee_funded = true;
            arb.cooperative_fee_paid = coop_share;
            if buyer_share == 0 {
                arb.buyer_fee_funded = true;
            }
            coop_share
        };

        let fully_funded = arb.buyer_fee_funded && arb.cooperative_fee_funded;
        arb.phase = if fully_funded {
            ArbitrationPhase::FeeFunded
        } else {
            ArbitrationPhase::Funding
        };

        // Effects before interaction — see `lock`'s comment for why.
        Self::save_arbitration(&env, &arb);

        if amount != 0 {
            token::Client::new(&env, &c.token).transfer(
                &payer,
                env.current_contract_address(),
                &amount,
            );
        }
        ArbiterFeeFunded {
            payer,
            amount,
            fully_funded,
        }
        .publish(&env);
        Ok(())
    }

    /// Configured arbiter accepts a fee-funded dispute and posts the no-show
    /// bond, opening `ruling_deadline = now + ruling_window_secs` (#446).
    ///
    /// Also extends `Commitment::dispute_deadline` to at least `ruling_deadline`
    /// so the dispute freeze cannot expire before the arbiter's ruling window
    /// closes.
    ///
    /// **Auth**: configured arbiter (`config.arbiter.require_auth()`).
    /// **Precondition**: commitment must be in `Disputed`, `ArbiterConfig` set,
    /// and `phase == ArbitrationPhase::FeeFunded`.
    ///
    /// # Errors
    ///
    /// - [`Error::NotInitialized`] — `initialize` has not run yet.
    /// - [`Error::InvalidState`] — commitment is not in `Disputed`.
    /// - [`Error::ArbiterNotConfigured`] — no `ArbiterConfig` was set.
    /// - [`Error::ArbiterFeeNotFunded`] — full arbiter fee has not yet been funded.
    /// - [`Error::ArbitrationAlreadyAccepted`] — arbiter has already accepted.
    pub fn accept_arbitration(env: Env) -> Result<(), Error> {
        let mut c = Self::load(&env)?;
        Self::can_accept_arbitration(&env, &c)?;
        let cfg: ArbiterConfig = env
            .storage()
            .instance()
            .get(&DataKey::ArbiterConfig)
            .ok_or(Error::ArbiterNotConfigured)?;
        cfg.arbiter.require_auth();

        let ruling_deadline = env.ledger().timestamp() + cfg.ruling_window_secs;
        let mut arb = Self::load_arbitration(&env);
        arb.phase = ArbitrationPhase::Accepted;
        arb.bond_held = cfg.bond_amount;
        arb.ruling_deadline = ruling_deadline;

        // Effects before interaction.
        if ruling_deadline > c.dispute_deadline {
            c.dispute_deadline = ruling_deadline;
            Self::save(&env, &c);
        }
        Self::save_arbitration(&env, &arb);

        if cfg.bond_amount != 0 {
            token::Client::new(&env, &c.token).transfer(
                &cfg.arbiter,
                env.current_contract_address(),
                &cfg.bond_amount,
            );
        }
        ArbiterAccepted {
            arbiter: cfg.arbiter,
            bond_amount: cfg.bond_amount,
            ruling_deadline,
        }
        .publish(&env);
        Ok(())
    }

    /// Configured arbiter issues a binding partial-split ruling within
    /// `ruling_deadline`, receiving the escrowed fee plus their returned
    /// no-show bond and dividing the remaining escrow balance between the
    /// cooperative and buyer (#443, #446).
    ///
    /// Deadline-**inclusive**: `now <= ruling_deadline` is accepted; strictly
    /// after `ruling_deadline` returns `Error::RulingWindowPassed` (the exact
    /// complement of `forfeit_arbiter_bond`).
    ///
    /// **Auth**: configured arbiter (`config.arbiter.require_auth()`).
    /// **Precondition**: commitment must be in `Disputed`, arbitration
    /// accepted (`ArbitrationPhase::Accepted`), `now <= ruling_deadline`, and
    /// `cooperative_bps <= 10_000`.
    /// **State changes**: transitions to terminal `Status::SettledBySplit`;
    /// clears dispute and arbitration state; pays arbiter (`fee + bond`) and
    /// splits remaining escrow balance.
    ///
    /// # Errors
    ///
    /// - [`Error::NotInitialized`] — `initialize` has not run yet.
    /// - [`Error::InvalidState`] — commitment is not in `Disputed`.
    /// - [`Error::ArbiterNotConfigured`] — no `ArbiterConfig` was set.
    /// - [`Error::ArbitrationNotAccepted`] — arbiter has not accepted.
    /// - [`Error::RulingWindowPassed`] — `ruling_deadline` has strictly passed.
    /// - [`Error::InvalidBps`] — `cooperative_bps` exceeds `10_000`.
    pub fn arbiter_rule_split(env: Env, cooperative_bps: u32) -> Result<(), Error> {
        let mut c = Self::load(&env)?;
        Self::can_arbiter_rule_split(&env, &c, env.ledger().timestamp())?;
        if cooperative_bps > 10_000 {
            return Err(Error::InvalidBps);
        }
        let cfg: ArbiterConfig = env
            .storage()
            .instance()
            .get(&DataKey::ArbiterConfig)
            .ok_or(Error::ArbiterNotConfigured)?;
        cfg.arbiter.require_auth();

        let arb = Self::load_arbitration(&env);
        Self::execute_split_settlement(
            &env,
            &mut c,
            cooperative_bps,
            DisputeOutcome::Arbitrated,
            &arb,
            true,
        );
        Ok(())
    }

    /// Forfeits an absent arbiter's no-show bond once `ruling_deadline` has
    /// strictly passed (`now > ruling_deadline`) (#446).
    ///
    /// Refunds each party's paid arbitration fee in full and splits the
    /// arbiter's bond 50/50 between the buyer and cooperative
    /// (`cooperative_bond = bond_held / 2`, `buyer_bond = bond_held - cooperative_bond`,
    /// so every bond stroop is strictly conserved). Clears arbitration state
    /// while leaving the commitment in `Status::Disputed` so the parties can
    /// settle via `resolve_dispute_split`, unanimously resume via
    /// `resolve_dispute`, or let `expire_dispute_window` restore the
    /// pre-dispute status.
    ///
    /// **Auth**: none — permissionless.
    /// **Precondition**: commitment must be in `Disputed`, arbitration
    /// accepted (`ArbitrationPhase::Accepted`), and `now > ruling_deadline`.
    ///
    /// # Errors
    ///
    /// - [`Error::NotInitialized`] — `initialize` has not run yet.
    /// - [`Error::InvalidState`] — commitment is not in `Disputed`.
    /// - [`Error::ArbiterNotConfigured`] — no `ArbiterConfig` was set.
    /// - [`Error::ArbitrationNotAccepted`] — arbiter has not accepted.
    /// - [`Error::RulingWindowNotPassed`] — `now <= ruling_deadline`.
    pub fn forfeit_arbiter_bond(env: Env) -> Result<(), Error> {
        let c = Self::load(&env)?;
        Self::can_forfeit_arbiter_bond(&env, &c, env.ledger().timestamp())?;
        let cfg: ArbiterConfig = env
            .storage()
            .instance()
            .get(&DataKey::ArbiterConfig)
            .ok_or(Error::ArbiterNotConfigured)?;
        let arb = Self::load_arbitration(&env);

        let buyer_fee_refund = arb.buyer_fee_paid;
        let cooperative_fee_refund = arb.cooperative_fee_paid;
        let cooperative_bond = arb.bond_held / 2;
        let buyer_bond = arb.bond_held - cooperative_bond;

        // Effects before interaction.
        Self::save_arbitration(&env, &ArbitrationState::inactive());

        let token_client = token::Client::new(&env, &c.token);
        let contract_addr = env.current_contract_address();
        if buyer_fee_refund != 0 {
            token_client.transfer(&contract_addr, &c.buyer, &buyer_fee_refund);
            Payout {
                reason: symbol_short!("fee_ref"),
                to: c.buyer.clone(),
                amount: buyer_fee_refund,
            }
            .publish(&env);
        }
        if cooperative_fee_refund != 0 {
            token_client.transfer(&contract_addr, &c.cooperative, &cooperative_fee_refund);
            Payout {
                reason: symbol_short!("fee_ref"),
                to: c.cooperative.clone(),
                amount: cooperative_fee_refund,
            }
            .publish(&env);
        }
        if buyer_bond != 0 {
            token_client.transfer(&contract_addr, &c.buyer, &buyer_bond);
            Payout {
                reason: symbol_short!("bond_forf"),
                to: c.buyer.clone(),
                amount: buyer_bond,
            }
            .publish(&env);
        }
        if cooperative_bond != 0 {
            token_client.transfer(&contract_addr, &c.cooperative, &cooperative_bond);
            Payout {
                reason: symbol_short!("bond_forf"),
                to: c.cooperative.clone(),
                amount: cooperative_bond,
            }
            .publish(&env);
        }
        ArbiterBondForfeited {
            arbiter: cfg.arbiter,
            buyer_bond,
            cooperative_bond,
            buyer_fee_refund,
            cooperative_fee_refund,
        }
        .publish(&env);
        Ok(())
    }

    // # Errors
    //
    // - [`Error::NotInitialized`] — `initialize` has not run yet.
    // - [`Error::InvalidState`] — commitment is not in `Draft`.
    // - [`Error::DepegAlreadyConfigured`] — already configured.
    // - [`Error::InvalidDepegConfig`] — see that variant.
    /// Agrees the optional depeg circuit breaker (#417, PRD §16.3): the
    /// oracle feed for the settlement token, its peg, the deviation that
    /// counts as a depeg, the longest settlement may wait in a peg hold,
    /// and the loss-allocation rule applied if the hold runs out. Requires
    /// both the buyer's and the cooperative's auth (two-party consent), in
    /// `Draft` only, once — the rule is agreed up front, before any money
    /// is escrowed, and has no setter or admin override afterwards.
    pub fn configure_depeg_breaker(env: Env, config: DepegConfig) -> Result<(), Error> {
        let c = Self::load(&env)?;
        Self::can_configure_depeg_breaker(&env, &c)?;
        config.asset()?;
        if config.max_age_secs == 0
            || config.peg_price <= 0
            || !(1..=10_000).contains(&config.depeg_threshold_bps)
            || !(1..=MAX_PEG_HOLD_SECS).contains(&config.max_hold_secs)
            || config.buyer_loss_share_bps > 10_000
            || config.oracle_contract == c.token
            || config.oracle_contract == env.current_contract_address()
        {
            return Err(Error::InvalidDepegConfig);
        }
        Self::require_once_each(&[&c.buyer, &c.cooperative]);

        env.storage().instance().set(&DataKey::DepegConfig, &config);
        DepegBreakerConfigured {
            oracle_contract: config.oracle_contract,
            peg_price: config.peg_price,
            depeg_threshold_bps: config.depeg_threshold_bps,
            max_hold_secs: config.max_hold_secs,
            buyer_loss_share_bps: config.buyer_loss_share_bps,
        }
        .publish(&env);
        Ok(())
    }

    /// The depeg circuit breaker, if `configure_depeg_breaker` set one. No
    /// auth required — read-only view.
    pub fn get_depeg_config(env: Env) -> Result<Option<DepegConfig>, Error> {
        let _ = Self::load(&env)?;
        Ok(env.storage().instance().get(&DataKey::DepegConfig))
    }

    /// The commitment's peg hold, if `check_peg` ever opened one. No auth
    /// required — read-only view.
    pub fn get_peg_hold(env: Env) -> Result<Option<PegHold>, Error> {
        let _ = Self::load(&env)?;
        Ok(env.storage().instance().get(&DataKey::PegHold))
    }

    // # Errors
    //
    // - [`Error::NotInitialized`] — `initialize` has not run yet.
    // - [`Error::InvalidState`] — commitment is not in `Delivered`.
    // - [`Error::DepegNotConfigured`] — no depeg circuit breaker agreed.
    /// Reads the settlement token's price and opens or closes the peg hold
    /// (#417). Permissionless — no auth required: it records an oracle fact
    /// and moves nothing, the same reasoning as `refresh_fx_quote_status`.
    ///
    /// - No hold yet, token off its peg — or the oracle cannot be read at
    ///   all — opens the hold until `now + max_hold_secs` (`PegHoldEntered`).
    ///   An unreadable oracle opens one too, so a dead feed delays
    ///   settlement by at most the hold rather than forever.
    /// - Hold open, fresh quote back inside the band: closes it
    ///   (`PegHoldRecovered`) — the oracle-driven exit.
    /// - Hold open, still off its peg: records the latest price for the
    ///   loss-allocation rule. The expiry never moves.
    /// - Anything else changes nothing. A commitment gets one hold only, so
    ///   the total delay a depeg can add to settlement is `max_hold_secs`.
    ///
    /// The hold is a record beside the status, not a `Status` variant, for
    /// the reason `refresh_fx_quote_status` gives: it gates one step of
    /// settlement, and the commitment is still `Delivered` throughout.
    pub fn check_peg(env: Env) -> Result<(), Error> {
        let c = Self::load(&env)?;
        Self::can_check_peg(&env, &c)?;
        let cfg: DepegConfig = env
            .storage()
            .instance()
            .get(&DataKey::DepegConfig)
            .ok_or(Error::DepegNotConfigured)?;
        let quote =
            Self::read_sep40_rate(&env, &cfg.oracle_contract, &cfg.asset()?, cfg.max_age_secs)
                .ok()
                .map(|q| q.price);
        let hold: Option<PegHold> = env.storage().instance().get(&DataKey::PegHold);
        match (hold, quote) {
            (None, Some(price)) if cfg.on_peg(price) => {}
            (None, observed) => {
                let now = env.ledger().timestamp();
                let hold = PegHold {
                    started_at: now,
                    expires_at: now.saturating_add(cfg.max_hold_secs),
                    observed_price: observed.unwrap_or(0),
                    active: true,
                };
                env.storage().instance().set(&DataKey::PegHold, &hold);
                PegHoldEntered {
                    price: hold.observed_price,
                    expires_at: hold.expires_at,
                }
                .publish(&env);
            }
            (Some(mut hold), Some(price)) if hold.active => {
                if cfg.on_peg(price) {
                    hold.active = false;
                    hold.observed_price = 0;
                    env.storage().instance().set(&DataKey::PegHold, &hold);
                    PegHoldRecovered { price }.publish(&env);
                } else if hold.observed_price != price {
                    hold.observed_price = price;
                    env.storage().instance().set(&DataKey::PegHold, &hold);
                }
            }
            (Some(_), _) => {}
        }
        Ok(())
    }

    // **Off by default.** A commitment that never calls this keeps exact
    // Rung 1 behaviour: nothing is ever supplied anywhere and every payout
    // path moves the same amounts as before. Agreed before `lock` because the
    // deposit is what gets supplied, and the buyer must know what happens to
    // it before handing it over.
    //
    // Once configured, `lock` supplies the part of the deposit not needed
    // before the next tranche — the deposit minus tranche 1, capped at
    // `max_utilisation_bps` of the deposit. Funds come back just in time: a
    // tranche claim or reclaim withdraws whatever its payout lacks, and every
    // terminal path unwinds the whole position, pays principal by the path's
    // existing rules, and distributes the yield per `recipient` (emitting
    // `YieldDistributed`). A payout the pool cannot fund is queued as a
    // `PendingWithdrawal` instead of failing (see `retry_withdrawal`).
    //
    // # Errors
    //
    // - [`Error::NotInitialized`] — `initialize` has not run yet.
    // - [`Error::InvalidState`] — commitment is not in `Draft`.
    // - [`Error::YieldAlreadyConfigured`] — already configured.
    // - [`Error::InvalidYieldConfig`] — see that variant.
    /// Fixes the optional yield strategy for the idle deposit (#429), the
    /// yield distribution policy (#430) and the pool-insolvency loss-bearer
    /// rule (#431). Requires both the buyer's and the cooperative's auth
    /// (two-party consent), in `Draft` only, once.
    pub fn configure_yield(env: Env, config: YieldConfig) -> Result<(), Error> {
        let c = Self::load(&env)?;
        Self::can_configure_yield(&env, &c)?;
        let split_ok = match config.recipient {
            YieldRecipient::Split(bps) => bps <= 10_000,
            YieldRecipient::Buyer | YieldRecipient::Cooperative => true,
        };
        if config.max_utilisation_bps == 0
            || config.max_utilisation_bps > 10_000
            || !split_ok
            || config.pool == c.token
            || config.pool == env.current_contract_address()
        {
            return Err(Error::InvalidYieldConfig);
        }
        Self::require_once_each(&[&c.buyer, &c.cooperative]);

        env.storage().instance().set(&DataKey::YieldConfig, &config);
        YieldConfigured {
            pool: config.pool,
            max_utilisation_bps: config.max_utilisation_bps,
            recipient: config.recipient,
            loss_bearer: config.loss_bearer,
        }
        .publish(&env);
        Ok(())
    }

    /// The yield strategy, if `configure_yield` set one. No auth required —
    /// read-only view.
    pub fn get_yield_config(env: Env) -> Result<Option<YieldConfig>, Error> {
        let _ = Self::load(&env)?;
        Ok(env.storage().instance().get(&DataKey::YieldConfig))
    }

    /// The yield accounting: principal in the pool, undistributed yield, the
    /// pending-withdrawal queue, and running totals (#429, #431). No auth
    /// required — read-only view.
    pub fn get_yield_state(env: Env) -> Result<YieldState, Error> {
        let _ = Self::load(&env)?;
        Ok(Self::load_yield(&env))
    }

    // On a terminal commitment it also unwinds whatever is still in the pool;
    // if the pool reports less than the principal supplied (insolvency), the
    // difference is written off against the owed legs per the agreed
    // `LossBearer` before anything is paid; once every pending payout is
    // settled, any late-returning yield is distributed per the policy.
    // Pending payouts are paid oldest first; a partial return pays as much
    // as it covers and leaves the rest queued.
    //
    // # Errors
    //
    // - [`Error::NotInitialized`] — `initialize` has not run yet.
    // - [`Error::YieldNotConfigured`] — no yield strategy was ever agreed.
    // - [`Error::NoPendingWithdrawal`] — nothing is queued and no terminal
    //   funds remain in the pool.
    /// Retries every payout queued because the lending pool could not return
    /// funds in time (#431). Permissionless — no auth required: it only ever
    /// pays parties what was already recorded as owed to them, so anyone (a
    /// keeper, the API, the payee) may push it through. No status gate:
    /// pending payouts stay collectable in every status, terminal included.
    pub fn retry_withdrawal(env: Env) -> Result<(), Error> {
        let c = Self::load(&env)?;
        Self::can_retry_withdrawal(&env, &c)?;
        let cfg = Self::yield_config(&env).ok_or(Error::YieldNotConfigured)?;
        let mut ys = Self::load_yield(&env);
        if TERMINAL.contains(&c.status) {
            Self::realize_pool_loss(&env, &cfg, &mut ys);
            Self::withdraw_all(&env, &c, &cfg, &mut ys);
        } else {
            let need = ys.pending_total() - Self::liquid_principal(&env, &c, &ys).max(0);
            Self::pool_withdraw(&env, &c, &cfg, &mut ys, need);
        }
        // Every entry was announced when it was first queued.
        Self::pay_pending(&env, &c, &mut ys, u32::MAX);
        if TERMINAL.contains(&c.status) && ys.pending.is_empty() && ys.yield_held > 0 {
            Self::distribute_yield(&env, &c, &cfg, &mut ys);
        }
        Self::save_yield(&env, &ys);
        Ok(())
    }

    // From then on, every terminal payout to the cooperative — `settle`'s
    // `coop_pay`, a dispute split's cooperative share, and the buyer-default
    // sweeps (`expire_remainder_window`, `expire_fx_shortfall_window`) — pays
    // the lender first, up to `amount_cap` in total, and the rest to the
    // cooperative. Advance tranches are not assigned: they are the
    // cooperative's pre-harvest working capital. A path that pays the
    // cooperative nothing (cancel, forfeiture) pays the lender nothing.
    //
    // Legal from `Draft` through `Delivered` (not while `Disputed`), once
    // at a time; `revoke_receivable` releases it, only with the lender's
    // consent.
    //
    // # Errors
    //
    // - [`Error::NotInitialized`] — `initialize` has not run yet.
    // - [`Error::InvalidState`] — status outside `Draft..=Delivered`.
    // - [`Error::ReceivableAlreadyAssigned`] — an assignment is already on record.
    // - [`Error::InvalidReceivable`] — see that variant.
    /// Assigns the cooperative's terminal payout to `lender` (#432) —
    /// receivable financing, mirroring `reassign_buyer`'s consent shape.
    /// Requires both the cooperative's and the lender's auth; the buyer is not
    /// a signer but gets on-chain notice through the `ReceivableAssigned`
    /// event (the buyer's own payouts are untouched).
    pub fn assign_receivable(env: Env, lender: Address, amount_cap: i128) -> Result<(), Error> {
        let c = Self::load(&env)?;
        Self::can_assign_receivable(&env, &c)?;
        if amount_cap <= 0 || amount_cap > MAX_TOTAL_AMOUNT || lender == c.cooperative {
            return Err(Error::InvalidReceivable);
        }
        Self::require_once_each(&[&c.cooperative, &lender]);

        env.storage().instance().set(
            &DataKey::Receivable,
            &ReceivableAssignment {
                lender: lender.clone(),
                amount_cap,
                paid: 0,
            },
        );
        ReceivableAssigned {
            cooperative: c.cooperative,
            lender,
            amount_cap,
        }
        .publish(&env);
        Ok(())
    }

    // # Errors
    //
    // - [`Error::NotInitialized`] — `initialize` has not run yet.
    // - [`Error::InvalidState`] — status outside `Draft..=Delivered`.
    // - [`Error::ReceivableNotAssigned`] — nothing to revoke.
    /// Releases the receivable assignment (#432). Requires both the
    /// cooperative's and the lender's auth — revocation only with the
    /// lender's consent, so a cooperative cannot strip a lender's security
    /// after drawing on the financing. Legal from `Draft` through `Delivered`.
    pub fn revoke_receivable(env: Env) -> Result<(), Error> {
        let c = Self::load(&env)?;
        Self::can_revoke_receivable(&env, &c)?;
        let r: ReceivableAssignment = env
            .storage()
            .instance()
            .get(&DataKey::Receivable)
            .ok_or(Error::ReceivableNotAssigned)?;
        Self::require_once_each(&[&c.cooperative, &r.lender]);

        env.storage().instance().remove(&DataKey::Receivable);
        ReceivableRevoked {
            cooperative: c.cooperative,
            lender: r.lender,
            paid: r.paid,
        }
        .publish(&env);
        Ok(())
    }

    /// The receivable assignment on record, if any (#432). No auth required
    /// — read-only view.
    pub fn get_receivable(env: Env) -> Result<Option<ReceivableAssignment>, Error> {
        let _ = Self::load(&env)?;
        Ok(env.storage().instance().get(&DataKey::Receivable))
    }

    /// No auth required — read-only view, callable by anyone.
    pub fn get_status(env: Env) -> Result<Status, Error> {
        Ok(Self::load(&env)?.status)
    }

    /// No auth required — read-only view, returns the full commitment state.
    ///
    /// Kept for backward compatibility: existing clients read this storage
    /// struct directly, and it remains the canonical on-chain record. New
    /// clients should prefer [`Self::get_commitment_view`], whose shape is
    /// versioned independently of the storage layout.
    pub fn get_commitment(env: Env) -> Result<Commitment, Error> {
        Self::load(&env)
    }

    /// No auth required — read-only view, callable by anyone.
    ///
    /// Returns every *state-changing* call the current commitment permits,
    /// each with the auth it needs and the timestamp that bounds it (if
    /// any). This is the contract's answer to the hand-written "who can
    /// call what, when" table in `docs/griefing-and-inaction.md` §1: a
    /// client can render exactly the legal buttons instead of rebuilding
    /// the state machine.
    ///
    /// Every entry is produced by the same private predicate the real
    /// guard calls (`can_lock`, `can_claim_tranche`, `can_settle`, ...), so
    /// the view cannot drift from the checks that actually authorize the
    /// call. A predicate is `Ok` only when every state-derived guard would
    /// pass; argument-specific validation (a valid `grade_index`, a
    /// non-empty allocation list, a `new_buyer` address, a `flagger` that
    /// is one of the named parties) remains at the call site because it
    /// isn't knowable from the commitment.
    ///
    /// Two deliberate exclusions: `initialize` (there is no commitment to
    /// derive actions from before it runs — the view returns an empty list
    /// in that case) and the read-only getters/`oracle_rate` (they don't
    /// change state and are always callable). Oracle-backed actions are
    /// advertised purely from local state — a configured oracle and an
    /// unresolved FX step — since quote freshness is an external read, not
    /// a guard predicate. The `fx_quote_stale` flag on `Commitment` is the
    /// companion signal for "waiting on a fresh quote"; an advertised
    /// `resolve_fx_shortfall` can still return `Error::OracleStale` until
    /// Reflector publishes one.
    pub fn available_actions(env: Env) -> Vec<Action> {
        let Ok(mut c) = Self::load(&env) else {
            // No commitment yet: there is no state-derived action to name.
            return Vec::new(&env);
        };
        let now = env.ledger().timestamp();
        let extra = Self::load_extra_tranches(&env);
        let mut actions = Vec::new(&env);

        Self::push_action(
            &env,
            &mut actions,
            Self::can_set_allocation(&env, &c),
            "set_allocation",
            AuthParty::Cooperative,
            ActionDeadline::None,
        );
        let lock_deadline = if c.draft_deadline != 0 {
            c.delivery_deadline.min(c.draft_deadline)
        } else {
            c.delivery_deadline
        };
        Self::push_action(
            &env,
            &mut actions,
            Self::can_set_cover(&c),
            "set_cover",
            AuthParty::BuyerAndCooperative,
            ActionDeadline::None,
        );
        Self::push_action(
            &env,
            &mut actions,
            Self::can_configure_arbitration(&env, &c),
            "configure_arbitration",
            AuthParty::BuyerAndCooperative,
            ActionDeadline::None,
        );
        Self::push_action(
            &env,
            &mut actions,
            Self::can_configure_yield(&env, &c),
            "configure_yield",
            AuthParty::BuyerAndCooperative,
            ActionDeadline::None,
        );
        Self::push_action(
            &env,
            &mut actions,
            Self::can_configure_depeg_breaker(&env, &c),
            "configure_depeg_breaker",
            AuthParty::BuyerAndCooperative,
            ActionDeadline::None,
        );
        Self::push_action(
            &env,
            &mut actions,
            Self::can_lock(&env, &c, now),
            "lock",
            AuthParty::Buyer,
            // #277 / #454: `lock` is only legal while both the delivery window
            // and any configured draft expiry window remain open.
            ActionDeadline::Inclusive(lock_deadline),
        );
        Self::push_action(
            &env,
            &mut actions,
            Self::can_expire_draft(&c, now),
            "expire_draft",
            AuthParty::Anyone,
            ActionDeadline::Exclusive(c.draft_deadline),
        );
        Self::push_action(
            &env,
            &mut actions,
            Self::can_open_tranche(&c, Tranche::One),
            "release_advance_1",
            AuthParty::Anyone,
            ActionDeadline::None,
        );
        Self::push_action(
            &env,
            &mut actions,
            Self::can_claim_tranche(&mut c, Tranche::One, now),
            "claim_advance_1",
            AuthParty::Cooperative,
            ActionDeadline::Inclusive(c.advance1_deadline),
        );
        Self::push_action(
            &env,
            &mut actions,
            Self::can_reclaim_tranche(&mut c, Tranche::One, now),
            "reclaim_advance_1",
            AuthParty::Buyer,
            ActionDeadline::Exclusive(c.advance1_deadline),
        );
        Self::push_action(
            &env,
            &mut actions,
            Self::can_mark_checkpoint(&c),
            "mark_checkpoint",
            AuthParty::WarehouseOperator,
            ActionDeadline::None,
        );
        Self::push_action(
            &env,
            &mut actions,
            Self::can_open_tranche(&c, Tranche::Two),
            "release_advance_2",
            AuthParty::Anyone,
            ActionDeadline::None,
        );
        Self::push_action(
            &env,
            &mut actions,
            Self::can_claim_tranche(&mut c, Tranche::Two, now),
            "claim_advance_2",
            AuthParty::Cooperative,
            ActionDeadline::Inclusive(c.advance2_deadline),
        );
        Self::push_action(
            &env,
            &mut actions,
            Self::can_reclaim_tranche(&mut c, Tranche::Two, now),
            "reclaim_advance_2",
            AuthParty::Buyer,
            ActionDeadline::Exclusive(c.advance2_deadline),
        );
        Self::push_action(
            &env,
            &mut actions,
            Self::can_ready_for_delivery(&c),
            "ready_for_delivery",
            AuthParty::Cooperative,
            ActionDeadline::None,
        );
        Self::push_action(
            &env,
            &mut actions,
            Self::can_fund_remainder(&c, now),
            "fund_remainder",
            AuthParty::Buyer,
            ActionDeadline::Inclusive(c.remainder_deadline),
        );
        Self::push_action(
            &env,
            &mut actions,
            Self::can_expire_remainder_window(&c, now),
            "expire_remainder_window",
            AuthParty::Anyone,
            ActionDeadline::Exclusive(c.remainder_deadline),
        );
        if c.caller_bounty_bps > 0 {
            Self::push_action(
                &env,
                &mut actions,
                Self::can_expire_remainder_window(&c, now),
                "expire_remainder_with_bounty",
                AuthParty::Anyone,
                ActionDeadline::Exclusive(c.remainder_deadline),
            );
        }
        Self::push_action(
            &env,
            &mut actions,
            Self::can_reclaim_on_nondelivery(&c, now),
            "reclaim_on_nondelivery",
            AuthParty::Buyer,
            ActionDeadline::Exclusive(c.delivery_deadline),
        );
        Self::push_action(
            &env,
            &mut actions,
            Self::can_expire_delivery_window(&c, now),
            "expire_delivery_window",
            AuthParty::Anyone,
            ActionDeadline::Exclusive(c.delivery_deadline.saturating_add(c.remainder_window_secs)),
        );
        if c.caller_bounty_bps > 0 {
            Self::push_action(
                &env,
                &mut actions,
                Self::can_expire_delivery_window(&c, now),
                "expire_delivery_with_bounty",
                AuthParty::Anyone,
                ActionDeadline::Exclusive(
                    c.delivery_deadline.saturating_add(c.remainder_window_secs),
                ),
            );
        }
        Self::push_action(
            &env,
            &mut actions,
            Self::can_confirm_delivery(&c),
            "confirm_delivery",
            AuthParty::WarehouseOperator,
            ActionDeadline::None,
        );
        Self::push_action(
            &env,
            &mut actions,
            Self::can_confirm_delivery(&c),
            "confirm_delivery_with_evidence",
            AuthParty::WarehouseOperator,
            ActionDeadline::None,
        );
        Self::push_action(
            &env,
            &mut actions,
            Self::can_fund_floor_topup(&c, now),
            "fund_floor_topup",
            AuthParty::Buyer,
            ActionDeadline::Inclusive(c.floor_topup_deadline),
        );
        Self::push_action(
            &env,
            &mut actions,
            Self::can_expire_floor_topup_window(&c, now),
            "expire_floor_topup_window",
            AuthParty::Anyone,
            ActionDeadline::Exclusive(c.floor_topup_deadline),
        );
        Self::push_action(
            &env,
            &mut actions,
            Self::can_settle(&env, &c),
            "settle",
            AuthParty::Anyone,
            ActionDeadline::None,
        );
        Self::push_action(
            &env,
            &mut actions,
            Self::can_resolve_fx_shortfall(&env, &c),
            "resolve_fx_shortfall",
            AuthParty::Anyone,
            ActionDeadline::None,
        );
        Self::push_action(
            &env,
            &mut actions,
            Self::can_replace_oracle_config(&env, &c),
            "replace_oracle_config",
            AuthParty::BuyerAndCooperative,
            ActionDeadline::None,
        );
        Self::push_action(
            &env,
            &mut actions,
            Self::can_refresh_fx_quote_status(&env, &c),
            "refresh_fx_quote_status",
            AuthParty::Anyone,
            ActionDeadline::None,
        );
        Self::push_action(
            &env,
            &mut actions,
            Self::can_agree_fallback_rate(&env, &c),
            "agree_fallback_rate",
            AuthParty::AllParties,
            ActionDeadline::None,
        );
        Self::push_action(
            &env,
            &mut actions,
            Self::can_check_peg(&env, &c),
            "check_peg",
            AuthParty::Anyone,
            ActionDeadline::None,
        );
        Self::push_action(
            &env,
            &mut actions,
            Self::can_fund_fx_shortfall(&c, now),
            "fund_fx_shortfall",
            AuthParty::Buyer,
            ActionDeadline::Inclusive(c.fx_shortfall_deadline),
        );
        Self::push_action(
            &env,
            &mut actions,
            Self::can_expire_fx_shortfall_window(&c, now),
            "expire_fx_shortfall_window",
            AuthParty::Anyone,
            ActionDeadline::Exclusive(c.fx_shortfall_deadline),
        );
        if c.caller_bounty_bps > 0 {
            Self::push_action(
                &env,
                &mut actions,
                Self::can_expire_fx_shortfall_window(&c, now),
                "expire_fx_shortfall_with_bounty",
                AuthParty::Anyone,
                ActionDeadline::Exclusive(c.fx_shortfall_deadline),
            );
        }
        Self::push_action(
            &env,
            &mut actions,
            Self::can_extend_delivery_deadline(&c, now, c.delivery_deadline.saturating_add(1)),
            "extend_delivery_deadline",
            AuthParty::BuyerAndCooperative,
            ActionDeadline::Inclusive(c.delivery_deadline),
        );
        Self::push_action(
            &env,
            &mut actions,
            Self::can_add_tranche(&c, &extra),
            "add_tranche",
            AuthParty::BuyerAndCooperative,
            ActionDeadline::None,
        );
        Self::push_action(
            &env,
            &mut actions,
            Self::can_cancel(&c),
            "cancel",
            AuthParty::BuyerAndCooperative,
            ActionDeadline::None,
        );
        Self::push_action(
            &env,
            &mut actions,
            Self::can_cancel_with_unwind(&c),
            "cancel_with_unwind",
            AuthParty::BuyerAndCooperative,
            ActionDeadline::None,
        );
        Self::push_action(
            &env,
            &mut actions,
            Self::can_reassign_buyer(&c),
            "reassign_buyer",
            AuthParty::BuyerCooperativeAndNewBuyer,
            ActionDeadline::None,
        );
        Self::push_action(
            &env,
            &mut actions,
            Self::can_set_buyer_approval(&c),
            "set_buyer_approval",
            AuthParty::Cooperative,
            ActionDeadline::None,
        );
        Self::push_action(
            &env,
            &mut actions,
            Self::can_transfer_buyer(&c),
            "transfer_buyer",
            AuthParty::BuyerAndNewBuyer,
            ActionDeadline::None,
        );
        Self::push_action(
            &env,
            &mut actions,
            Self::can_reassign_operator(&c),
            "reassign_operator",
            AuthParty::BuyerCooperativeAndNewOperator,
            ActionDeadline::None,
        );
        Self::push_action(
            &env,
            &mut actions,
            Self::can_configure_arbiter(&env, &c),
            "configure_arbiter",
            AuthParty::BuyerAndCooperative,
            ActionDeadline::None,
        );
        // The buyer is always one of the three named parties, so passing it
        // as the representative flagger makes this the same predicate the
        // real call uses (which also checks the caller-supplied address).
        Self::push_action(
            &env,
            &mut actions,
            Self::can_flag_dispute(&c, &c.buyer),
            "flag_dispute",
            AuthParty::AnyNamedParty,
            ActionDeadline::None,
        );
        Self::push_action(
            &env,
            &mut actions,
            Self::can_flag_dispute(&c, &c.buyer),
            "flag_dispute_with_reason",
            AuthParty::AnyNamedParty,
            ActionDeadline::None,
        );
        Self::push_action(
            &env,
            &mut actions,
            Self::can_add_evidence(&env, &c, &c.buyer),
            "add_evidence",
            AuthParty::AnyNamedParty,
            ActionDeadline::None,
        );
        Self::push_action(
            &env,
            &mut actions,
            Self::can_resolve_dispute(&c),
            "resolve_dispute",
            AuthParty::AllParties,
            ActionDeadline::None,
        );
        Self::push_action(
            &env,
            &mut actions,
            Self::can_resolve_dispute_split(&c),
            "resolve_dispute_split",
            AuthParty::BuyerAndCooperative,
            ActionDeadline::None,
        );
        Self::push_action(
            &env,
            &mut actions,
            Self::can_expire_dispute_window(&env, &c, now),
            "expire_dispute_window",
            AuthParty::Anyone,
            ActionDeadline::Exclusive(c.dispute_deadline),
        );
        if let Ok((_, ctx)) = Self::can_escalate_dispute(&env, &c, now) {
            Self::push_action(
                &env,
                &mut actions,
                Ok(()),
                "escalate_dispute",
                AuthParty::Anyone,
                ActionDeadline::Exclusive(ctx.escalation_deadline),
            );
        }
        if let Ok((_, ctx)) = Self::can_arbiter_rule_base(&env, &c, now) {
            Self::push_action(
                &env,
                &mut actions,
                Ok(()),
                "arbiter_rule",
                AuthParty::Arbiter,
                ActionDeadline::Exclusive(ctx.escalation_deadline),
            );
        }
        Self::push_action(
            &env,
            &mut actions,
            Self::can_configure_arbiter_panel(&env, &c),
            "configure_arbiter_panel",
            AuthParty::BuyerAndCooperative,
            ActionDeadline::None,
        );
        if let Ok((_, state)) = Self::can_commit_panel_vote(&env, &c, now) {
            Self::push_action(
                &env,
                &mut actions,
                Ok(()),
                "commit_panel_vote",
                AuthParty::PanelArbiter,
                ActionDeadline::Inclusive(state.commit_deadline),
            );
        }
        if let Ok((_, state)) = Self::can_reveal_panel_vote(&env, &c, now) {
            Self::push_action(
                &env,
                &mut actions,
                Ok(()),
                "reveal_panel_vote",
                AuthParty::PanelArbiter,
                ActionDeadline::Inclusive(state.reveal_deadline),
            );
        }
        Self::push_action(
            &env,
            &mut actions,
            Self::can_tally_panel(&env, &c, now).map(|_| ()),
            "tally_panel",
            AuthParty::Anyone,
            ActionDeadline::None,
        );
        if let Some(payer_auth) = Self::available_arbiter_fee_auth(&env, &c) {
            Self::push_action(
                &env,
                &mut actions,
                Ok(()),
                "fund_arbiter_fee",
                payer_auth,
                ActionDeadline::None,
            );
        }
        Self::push_action(
            &env,
            &mut actions,
            Self::can_accept_arbitration(&env, &c),
            "accept_arbitration",
            AuthParty::Arbiter,
            ActionDeadline::None,
        );
        let arb = Self::load_arbitration(&env);
        Self::push_action(
            &env,
            &mut actions,
            Self::can_arbiter_rule_split(&env, &c, now),
            "arbiter_rule_split",
            AuthParty::Arbiter,
            ActionDeadline::Inclusive(arb.ruling_deadline),
        );
        Self::push_action(
            &env,
            &mut actions,
            Self::can_forfeit_arbiter_bond(&env, &c, now),
            "forfeit_arbiter_bond",
            AuthParty::Anyone,
            ActionDeadline::Exclusive(arb.ruling_deadline),
        );
        Self::push_action(
            &env,
            &mut actions,
            Self::can_assign_receivable(&env, &c),
            "assign_receivable",
            AuthParty::CooperativeAndLender,
            ActionDeadline::None,
        );
        Self::push_action(
            &env,
            &mut actions,
            Self::can_revoke_receivable(&env, &c),
            "revoke_receivable",
            AuthParty::CooperativeAndLender,
            ActionDeadline::None,
        );
        Self::push_action(
            &env,
            &mut actions,
            Self::can_retry_withdrawal(&env, &c),
            "retry_withdrawal",
            AuthParty::Anyone,
            ActionDeadline::None,
        );
        actions
    }

    /// No auth required — the versioned read model (#256).
    ///
    /// Same state as `get_commitment`, reshaped into [`CommitmentView`] with
    /// an explicit `schema_version` and semantic sub-structs, so a field added
    /// to `Commitment` for storage reasons does not change the client-facing
    /// ABI. `fx.configured` is read from the same instance-storage entry that
    /// gates settlement's FX path, so a caller can distinguish "no oracle"
    /// from "oracle resolved with zeros" without a second call.
    pub fn get_commitment_view(env: Env) -> Result<CommitmentView, Error> {
        let c = Self::load(&env)?;
        let extra = Self::load_extra_tranches(&env);
        let oracle_configured = env.storage().instance().has(&DataKey::OracleConfig);
        Ok(CommitmentView::from_commitment(
            &env,
            &c,
            oracle_configured,
            &extra,
            &Self::payout_terms(&env),
            env.storage().instance().get(&DataKey::DeliveryEvidence),
        ))
    }

    /// No auth required — read-only view, callable by anyone.
    ///
    /// What the cooperative has been paid and can still be paid, as a range
    /// (#433). See [`Receivable`] for what the bounds promise. Reads only
    /// this contract's storage and the ledger clock; it never calls the
    /// oracle or the token.
    ///
    /// # Errors
    ///
    /// - [`Error::NotInitialized`] — `initialize` has not run yet.
    pub fn get_receivable_view(env: Env) -> Result<Receivable, Error> {
        let c = Self::load(&env)?;
        let fx_pending = !c.fx_resolved && env.storage().instance().has(&DataKey::OracleConfig);
        let status = if c.status == Status::Disputed {
            c.dispute_pre_status
        } else {
            c.status
        };
        let settled = Self::paid_to_coop(&env, &c, status);
        let (min, max) = match status {
            Status::Settled
            | Status::Cancelled
            | Status::Defaulted
            | Status::Forfeited
            | Status::SettledBySplit => (settled, Some(settled)),
            Status::Delivered => Self::coop_total_after_delivery(&env, &c, fx_pending),
            _ => (
                settled,
                Self::best_coop_total_before_delivery(&env, &c, status, fx_pending),
            ),
        };
        // A split divides what is in escrow now, in any proportion.
        let (min, max) = if c.status == Status::Disputed {
            let all = Self::funded_total(&c)
                - Self::reclaimed_by_buyer(&c, &Self::load_extra_tranches(&env));
            (settled, max.map(|max| max.max(all)))
        } else {
            (min, max)
        };
        Ok(Receivable {
            min: min - settled,
            max: max.map(|max| max - settled),
            settled,
            assigned_to: env
                .storage()
                .instance()
                .get::<_, ReceivableAssignment>(&DataKey::Receivable)
                .map(|r| r.lender),
            at_risk_reasons: Self::risk_reasons(&env, &c, status, fx_pending),
        })
    }

    // -- internal --

    /// Extends the instance/code entry and the separate persistent
    /// allocation entry (#98/#232). Both are topped up only when their
    /// remaining lifetime falls below half the network maximum.
    ///
    /// Without this call the entry would keep only the TTL it got at
    /// deploy time (`min_persistent_entry_ttl` ledgers): Soroban does
    /// *not* auto-extend a contract instance when it is invoked, so a
    /// commitment with no activity — legitimately possible in `Draft`
    /// or `Locked`, where no deadline forces anyone to act — would see
    /// its own state archived out from under its escrow. Strategy:
    /// re-rent only once the remaining lifetime has decayed below half
    /// the network maximum, topping back up to that maximum. Actively
    /// used commitments therefore pay extension rent at most once per
    /// half-max lifetime (most calls are a free no-op above the
    /// threshold), and any dormant one is rescued back to full lifetime
    /// by the first read — including the API's routine
    /// `get_status`/`get_commitment` polling. A commitment left
    /// untouched for *longer* than the network max lifetime still
    /// expires; that residual is inherent to any Soroban storage model
    /// short of periodic keeper transactions, and docs/storage-ttl.md
    /// documents the mitigation (`stellar contract extend`/`restore`
    /// and the watcher pattern) rather than pretending it away.
    fn bump_instance_ttl(env: &Env) {
        let max_ttl = env.storage().max_ttl();
        env.storage().instance().extend_ttl(max_ttl / 2, max_ttl);
        Self::bump_allocation_ttl(env);
    }

    /// One member's share of a funded pool: `funded * share_bps /
    /// total_share_bps`, floored (`docs/transparency-ladder.md` §7).
    ///
    /// Dividing by `total_share_bps` rather than 10 000 is deliberate: a
    /// cooperative that allocated only part of the payout must not also
    /// dilute its members' shares of the part it did allocate. Flooring
    /// guarantees the shares never sum above the pool, so the last claimant
    /// can never find it short.
    fn share_of(funded: i128, share_bps: u32, total_share_bps: u32) -> i128 {
        member_share(funded, share_bps, total_share_bps)
    }

    /// The payout terms agreed at `initialize`, or the Rung 1 defaults when
    /// none were stored (#378).
    fn payout_terms(env: &Env) -> PayoutTerms {
        env.storage()
            .instance()
            .get(&DataKey::PayoutTerms)
            .unwrap_or(PayoutTerms {
                payout_rung: PayoutRung::Transparent,
                coop_margin_bps: 0,
                wallet_rebind_cooldown_secs: 0,
            })
    }

    /// `floor(amount * bps / 10_000)`, computed without the product so an
    /// amount near `MAX_TOTAL_AMOUNT` cannot overflow (#386). Equal to
    /// `bps_amount` wherever that does not overflow.
    fn bps_amount_safe(amount: i128, bps: u32) -> i128 {
        let bps = i128::from(bps);
        (amount / 10_000) * bps + (amount % 10_000) * bps / 10_000
    }

    /// The members' part of one payment to the cooperative's side
    /// (`docs/transparency-ladder.md` §7): the allocated `total_share_bps`
    /// of it, or at Rung 3 everything but the cooperative's margin (#378).
    /// The same rule for an advance tranche (#384) as for the settlement.
    ///
    /// At Rung 1 this is the part the cooperative owes its members off
    /// chain; nothing is withheld, but `get_member_entitlement` reports it.
    fn members_part(terms: &PayoutTerms, total_share_bps: u32, payment: i128) -> i128 {
        if payment <= 0 || total_share_bps == 0 {
            return 0;
        }
        if terms.payout_rung == PayoutRung::DirectByDefault {
            payment - Self::bps_amount_safe(payment, terms.coop_margin_bps)
        } else {
            Self::bps_amount_safe(payment, total_share_bps)
        }
    }

    /// Hold back the members' part of a payment to the cooperative's side,
    /// when an allocation root is committed (#388, #384). Returns what is
    /// left for the cooperative.
    ///
    /// `tranche` is the advance tranche being claimed, or `None` for the
    /// settlement. Both pay into the same pool: `MemberPoolFunded` is the
    /// running total, and a member's entitlement is their share of it. So an
    /// advance is split exactly like the settlement, and conservation holds
    /// across the whole season rather than per payment (§7).
    ///
    /// A commitment with no root gets its payment back unchanged, which is
    /// what keeps Rung 1 byte-for-byte the current behaviour.
    fn fund_member_pool(env: &Env, c: &Commitment, payment: i128, tranche: Option<u32>) -> i128 {
        let Some(commitment) = env
            .storage()
            .instance()
            .get::<_, AllocationCommitment>(&DataKey::AllocationRoot)
        else {
            return payment;
        };
        let part = Self::members_part(
            &Self::payout_terms(env),
            commitment.total_share_bps,
            payment,
        );
        if part <= 0 {
            return payment;
        }
        // A share's claim window runs from the latest payment into the pool,
        // and is extended again when the commitment ends (`set_status`).
        let window_end = env.ledger().timestamp().saturating_add(c.claim_window_secs);
        let funded = env
            .storage()
            .instance()
            .get::<_, i128>(&DataKey::MemberPoolFunded)
            .unwrap_or(0)
            .saturating_add(part);
        let pool = match env
            .storage()
            .instance()
            .get::<_, MemberPool>(&DataKey::MemberPool)
        {
            Some(p) => MemberPool {
                remaining: p.remaining + part,
                claim_deadline: p.claim_deadline.max(window_end),
                claimed_count: p.claimed_count,
            },
            None => MemberPool {
                remaining: part,
                claim_deadline: window_end,
                claimed_count: 0,
            },
        };
        env.storage()
            .instance()
            .set(&DataKey::MemberPoolFunded, &funded);
        env.storage().instance().set(&DataKey::MemberPool, &pool);
        match tranche {
            Some(tranche) => MemberAdvanceFunded {
                tranche,
                amount: part,
                pool_funded: funded,
            }
            .publish(env),
            None => MemberPoolFundedEvent {
                amount: part,
                total_share_bps: commitment.total_share_bps,
                claim_deadline: pool.claim_deadline,
            }
            .publish(env),
        }
        payment - part
    }

    /// Tokens the contract holds for members (#384). They left the deal
    /// when the advance or settlement that funded them was paid, so no
    /// principal formula may count them.
    fn member_pool_held(env: &Env) -> i128 {
        env.storage()
            .instance()
            .get::<_, MemberPool>(&DataKey::MemberPool)
            .map_or(0, |p| p.remaining)
    }

    /// A commitment can end with members' shares still unclaimed, from an
    /// advance claimed long before (#384). Give them a full claim window
    /// from the end, not from the advance.
    fn extend_member_claim_window(env: &Env, c: &Commitment) {
        if let Some(mut pool) = env
            .storage()
            .instance()
            .get::<_, MemberPool>(&DataKey::MemberPool)
        {
            let window_end = env.ledger().timestamp().saturating_add(c.claim_window_secs);
            pool.claim_deadline = pool.claim_deadline.max(window_end);
            env.storage().instance().set(&DataKey::MemberPool, &pool);
        }
    }

    /// Whether a status is terminal: no further state-changing call is
    /// accepted from it (#391).
    fn status_is_terminal(status: &Status) -> bool {
        matches!(
            status,
            Status::Settled
                | Status::Cancelled
                | Status::Defaulted
                | Status::Forfeited
                | Status::SettledBySplit
        )
    }

    /// Claim every member of `members` against the configured registry
    /// (#391). A no-op when no registry is configured.
    ///
    /// Sent in pages of [`MEMBERS_PER_REGISTRY_CALL`] because each member is
    /// one ledger write in the registry. The registry rejects the whole page
    /// on the first conflict and the host rolls this invocation back with it,
    /// so a rejected member leaves nothing registered and no allocation
    /// stored.
    fn register_allocation_members(
        env: &Env,
        members: &Vec<AllocationMember>,
    ) -> Result<(), Error> {
        let Some(registry) = env
            .storage()
            .instance()
            .get::<_, Address>(&DataKey::MemberRegistry)
        else {
            return Ok(());
        };
        let client = MemberRegistryClient::new(env, &registry);
        let this = env.current_contract_address();
        let total = members.len();
        let mut offset = 0u32;
        while offset < total {
            let page = Self::member_hash_page(env, members, offset, MEMBERS_PER_REGISTRY_CALL);
            if page.is_empty() {
                break;
            }
            // A conflict comes back as a contract error from the registry;
            // surface it as this contract's own, so a caller reads one error
            // enum rather than two.
            if client
                .try_register_many(&this, &page)
                .map_or(true, |inner| inner.is_err())
            {
                return Err(Error::MemberAlreadyCommitted);
            }
            offset = offset.saturating_add(MEMBERS_PER_REGISTRY_CALL);
        }
        Ok(())
    }

    /// One page of `members`' hashes, clamped to
    /// [`MEMBERS_PER_REGISTRY_CALL`].
    fn member_hash_page(
        env: &Env,
        members: &Vec<AllocationMember>,
        offset: u32,
        limit: u32,
    ) -> Vec<BytesN<32>> {
        let mut page = Vec::new(env);
        let total = members.len();
        if offset >= total || limit == 0 {
            return page;
        }
        let capped = if limit > MEMBERS_PER_REGISTRY_CALL {
            MEMBERS_PER_REGISTRY_CALL
        } else {
            limit
        };
        let end = total.min(offset.saturating_add(capped));
        let mut i = offset;
        while i < end {
            page.push_back(members.get_unchecked(i).member_hash);
            i += 1;
        }
        page
    }

    fn bump_allocation_ttl(env: &Env) {
        let max_ttl = env.storage().max_ttl();
        if env.storage().persistent().has(&DataKey::Allocation) {
            env.storage()
                .persistent()
                .extend_ttl(&DataKey::Allocation, max_ttl / 2, max_ttl);
        }
    }

    fn load(env: &Env) -> Result<Commitment, Error> {
        // Every public entry point except `initialize` reads through
        // here, which is what makes `bump_instance_ttl` above the one
        // place the TTL actually needs maintaining.
        Self::bump_instance_ttl(env);
        env.storage()
            .instance()
            .get(&DataKey::Commitment)
            .ok_or(Error::NotInitialized)
    }

    /// The one state write for `Commitment`, and therefore the one place
    /// the test-build invariant checker hooks in (#225).
    ///
    /// `check_invariants` is compiled in only for `cfg(test)` (the unit
    /// suite) or the `testutils` feature (so the integration suites in
    /// `tests/` can assert the same thing with `--features testutils`). It
    /// is absent from the release WASM — the release build enables neither
    /// — so this costs the deployed contract exactly nothing; see the
    /// "WASM Upload vs Instantiation" / build sections of
    /// `docs/gas-costs.md` for the size discipline this respects.
    fn save(env: &Env, c: &Commitment) {
        #[cfg(any(test, feature = "testutils"))]
        c.check_invariants();
        env.storage().instance().set(&DataKey::Commitment, c);
    }

    // -- shared guard predicates --
    //
    // Every state-derived guard on a state-changing call lives in exactly
    // one of the `can_*` functions below. The public function calls the same
    // predicate (and maps its `Err` straight through), and `available_actions`
    // calls it to decide whether to advertise the action. That shared call
    // is what stops the view from drifting from the real checks — including
    // which error wins when several guards fail at once.
    //
    // Caller-supplied argument validation that cannot be derived from the
    // commitment (a valid `grade_index`, a non-empty allocation list, a
    // `new_buyer`, a `flagger` that belongs to the deal) stays at the call
    // site; the predicates cover everything the view can actually know.
    //
    // The *status* half of every predicate is not written here at all: each
    // one opens with `require_status`, which reads the single declared
    // transition table (`Method::allowed_from`, #227). Predicate order still
    // matters and is unchanged — status first, then flags, then deadlines —
    // which is what keeps the error-ordering expectations in `src/test.rs`
    // and `tests/snapshot_replay.rs` valid.

    /// The one status guard (#227): looks `method` up in the declared
    /// transition table and refuses with `Error::InvalidState` when the
    /// commitment's current status isn't one of its allowed sources.
    ///
    /// `Error::InvalidState` — not a per-method error — is deliberate: it is
    /// what every hand-written guard returned before this table existed, so
    /// centralizing them changes no observable behaviour, error variants
    /// included. A method whose row is `None` (the two tranche-claim pairs)
    /// has no status gate and this always passes.
    fn require_status(c: &Commitment, method: Method) -> Result<(), Error> {
        match method.allowed_from() {
            None => Ok(()),
            Some(allowed) if allowed.contains(&c.status) => Ok(()),
            Some(_) => Err(Error::InvalidState),
        }
    }

    fn push_action(
        env: &Env,
        actions: &mut Vec<Action>,
        allowed: Result<(), Error>,
        name: &str,
        auth: AuthParty,
        deadline: ActionDeadline,
    ) {
        if allowed.is_ok() {
            actions.push_back(Action {
                function: Symbol::new(env, name),
                auth,
                deadline,
            });
        }
    }

    fn can_set_allocation(env: &Env, c: &Commitment) -> Result<(), Error> {
        Self::require_status(c, Method::SetAllocation)?;
        if env.storage().persistent().has(&DataKey::Allocation) {
            return Err(Error::AllocationAlreadySet);
        }
        Ok(())
    }

    fn can_lock(env: &Env, c: &Commitment, now: u64) -> Result<(), Error> {
        Self::require_status(c, Method::Lock)?;
        // #378: Rungs 2 and 3 pay members from the allocation root, which
        // can only be committed in `Draft`.
        if Self::payout_terms(env).payout_rung != PayoutRung::Transparent
            && !env.storage().instance().has(&DataKey::AllocationRoot)
        {
            return Err(Error::AllocationRootRequired);
        }
        // #454: if a draft expiry was configured, locking strictly past
        // `draft_deadline` is refused so `lock` and `expire_draft` are never
        // both legal at the same timestamp.
        if c.draft_deadline != 0 && now > c.draft_deadline {
            return Err(Error::DraftExpired);
        }
        // #277: the delivery window starts at `initialize`, so a lock past
        // its end would leave the cooperative no time to deliver and hand
        // the buyer an immediate `reclaim_on_nondelivery`. The deadline
        // second itself still belongs to the window, like every other
        // deadline in this file.
        if now > c.delivery_deadline {
            return Err(Error::LockAfterDeliveryDeadline);
        }
        Ok(())
    }

    fn can_expire_draft(c: &Commitment, now: u64) -> Result<(), Error> {
        Self::require_status(c, Method::ExpireDraft)?;
        if c.draft_deadline == 0 {
            return Err(Error::DraftExpiryNotSet);
        }
        if now <= c.draft_deadline {
            return Err(Error::DraftNotExpired);
        }
        Ok(())
    }

    fn can_mark_checkpoint(c: &Commitment) -> Result<(), Error> {
        Self::require_status(c, Method::MarkCheckpoint)
    }

    fn can_ready_for_delivery(c: &Commitment) -> Result<(), Error> {
        Self::require_status(c, Method::ReadyForDelivery)
    }

    fn can_fund_remainder(c: &Commitment, now: u64) -> Result<(), Error> {
        Self::require_status(c, Method::FundRemainder)?;
        if c.remainder_funded {
            return Err(Error::RemainderAlreadyFunded);
        }
        if now > c.remainder_deadline {
            return Err(Error::RemainderWindowPassed);
        }
        Ok(())
    }

    fn can_expire_remainder_window(c: &Commitment, now: u64) -> Result<(), Error> {
        Self::require_status(c, Method::ExpireRemainderWindow)?;
        if c.remainder_funded {
            return Err(Error::RemainderAlreadyFunded);
        }
        if now <= c.remainder_deadline {
            return Err(Error::RemainderWindowNotPassed);
        }
        Ok(())
    }

    fn can_reclaim_on_nondelivery(c: &Commitment, now: u64) -> Result<(), Error> {
        Self::require_status(c, Method::ReclaimOnNondelivery)?;
        if now <= c.delivery_deadline {
            return Err(Error::DeliveryDeadlineNotPassed);
        }
        Ok(())
    }

    fn can_extend_delivery_deadline(
        c: &Commitment,
        now: u64,
        new_deadline: u64,
    ) -> Result<(), Error> {
        Self::require_status(c, Method::ExtendDeliveryDeadline)?;
        if now > c.delivery_deadline {
            return Err(Error::DeliveryDeadlinePassed);
        }
        if new_deadline <= c.delivery_deadline {
            return Err(Error::DeliveryDeadlineNotExtended);
        }
        Ok(())
    }

    fn can_expire_delivery_window(c: &Commitment, now: u64) -> Result<(), Error> {
        Self::require_status(c, Method::ExpireDeliveryWindow)?;
        let grace_deadline = c.delivery_deadline.saturating_add(c.remainder_window_secs);
        if now <= grace_deadline {
            return Err(Error::DeliveryGraceWindowNotPassed);
        }
        Ok(())
    }

    fn can_confirm_delivery(c: &Commitment) -> Result<(), Error> {
        Self::require_status(c, Method::ConfirmDelivery)?;
        if !c.remainder_funded {
            return Err(Error::RemainderNotFunded);
        }
        Ok(())
    }

    fn tranches_resolved(env: &Env, c: &Commitment) -> Result<(), Error> {
        if !c.advance1_claimed && !c.advance1_expired {
            return Err(Error::TrancheUnresolved);
        }
        if !c.advance2_claimed && !c.advance2_expired {
            return Err(Error::TrancheUnresolved);
        }
        for t in Self::load_extra_tranches(env).iter() {
            if !t.claimed && !t.expired {
                return Err(Error::TrancheUnresolved);
            }
        }
        Ok(())
    }

    fn can_fund_floor_topup(c: &Commitment, now: u64) -> Result<(), Error> {
        Self::require_status(c, Method::FundFloorTopup)?;
        if c.floor_topup_amount == 0 {
            return Err(Error::NoFloorTopup);
        }
        if c.floor_topup_funded {
            return Err(Error::FloorTopupAlreadyFunded);
        }
        if now > c.floor_topup_deadline {
            return Err(Error::FloorTopupWindowPassed);
        }
        Ok(())
    }

    fn can_expire_floor_topup_window(c: &Commitment, now: u64) -> Result<(), Error> {
        Self::require_status(c, Method::ExpireFloorTopupWindow)?;
        if c.floor_topup_amount == 0 {
            return Err(Error::NoFloorTopup);
        }
        if c.floor_topup_funded {
            return Err(Error::FloorTopupAlreadyFunded);
        }
        if now <= c.floor_topup_deadline {
            return Err(Error::FloorTopupWindowNotPassed);
        }
        Ok(())
    }

    /// What the cooperative is still owed on the recorded attestation, before
    /// capping at the escrowed principal. The one settlement formula, shared
    /// by `settle` and `RulingOutcome::SettleAsAttested` (#441).
    fn settlement_owed(env: &Env, c: &Commitment) -> i128 {
        let base_adjusted_total = if env.storage().instance().has(&DataKey::OracleConfig) {
            c.fx_adjusted_total
        } else {
            Self::bps_amount(c.total_amount, c.settlement_bps).max(Self::floor_amount(c))
        };
        // Index-linked adjustment within the agreed band (#455). Falls back
        // to the fixed total when no index is configured, no base was
        // captured at lock, or the current quote is stale/missing.
        let adjusted_total = Self::adjust_for_price_index(env, base_adjusted_total);
        let extra = Self::load_extra_tranches(env);
        (adjusted_total - Self::claimed_by_coop(c, &extra)).max(0)
    }

    fn can_settle(env: &Env, c: &Commitment) -> Result<(), Error> {
        Self::require_status(c, Method::Settle)?;
        Self::settlement_ready(env, c)
    }

    /// What `settle` needs beyond its status. Also gates a
    /// `RulingOutcome::SettleAsAttested` (#441).
    fn settlement_ready(env: &Env, c: &Commitment) -> Result<(), Error> {
        Self::tranches_resolved(env, c)?;
        if env.storage().instance().has(&DataKey::OracleConfig) {
            if !c.fx_resolved {
                return Err(Error::FxNotResolved);
            }
            if c.fx_shortfall_amount > 0 && !c.fx_shortfall_funded {
                return Err(Error::FxShortfallUnfunded);
            }
        }
        if c.floor_topup_amount > 0 && !c.floor_topup_funded {
            return Err(Error::FloorTopupUnfunded);
        }
        // #417: an open peg hold blocks settlement until it closes or runs out.
        if let Some(hold) = env
            .storage()
            .instance()
            .get::<_, PegHold>(&DataKey::PegHold)
        {
            if hold.active && env.ledger().timestamp() <= hold.expires_at {
                return Err(Error::PegHoldActive);
            }
        }
        Ok(())
    }

    fn can_configure_depeg_breaker(env: &Env, c: &Commitment) -> Result<(), Error> {
        Self::require_status(c, Method::ConfigureDepegBreaker)?;
        if env.storage().instance().has(&DataKey::DepegConfig) {
            return Err(Error::DepegAlreadyConfigured);
        }
        Ok(())
    }

    fn can_check_peg(env: &Env, c: &Commitment) -> Result<(), Error> {
        Self::require_status(c, Method::CheckPeg)?;
        if !env.storage().instance().has(&DataKey::DepegConfig) {
            return Err(Error::DepegNotConfigured);
        }
        Ok(())
    }

    /// What `settle` must do about the settlement token's peg (#417).
    ///
    /// - No breaker configured, or a fresh quote inside the band: `Ok(None)`,
    ///   settle at face value.
    /// - No hold opened yet and the token is off its peg: `DepegDetected`
    ///   (`check_peg` opens the hold; a failed `settle` cannot). An
    ///   unreadable oracle returns its own error, and `check_peg` opens a
    ///   hold for that too, so a dead oracle delays settlement by at most
    ///   `max_hold_secs`.
    /// - A hold already used (`can_settle` has refused one still open): the
    ///   fresh off-peg price, or failing a fresh quote the last off-peg price
    ///   the hold recorded, goes to the loss-allocation rule. No second hold
    ///   is ever opened, so the delay stays bounded.
    fn settlement_depeg(env: &Env) -> Result<Option<(DepegConfig, i128)>, Error> {
        let Some(cfg) = env
            .storage()
            .instance()
            .get::<_, DepegConfig>(&DataKey::DepegConfig)
        else {
            return Ok(None);
        };
        let hold: Option<PegHold> = env.storage().instance().get(&DataKey::PegHold);
        let fresh =
            Self::read_sep40_rate(env, &cfg.oracle_contract, &cfg.asset()?, cfg.max_age_secs);
        match hold {
            None => match fresh {
                Ok(q) if cfg.on_peg(q.price) => Ok(None),
                Ok(_) => Err(Error::DepegDetected),
                Err(e) => Err(e),
            },
            Some(h) => match fresh {
                Ok(q) if cfg.on_peg(q.price) => Ok(None),
                Ok(q) => Ok(Some((cfg, q.price))),
                Err(_) if h.observed_price > 0 => {
                    let price = h.observed_price;
                    Ok(Some((cfg, price)))
                }
                Err(_) => Ok(None),
            },
        }
    }

    /// The cooperative's leg of a settlement: what it is `owed`, capped at the
    /// escrowed `principal`, with the depeg loss-allocation rule applied when
    /// `settlement_depeg` returned one. Shared by `settle` and
    /// `RulingOutcome::SettleAsAttested` (#417, #441).
    fn settlement_payment(
        env: &Env,
        depeg: Option<(DepegConfig, i128)>,
        owed: i128,
        principal: i128,
    ) -> i128 {
        let unadjusted = owed.min(principal);
        let Some((cfg, price)) = depeg else {
            return unadjusted;
        };
        let adjusted = Self::depeg_adjusted_payment(&cfg, price, unadjusted, principal);
        DepegLossAllocated {
            price,
            unadjusted,
            adjusted,
        }
        .publish(env);
        adjusted
    }

    /// The depeg loss-allocation rule (#417). `payment` is what the
    /// cooperative would receive in tokens; at `price` those tokens are
    /// worth `payment * price / peg_price` of their on-peg value, so paying
    /// `payment * peg_price / price` would make the cooperative whole. The
    /// buyer bears `buyer_loss_share_bps` of that gap, out of its own refund:
    /// the result is clamped to `0..=balance`, so the rule only moves money
    /// between the two legs and never asks for more than is escrowed.
    fn depeg_adjusted_payment(
        cfg: &DepegConfig,
        price: i128,
        payment: i128,
        balance: i128,
    ) -> i128 {
        let whole = payment
            .checked_mul(cfg.peg_price)
            .map_or(i128::MAX, |n| n / price.max(1));
        let gap = whole.saturating_sub(payment);
        let shifted = gap
            .checked_mul(i128::from(cfg.buyer_loss_share_bps))
            .map_or(if gap > 0 { i128::MAX } else { i128::MIN }, |g| g / 10_000);
        payment.saturating_add(shifted).clamp(0, balance)
    }

    fn can_replace_oracle_config(env: &Env, c: &Commitment) -> Result<(), Error> {
        Self::require_status(c, Method::ReplaceOracleConfig)?;
        if c.fx_resolved {
            return Err(Error::FxAlreadyResolved);
        }
        if !env.storage().instance().has(&DataKey::OracleConfig) {
            return Err(Error::OracleNotConfigured);
        }
        Ok(())
    }

    fn can_resolve_fx_shortfall(env: &Env, c: &Commitment) -> Result<(), Error> {
        Self::require_status(c, Method::ResolveFxShortfall)?;
        Self::tranches_resolved(env, c)?;
        if c.fx_resolved {
            return Err(Error::FxAlreadyResolved);
        }
        if !env.storage().instance().has(&DataKey::OracleConfig) {
            return Err(Error::OracleNotConfigured);
        }
        Ok(())
    }

    fn can_refresh_fx_quote_status(env: &Env, c: &Commitment) -> Result<(), Error> {
        Self::require_status(c, Method::RefreshFxQuoteStatus)?;
        if c.fx_resolved {
            return Err(Error::FxAlreadyResolved);
        }
        if !env.storage().instance().has(&DataKey::OracleConfig) {
            return Err(Error::OracleNotConfigured);
        }
        Ok(())
    }

    fn can_agree_fallback_rate(env: &Env, c: &Commitment) -> Result<(), Error> {
        Self::require_status(c, Method::AgreeFallbackRate)?;
        if c.fx_resolved {
            return Err(Error::FxAlreadyResolved);
        }
        if !env.storage().instance().has(&DataKey::OracleConfig) {
            return Err(Error::OracleNotConfigured);
        }
        if env.storage().instance().has(&DataKey::FallbackRate) {
            return Err(Error::FallbackRateAlreadySet);
        }
        Ok(())
    }

    fn can_fund_fx_shortfall(c: &Commitment, now: u64) -> Result<(), Error> {
        Self::require_status(c, Method::FundFxShortfall)?;
        if !c.fx_resolved {
            return Err(Error::FxNotResolved);
        }
        if c.fx_shortfall_amount == 0 {
            return Err(Error::NoFxShortfall);
        }
        if c.fx_shortfall_funded {
            return Err(Error::FxShortfallAlreadyFunded);
        }
        if now > c.fx_shortfall_deadline {
            return Err(Error::FxShortfallWindowPassed);
        }
        Ok(())
    }

    fn can_expire_fx_shortfall_window(c: &Commitment, now: u64) -> Result<(), Error> {
        Self::require_status(c, Method::ExpireFxShortfallWindow)?;
        if !c.fx_resolved {
            return Err(Error::FxNotResolved);
        }
        if c.fx_shortfall_amount == 0 {
            return Err(Error::NoFxShortfall);
        }
        if c.fx_shortfall_funded {
            return Err(Error::FxShortfallAlreadyFunded);
        }
        if now <= c.fx_shortfall_deadline {
            return Err(Error::FxShortfallWindowNotPassed);
        }
        Ok(())
    }

    fn can_cancel(c: &Commitment) -> Result<(), Error> {
        Self::require_status(c, Method::Cancel)
    }

    fn can_cancel_with_unwind(c: &Commitment) -> Result<(), Error> {
        Self::require_status(c, Method::CancelWithUnwind)
    }

    fn can_reassign_buyer(c: &Commitment) -> Result<(), Error> {
        Self::require_status(c, Method::ReassignBuyer)
    }

    fn attached_cover(env: &Env) -> Option<Address> {
        env.storage().instance().get(&DataKey::Cover)
    }

    fn can_set_cover(c: &Commitment) -> Result<(), Error> {
        Self::require_status(c, Method::SetCover)
    }

    fn can_set_buyer_approval(c: &Commitment) -> Result<(), Error> {
        Self::require_status(c, Method::SetBuyerApproval)
    }

    fn can_transfer_buyer(c: &Commitment) -> Result<(), Error> {
        Self::require_status(c, Method::TransferBuyer)
    }

    fn can_reassign_operator(c: &Commitment) -> Result<(), Error> {
        Self::require_status(c, Method::ReassignOperator)
    }

    fn can_flag_dispute(c: &Commitment, flagger: &Address) -> Result<(), Error> {
        Self::require_status(c, Method::FlagDispute)?;
        // Kept as the same Address PartialEq expression the #122 audit pins
        // in tests/address_equality.rs, now in one place for the view and the
        // real guard.
        let flagger = flagger.clone();
        if flagger != c.buyer && flagger != c.cooperative && flagger != c.warehouse_operator {
            return Err(Error::NotAParty);
        }
        if c.dispute_count >= MAX_DISPUTE_FLAGS {
            return Err(Error::DisputeCapReached);
        }
        Ok(())
    }

    fn can_add_evidence(env: &Env, c: &Commitment, caller: &Address) -> Result<(), Error> {
        Self::require_status(c, Method::AddEvidence)?;
        let caller = caller.clone();
        if caller != c.buyer && caller != c.cooperative && caller != c.warehouse_operator {
            return Err(Error::NotAParty);
        }
        if Self::load_evidence(env).len() >= MAX_DISPUTE_EVIDENCE {
            return Err(Error::EvidenceCapReached);
        }
        Ok(())
    }

    fn can_resolve_dispute(c: &Commitment) -> Result<(), Error> {
        Self::require_status(c, Method::ResolveDispute)
    }

    fn can_resolve_dispute_split(c: &Commitment) -> Result<(), Error> {
        Self::require_status(c, Method::ResolveDisputeSplit)
    }

    fn can_expire_dispute_window(env: &Env, c: &Commitment, now: u64) -> Result<(), Error> {
        Self::require_status(c, Method::ExpireDisputeWindow)?;
        if Self::load_arbitration(env).phase == ArbitrationPhase::Accepted {
            return Err(Error::ArbitrationActive);
        }
        if now <= c.dispute_deadline {
            return Err(Error::DisputeWindowNotPassed);
        }
        if Self::can_tally_panel(env, c, now).is_ok() {
            return Err(Error::PanelRulingPending);
        }
        Ok(())
    }

    /// The one place `buyer` is assigned after `initialize`, shared by both
    /// transfer routes so they cannot differ in effect or event.
    fn replace_buyer(env: &Env, c: &mut Commitment, new_buyer: Address) {
        let previous = c.buyer.clone();
        c.buyer = new_buyer.clone();
        Self::save(env, c);
        BuyerReassigned {
            previous,
            new_buyer,
        }
        .publish(env);
    }

    fn can_configure_arbiter(env: &Env, c: &Commitment) -> Result<(), Error> {
        Self::require_status(c, Method::ConfigureArbiter)?;
        let store = env.storage().instance();
        if store.has(&DataKey::EscalationConfig) || store.has(&DataKey::PanelConfig) {
            return Err(Error::ArbiterAlreadyConfigured);
        }
        Ok(())
    }

    // -- arbiter panel (#442) --

    fn can_configure_arbiter_panel(env: &Env, c: &Commitment) -> Result<(), Error> {
        Self::require_status(c, Method::ConfigureArbiterPanel)?;
        let store = env.storage().instance();
        if store.has(&DataKey::PanelConfig)
            || store.has(&DataKey::EscalationConfig)
            || store.has(&DataKey::ArbiterConfig)
        {
            return Err(Error::ArbiterAlreadyConfigured);
        }
        Ok(())
    }

    fn panel_config(env: &Env) -> Option<PanelConfig> {
        env.storage().instance().get(&DataKey::PanelConfig)
    }

    /// The panel and its state for the open dispute. Callers have already
    /// checked the status.
    fn load_panel(env: &Env) -> Result<(PanelConfig, PanelState), Error> {
        let cfg = Self::panel_config(env).ok_or(Error::ArbiterNotConfigured)?;
        let state = env
            .storage()
            .instance()
            .get(&DataKey::PanelState)
            .ok_or(Error::ArbiterNotConfigured)?;
        Ok((cfg, state))
    }

    fn can_commit_panel_vote(
        env: &Env,
        c: &Commitment,
        now: u64,
    ) -> Result<(PanelConfig, PanelState), Error> {
        Self::require_status(c, Method::CommitPanelVote)?;
        let (cfg, state) = Self::load_panel(env)?;
        if now <= state.commit_opens {
            return Err(Error::NegotiationWindowNotPassed);
        }
        if now > state.commit_deadline {
            return Err(Error::PanelCommitClosed);
        }
        if state.ballots.len() == cfg.arbiters.len() {
            return Err(Error::PanelVoteAlreadyCast);
        }
        Ok((cfg, state))
    }

    fn can_reveal_panel_vote(
        env: &Env,
        c: &Commitment,
        now: u64,
    ) -> Result<(PanelConfig, PanelState), Error> {
        Self::require_status(c, Method::RevealPanelVote)?;
        let (cfg, state) = Self::load_panel(env)?;
        if now <= state.commit_deadline {
            return Err(Error::PanelRevealNotOpen);
        }
        if now > state.reveal_deadline {
            return Err(Error::PanelRevealClosed);
        }
        if state.ballots.is_empty() {
            return Err(Error::PanelVoteNotCommitted);
        }
        if state.ballots.iter().all(|b| !b.vote.is_empty()) {
            return Err(Error::PanelVoteAlreadyCast);
        }
        Ok((cfg, state))
    }

    /// The panel's applicable ruling and its vote count, once voting is over.
    /// `expire_dispute_window` uses the same predicate, so exactly one of the
    /// two calls can end a dispute after `dispute_deadline`.
    fn can_tally_panel(env: &Env, c: &Commitment, now: u64) -> Result<(PanelVote, u32), Error> {
        Self::require_status(c, Method::TallyPanel)?;
        let (cfg, state) = Self::load_panel(env)?;
        let all_revealed = state.ballots.iter().all(|b| !b.vote.is_empty());
        if now <= state.commit_deadline || (now <= state.reveal_deadline && !all_revealed) {
            return Err(Error::PanelVotingOpen);
        }
        let mut best: Option<(PanelVote, u32)> = None;
        let mut tied = false;
        for candidate in state.ballots.iter().filter_map(|b| b.vote.first()) {
            let count = state
                .ballots
                .iter()
                .filter(|b| b.vote.first() == Some(candidate))
                .count() as u32;
            match best {
                Some((leader, top)) if leader != candidate && count == top => tied = true,
                Some((_, top)) if count <= top => {}
                _ => {
                    best = Some((candidate, count));
                    tied = false;
                }
            }
        }
        match best {
            Some((vote, count))
                if !tied
                    && count >= cfg.threshold
                    && (vote.outcome != RulingOutcome::SettleAsAttested
                        || (Self::settlement_ready(env, c).is_ok()
                            && Self::settlement_depeg(env).is_ok())) =>
            {
                Ok((vote, count))
            }
            _ => Err(Error::PanelNoRuling),
        }
    }

    /// `true` if `who` holds ruling power over this commitment, alone or on a
    /// panel. An incoming buyer must not, or it would judge its own dispute.
    fn is_arbiter(env: &Env, who: &Address) -> bool {
        let store = env.storage().instance();
        store
            .get::<_, EscalationConfig>(&DataKey::EscalationConfig)
            .is_some_and(|cfg| cfg.arbiter == *who)
            || store
                .get::<_, ArbiterConfig>(&DataKey::ArbiterConfig)
                .is_some_and(|cfg| cfg.arbiter == *who)
            || Self::is_panel_arbiter(env, who)
    }

    fn is_panel_arbiter(env: &Env, who: &Address) -> bool {
        Self::panel_config(env).is_some_and(|cfg| cfg.arbiters.contains(who))
    }

    // -- rulings, shared by `arbiter_rule` (#444) and `tally_panel` (#442) --

    fn dispute_reason(env: &Env) -> DisputeReason {
        env.storage()
            .instance()
            .get::<_, DisputeContext>(&DataKey::DisputeContext)
            .map_or(DisputeReason::Other, |ctx| ctx.reason)
    }

    /// Everything about a ruling that cannot change while the dispute is open.
    fn validate_vote(
        c: &Commitment,
        reason: DisputeReason,
        outcome: RulingOutcome,
        coop_bps: u32,
    ) -> Result<(), Error> {
        if !reason.allows_outcome(outcome) {
            return Err(Error::DisallowedDisputeOutcome);
        }
        if coop_bps > 10_000 || (coop_bps != 0 && outcome != RulingOutcome::SplitFunds) {
            return Err(Error::InvalidBps);
        }
        if outcome == RulingOutcome::SettleAsAttested && c.dispute_pre_status != Status::Delivered {
            return Err(Error::DeliveryNotAttested);
        }
        Ok(())
    }

    fn validate_ruling(
        env: &Env,
        c: &Commitment,
        reason: DisputeReason,
        outcome: RulingOutcome,
        coop_bps: u32,
    ) -> Result<(), Error> {
        Self::validate_vote(c, reason, outcome, coop_bps)?;
        if outcome == RulingOutcome::SettleAsAttested {
            Self::settlement_ready(env, c)?;
        }
        Ok(())
    }

    /// Ends the dispute with a validated ruling and returns the status entered
    /// and the cooperative's and buyer's principal. Only those two are ever
    /// named as recipients; arbitration fees and bond return to their payers.
    fn apply_ruling(
        env: &Env,
        c: &mut Commitment,
        outcome: RulingOutcome,
        coop_bps: u32,
    ) -> Result<(Status, i128, i128), Error> {
        let arb = Self::load_arbitration(env);
        let (target, coop, buyer) = if outcome == RulingOutcome::Resume {
            (c.dispute_pre_status, 0, 0)
        } else {
            let principal = (Self::escrow_principal(env, c) - arb.total_held()).max(0);
            let (target, coop) = match outcome {
                RulingOutcome::CancelAndRefund => (Status::Cancelled, 0),
                RulingOutcome::ForfeitToBuyer => (Status::Forfeited, 0),
                RulingOutcome::DefaultToCooperative => (Status::Defaulted, principal),
                RulingOutcome::SettleAsAttested => {
                    let depeg = Self::settlement_depeg(env)?;
                    let owed = Self::settlement_owed(env, c);
                    (
                        Status::Settled,
                        Self::settlement_payment(env, depeg, owed, principal),
                    )
                }
                RulingOutcome::SplitFunds | RulingOutcome::Resume => {
                    (Status::Settled, Self::split_bps_safe(principal, coop_bps))
                }
            };
            (target, coop, principal - coop)
        };

        // Effects before interactions — see `lock`'s comment for why.
        c.dispute_pre_status = Status::Draft;
        c.dispute_deadline = 0;
        Self::clear_dispute_records(env);
        if arb.phase != ArbitrationPhase::None {
            Self::save_arbitration(env, &ArbitrationState::inactive());
        }
        Self::set_status(env, c, target);
        if outcome == RulingOutcome::SplitFunds {
            let store = env.storage().instance();
            store.set(&DataKey::SplitPaid, &coop);
        }
        Self::save(env, c);

        if arb.phase != ArbitrationPhase::None {
            Self::refund_arbitration_on_early_exit(env, c, &arb);
        }
        if outcome != RulingOutcome::Resume {
            let reason = symbol_short!("ruling");
            Self::disburse(
                env,
                c,
                soroban_sdk::vec![
                    env,
                    Self::leg(
                        PayoutParty::Cooperative,
                        &c.cooperative,
                        coop,
                        reason.clone()
                    ),
                    Self::leg(PayoutParty::Buyer, &c.buyer, buyer, reason),
                ],
            );
        }
        Ok((target, coop, buyer))
    }

    /// Drops the records that exist only while a dispute is open.
    fn clear_dispute_records(env: &Env) {
        let store = env.storage().instance();
        store.remove(&DataKey::DisputeContext);
        store.remove(&DataKey::PanelState);
    }

    fn can_configure_arbitration(env: &Env, c: &Commitment) -> Result<(), Error> {
        Self::require_status(c, Method::ConfigureArbitration)?;
        let store = env.storage().instance();
        if store.has(&DataKey::ArbiterConfig) || store.has(&DataKey::PanelConfig) {
            return Err(Error::ArbiterAlreadyConfigured);
        }
        Ok(())
    }

    fn can_escalate_dispute(
        env: &Env,
        c: &Commitment,
        now: u64,
    ) -> Result<(EscalationConfig, DisputeContext), Error> {
        Self::require_status(c, Method::EscalateDispute)?;
        let arbiter_cfg: EscalationConfig = env
            .storage()
            .instance()
            .get(&DataKey::EscalationConfig)
            .ok_or(Error::ArbiterNotConfigured)?;
        let ctx: DisputeContext = env
            .storage()
            .instance()
            .get(&DataKey::DisputeContext)
            .ok_or(Error::ArbiterNotConfigured)?;
        if ctx.escalation_deadline == 0 {
            return Err(Error::ArbiterNotConfigured);
        }
        if now <= ctx.escalation_deadline {
            return Err(Error::NegotiationWindowNotPassed);
        }
        if ctx.escalated {
            return Err(Error::DisputeAlreadyEscalated);
        }
        Ok((arbiter_cfg, ctx))
    }

    fn can_arbiter_rule_base(
        env: &Env,
        c: &Commitment,
        now: u64,
    ) -> Result<(EscalationConfig, DisputeContext), Error> {
        Self::require_status(c, Method::ArbiterRule)?;
        let arbiter_cfg: EscalationConfig = env
            .storage()
            .instance()
            .get(&DataKey::EscalationConfig)
            .ok_or(Error::ArbiterNotConfigured)?;
        let ctx: DisputeContext = env
            .storage()
            .instance()
            .get(&DataKey::DisputeContext)
            .ok_or(Error::ArbiterNotConfigured)?;
        if ctx.escalation_deadline == 0 {
            return Err(Error::ArbiterNotConfigured);
        }
        if now <= ctx.escalation_deadline {
            return Err(Error::NegotiationWindowNotPassed);
        }
        Ok((arbiter_cfg, ctx))
    }

    fn flag_dispute_internal(
        env: &Env,
        flagger: Address,
        reason: DisputeReason,
        reason_code: Option<u32>,
        evidence_hash: Option<BytesN<32>>,
    ) -> Result<(), Error> {
        let mut c = Self::load(env)?;
        Self::can_flag_dispute(&c, &flagger)?;
        if reason == DisputeReason::Grade {
            return Err(Error::GradeDisputeUseOperatorAppeals);
        }
        if evidence_hash.is_some() && Self::load_evidence(env).len() >= MAX_DISPUTE_EVIDENCE {
            return Err(Error::EvidenceCapReached);
        }
        flagger.require_auth();

        let now = env.ledger().timestamp();
        c.dispute_pre_status = c.status;
        c.dispute_deadline = now + c.remainder_window_secs;
        let escalation_deadline = env
            .storage()
            .instance()
            .get::<_, EscalationConfig>(&DataKey::EscalationConfig)
            .map_or(0, |cfg| now + cfg.negotiation_window_secs);
        if let Some(cfg) = Self::panel_config(env) {
            let commit_opens = now + cfg.negotiation_window_secs;
            let commit_deadline = commit_opens + cfg.commit_window_secs;
            let reveal_deadline = commit_deadline + cfg.reveal_window_secs;
            c.dispute_deadline = c.dispute_deadline.max(reveal_deadline);
            env.storage().instance().set(
                &DataKey::PanelState,
                &PanelState {
                    commit_opens,
                    commit_deadline,
                    reveal_deadline,
                    ballots: Vec::new(env),
                },
            );
        }
        let ctx = DisputeContext {
            reason,
            escalation_deadline,
            escalated: false,
        };
        Self::set_status(env, &mut c, Status::Disputed);
        Self::save(env, &c);
        env.storage().instance().set(&DataKey::DisputeContext, &ctx);
        if let Some(hash) = evidence_hash {
            Self::append_evidence(env, flagger.clone(), hash)?;
        }
        DisputeFlagged {
            flagger,
            pre_status: c.dispute_pre_status,
            deadline: c.dispute_deadline,
            reason_code,
        }
        .publish(env);
        Ok(())
    }

    fn can_fund_arbiter_fee(env: &Env, c: &Commitment, payer: &Address) -> Result<(), Error> {
        Self::require_status(c, Method::FundArbiterFee)?;
        let cfg: ArbiterConfig = env
            .storage()
            .instance()
            .get(&DataKey::ArbiterConfig)
            .ok_or(Error::ArbiterNotConfigured)?;
        let payer = payer.clone();
        if payer != c.buyer && payer != c.cooperative {
            return Err(Error::NotAParty);
        }
        let arb = Self::load_arbitration(env);
        if matches!(
            arb.phase,
            ArbitrationPhase::FeeFunded | ArbitrationPhase::Accepted
        ) {
            return Err(Error::ArbiterFeeAlreadyFunded);
        }
        let buyer_share = Self::bps_amount(cfg.fee_amount, cfg.buyer_fee_bps);
        let coop_share = cfg.fee_amount - buyer_share;
        if c.buyer != c.cooperative {
            if payer == c.buyer {
                if arb.buyer_fee_funded || (buyer_share == 0 && coop_share > 0) {
                    return Err(Error::ArbiterFeeAlreadyFunded);
                }
            } else if arb.cooperative_fee_funded || (coop_share == 0 && buyer_share > 0) {
                return Err(Error::ArbiterFeeAlreadyFunded);
            }
        }
        Ok(())
    }

    fn available_arbiter_fee_auth(env: &Env, c: &Commitment) -> Option<AuthParty> {
        let buyer_ok = Self::can_fund_arbiter_fee(env, c, &c.buyer).is_ok();
        let coop_ok = Self::can_fund_arbiter_fee(env, c, &c.cooperative).is_ok();
        match (buyer_ok, coop_ok) {
            (true, true) => Some(AuthParty::BuyerOrCooperative),
            (true, false) => Some(AuthParty::Buyer),
            (false, true) => Some(AuthParty::Cooperative),
            (false, false) => None,
        }
    }

    fn can_accept_arbitration(env: &Env, c: &Commitment) -> Result<(), Error> {
        Self::require_status(c, Method::AcceptArbitration)?;
        if !env.storage().instance().has(&DataKey::ArbiterConfig) {
            return Err(Error::ArbiterNotConfigured);
        }
        match Self::load_arbitration(env).phase {
            ArbitrationPhase::FeeFunded => Ok(()),
            ArbitrationPhase::Accepted => Err(Error::ArbitrationAlreadyAccepted),
            ArbitrationPhase::None | ArbitrationPhase::Funding => Err(Error::ArbiterFeeNotFunded),
        }
    }

    fn can_arbiter_rule_split(env: &Env, c: &Commitment, now: u64) -> Result<(), Error> {
        Self::require_status(c, Method::ArbiterRuleSplit)?;
        if !env.storage().instance().has(&DataKey::ArbiterConfig) {
            return Err(Error::ArbiterNotConfigured);
        }
        let arb = Self::load_arbitration(env);
        if arb.phase != ArbitrationPhase::Accepted {
            return Err(Error::ArbitrationNotAccepted);
        }
        if now > arb.ruling_deadline {
            return Err(Error::RulingWindowPassed);
        }
        Ok(())
    }

    fn can_forfeit_arbiter_bond(env: &Env, c: &Commitment, now: u64) -> Result<(), Error> {
        Self::require_status(c, Method::ForfeitArbiterBond)?;
        if !env.storage().instance().has(&DataKey::ArbiterConfig) {
            return Err(Error::ArbiterNotConfigured);
        }
        let arb = Self::load_arbitration(env);
        if arb.phase != ArbitrationPhase::Accepted {
            return Err(Error::ArbitrationNotAccepted);
        }
        if now <= arb.ruling_deadline {
            return Err(Error::RulingWindowNotPassed);
        }
        Ok(())
    }

    fn load_evidence(env: &Env) -> Vec<DisputeEvidence> {
        env.storage()
            .instance()
            .get(&DataKey::DisputeEvidence)
            .unwrap_or_else(|| Vec::new(env))
    }

    fn append_evidence(
        env: &Env,
        submitter: Address,
        evidence_hash: BytesN<32>,
    ) -> Result<(), Error> {
        let mut list = Self::load_evidence(env);
        let index = list.len();
        if index >= MAX_DISPUTE_EVIDENCE {
            return Err(Error::EvidenceCapReached);
        }
        list.push_back(DisputeEvidence {
            submitter: submitter.clone(),
            evidence_hash: evidence_hash.clone(),
            submitted_at: env.ledger().timestamp(),
        });
        env.storage()
            .instance()
            .set(&DataKey::DisputeEvidence, &list);
        EvidenceAdded {
            submitter,
            evidence_hash,
            index,
        }
        .publish(env);
        Ok(())
    }

    fn validate_init_params(
        env: &Env,
        terms: &CommitmentTerms,
        oracle_config: &Option<OracleConfig>,
        price_index_config: &Option<PriceIndexConfig>,
    ) -> Result<(), Error> {
        if env.storage().instance().has(&DataKey::Commitment) {
            return Err(Error::AlreadyInitialized);
        }
        if terms.total_amount <= 0 {
            return Err(Error::ZeroAmount);
        }
        // Upper bound first, before any bps-dependent arithmetic: see
        // `MAX_TOTAL_AMOUNT` and `Error::AmountTooLarge` (#249).
        if terms.total_amount > MAX_TOTAL_AMOUNT {
            return Err(Error::AmountTooLarge);
        }
        if terms.advance1_bps.saturating_add(terms.advance2_bps) > 10_000 {
            return Err(Error::InvalidBps);
        }
        if terms.claim_window_secs == 0
            || terms.remainder_window_secs == 0
            || terms.delivery_window_secs == 0
        {
            return Err(Error::InvalidWindow);
        }
        if terms.contracted_quantity == 0 {
            return Err(Error::InvalidQuantity);
        }
        if terms.grade_price_bps.is_empty() || terms.grade_price_bps.iter().any(|bps| bps > 10_000)
        {
            return Err(Error::InvalidGradeSchedule);
        }
        if terms.grade_price_bps.len() > MAX_GRADE_ENTRIES {
            return Err(Error::GradeScheduleTooLong);
        }
        if terms.floor_price_per_unit < 0 || terms.floor_price_per_unit > terms.total_amount {
            return Err(Error::InvalidFloorPrice);
        }
        if terms.caller_bounty_bps > MAX_CALLER_BOUNTY_BPS {
            return Err(Error::InvalidCallerBounty);
        }
        if terms.draft_expiry_secs > 0
            && env
                .ledger()
                .timestamp()
                .checked_add(terms.draft_expiry_secs)
                .is_none()
        {
            return Err(Error::InvalidWindow);
        }
        if let Some(oc) = oracle_config {
            oc.validate()?;
        }
        if let Some(pc) = price_index_config {
            if pc.max_age_secs == 0 || pc.participation_bps > 10_000 || pc.band_bps > 10_000 {
                return Err(Error::InvalidPriceIndexConfig);
            }
        }
        // #378: the margin is the cooperative's whole cut in Rung 3 and means
        // nothing in the others, so a non-zero one there is refused rather
        // than silently ignored.
        if terms.coop_margin_bps > 10_000
            || (terms.coop_margin_bps != 0 && terms.payout_rung != PayoutRung::DirectByDefault)
        {
            return Err(Error::InvalidCoopMargin);
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn save_initial_commitment(
        env: &Env,
        buyer: Address,
        cooperative: Address,
        warehouse_operator: Address,
        token: Address,
        terms: CommitmentTerms,
        meta: CommitmentMeta,
        oracle_config: Option<OracleConfig>,
        price_index_config: Option<PriceIndexConfig>,
        previous_escrow: Option<Address>,
    ) {
        let CommitmentTerms {
            total_amount,
            advance1_bps,
            advance2_bps,
            claim_window_secs,
            remainder_window_secs,
            delivery_window_secs,
            contracted_quantity,
            grade_price_bps,
            floor_price_per_unit,
            caller_bounty_bps,
            draft_expiry_secs,
            payout_rung,
            coop_margin_bps,
            wallet_rebind_cooldown_secs,
        } = terms;
        // Stored only when they differ from the Rung 1 defaults
        // `payout_terms` falls back to, so a default commitment's storage is
        // exactly what it was before these terms existed.
        if payout_rung != PayoutRung::Transparent || wallet_rebind_cooldown_secs != 0 {
            env.storage().instance().set(
                &DataKey::PayoutTerms,
                &PayoutTerms {
                    payout_rung,
                    coop_margin_bps,
                    wallet_rebind_cooldown_secs,
                },
            );
        }
        let created_at = env.ledger().timestamp();
        let draft_deadline = if draft_expiry_secs == 0 {
            0
        } else {
            created_at.saturating_add(draft_expiry_secs)
        };
        let commitment = Commitment {
            buyer,
            cooperative,
            warehouse_operator,
            token,
            total_amount,
            advance1_bps,
            advance2_bps,
            claim_window_secs,
            remainder_window_secs,
            status: Status::Draft,
            created_at,
            delivery_deadline: created_at + delivery_window_secs,
            advance1_deadline: 0,
            advance1_claimed: false,
            advance1_expired: false,
            advance2_deadline: 0,
            advance2_claimed: false,
            advance2_expired: false,
            remainder_deadline: 0,
            remainder_funded: false,
            contracted_quantity,
            grade_price_bps,
            delivered_quantity: 0,
            grade_index: 0,
            settlement_bps: 0,
            fx_resolved: false,
            fx_adjusted_total: 0,
            fx_shortfall_amount: 0,
            fx_shortfall_funded: false,
            fx_shortfall_deadline: 0,
            fx_quote_stale: false,
            fx_recorded_price: 0,
            fx_recorded_timestamp: 0,
            dispute_pre_status: Status::Draft,
            dispute_deadline: 0,
            dispute_count: 0,
            meta,
            previous_escrow,
            floor_price_per_unit,
            floor_topup_amount: 0,
            floor_topup_funded: false,
            floor_topup_deadline: 0,
            caller_bounty_bps,
            draft_deadline,
        };
        Self::save(env, &commitment);
        if let Some(oc) = oracle_config {
            env.storage().instance().set(&DataKey::OracleConfig, &oc);
        }
        if let Some(pc) = price_index_config {
            env.storage()
                .instance()
                .set(&DataKey::PriceIndexConfig, &pc);
        }
        CommitmentCreated {
            meta: commitment.meta.clone(),
        }
        .publish(env);
        Self::bump_instance_ttl(env);
    }

    /// Computes `floor(amount * bps / 10_000)` without overflowing `i128` for
    /// any non-negative `amount` and `bps <= 10_000` (#448).
    fn split_bps_safe(amount: i128, bps: u32) -> i128 {
        let bps = i128::from(bps);
        (amount / 10_000) * bps + (amount % 10_000) * bps / 10_000
    }

    fn load_arbitration(env: &Env) -> ArbitrationState {
        env.storage()
            .instance()
            .get(&DataKey::Arbitration)
            .unwrap_or_else(ArbitrationState::inactive)
    }

    fn save_arbitration(env: &Env, arb: &ArbitrationState) {
        env.storage().instance().set(&DataKey::Arbitration, arb);
    }

    fn refund_arbitration_on_early_exit(env: &Env, c: &Commitment, arb: &ArbitrationState) {
        let token_client = token::Client::new(env, &c.token);
        let contract_addr = env.current_contract_address();
        if arb.buyer_fee_paid != 0 {
            token_client.transfer(&contract_addr, &c.buyer, &arb.buyer_fee_paid);
            Payout {
                reason: symbol_short!("fee_ref"),
                to: c.buyer.clone(),
                amount: arb.buyer_fee_paid,
            }
            .publish(env);
        }
        if arb.cooperative_fee_paid != 0 {
            token_client.transfer(&contract_addr, &c.cooperative, &arb.cooperative_fee_paid);
            Payout {
                reason: symbol_short!("fee_ref"),
                to: c.cooperative.clone(),
                amount: arb.cooperative_fee_paid,
            }
            .publish(env);
        }
        if arb.bond_held != 0 {
            if let Some(cfg) = env
                .storage()
                .instance()
                .get::<_, ArbiterConfig>(&DataKey::ArbiterConfig)
            {
                token_client.transfer(&contract_addr, &cfg.arbiter, &arb.bond_held);
                Payout {
                    reason: symbol_short!("bond_ret"),
                    to: cfg.arbiter,
                    amount: arb.bond_held,
                }
                .publish(env);
            }
        }
    }

    fn execute_split_settlement(
        env: &Env,
        c: &mut Commitment,
        cooperative_bps: u32,
        outcome: DisputeOutcome,
        arb: &ArbitrationState,
        pay_arbiter: bool,
    ) {
        let arb_held = arb.total_held();
        let token_client = token::Client::new(env, &c.token);
        let contract_addr = env.current_contract_address();
        let total_balance = Self::escrow_principal(env, c);
        let escrow_balance = (total_balance - arb_held).max(0);
        let coop_amount = Self::bps_amount(escrow_balance, cooperative_bps);
        let buyer_amount = escrow_balance - coop_amount;

        // Effects before interactions — see `lock`'s comment for why.
        c.dispute_pre_status = Status::Draft;
        c.dispute_deadline = 0;
        Self::clear_dispute_records(env);
        if arb.phase != ArbitrationPhase::None {
            Self::save_arbitration(env, &ArbitrationState::inactive());
        }
        Self::set_status(env, c, Status::SettledBySplit);
        env.storage()
            .instance()
            .set(&DataKey::SplitPaid, &coop_amount);
        Self::save(env, c);

        if pay_arbiter {
            if arb_held != 0 {
                if let Some(cfg) = env
                    .storage()
                    .instance()
                    .get::<_, ArbiterConfig>(&DataKey::ArbiterConfig)
                {
                    token_client.transfer(&contract_addr, &cfg.arbiter, &arb_held);
                    Payout {
                        reason: symbol_short!("arb_pay"),
                        to: cfg.arbiter,
                        amount: arb_held,
                    }
                    .publish(env);
                }
            }
        } else if arb.phase != ArbitrationPhase::None {
            Self::refund_arbitration_on_early_exit(env, c, arb);
        }

        Self::disburse(
            env,
            c,
            soroban_sdk::vec![
                env,
                Self::leg(
                    PayoutParty::Cooperative,
                    &c.cooperative,
                    coop_amount,
                    symbol_short!("spl_coop"),
                ),
                Self::leg(
                    PayoutParty::Buyer,
                    &c.buyer,
                    buyer_amount,
                    symbol_short!("spl_buy"),
                ),
            ],
        );
        DisputeSplitSettled {
            outcome,
            cooperative_bps,
            cooperative_amount: coop_amount,
            buyer_amount,
        }
        .publish(env);
        DisputeEnded {
            outcome,
            restored: Status::SettledBySplit,
        }
        .publish(env);
    }

    /// The one place `status` is assigned after `initialize` — assigns and
    /// publishes the `status_changed` event together, so the "every real
    /// transition emits an event" property in `StatusChanged`'s doc holds by
    /// construction, not by convention.
    // ---------- yield-bearing escrow (#429, #430, #431) and receivables (#432) ----------

    fn yield_config(env: &Env) -> Option<YieldConfig> {
        env.storage().instance().get(&DataKey::YieldConfig)
    }

    fn load_yield(env: &Env) -> YieldState {
        env.storage()
            .instance()
            .get(&DataKey::YieldState)
            .unwrap_or_else(|| YieldState::empty(env))
    }

    fn save_yield(env: &Env, ys: &YieldState) {
        env.storage().instance().set(&DataKey::YieldState, ys);
    }

    /// The escrow's own liquid principal: its token balance minus arbitration
    /// money (fees and bond, never supplied, never part of the deal escrow)
    /// and minus yield withdrawn but not yet distributed.
    fn liquid_principal(env: &Env, c: &Commitment, ys: &YieldState) -> i128 {
        token::Client::new(env, &c.token).balance(&env.current_contract_address())
            - Self::load_arbitration(env).total_held()
            - ys.yield_held
            - Self::member_pool_held(env)
    }

    /// The deal principal every payout formula is computed against — what
    /// `token.balance(self)` meant before yield existed. For a commitment with
    /// no yield strategy it *is* the token balance, unchanged. With one, it
    /// adds back principal parked in the pool and leaves out undistributed
    /// yield and payouts already owed (queued pending withdrawals).
    ///
    /// Tokens held for members (#384) are never principal: an advance's
    /// members' part stays in the contract after the advance is claimed, and
    /// a cancellation or default sweep must not pay it out.
    fn escrow_principal(env: &Env, c: &Commitment) -> i128 {
        let balance = token::Client::new(env, &c.token).balance(&env.current_contract_address())
            - Self::member_pool_held(env);
        if Self::yield_config(env).is_none() {
            return balance;
        }
        let ys = Self::load_yield(env);
        balance + ys.principal_supplied - ys.yield_held - ys.pending_total()
    }

    /// Supplies `amount` of idle principal to the pool, authorizing exactly
    /// one `token.transfer(self, pool, amount)` for the pool to pull. A pool
    /// that fails or refuses leaves the funds liquid — `lock` never fails
    /// because of the pool. What actually left is measured, not trusted.
    fn pool_supply(
        env: &Env,
        c: &Commitment,
        cfg: &YieldConfig,
        ys: &mut YieldState,
        amount: i128,
    ) {
        if amount <= 0 {
            return;
        }
        let me = env.current_contract_address();
        let token_client = token::Client::new(env, &c.token);
        // Read first: the authorization below covers calls made by the *next*
        // contract call only, so nothing may run between it and `supply`.
        let before = token_client.balance(&me);
        env.authorize_as_current_contract(soroban_sdk::vec![
            env,
            InvokerContractAuthEntry::Contract(SubContractInvocation {
                context: ContractContext {
                    contract: c.token.clone(),
                    fn_name: Symbol::new(env, "transfer"),
                    args: (me.clone(), cfg.pool.clone(), amount).into_val(env),
                },
                sub_invocations: Vec::new(env),
            }),
        ]);
        let _ = env.try_invoke_contract::<Val, soroban_sdk::Error>(
            &cfg.pool,
            &Symbol::new(env, "supply"),
            (me.clone(), amount).into_val(env),
        );
        let supplied = (before - token_client.balance(&me)).clamp(0, amount);
        ys.principal_supplied += supplied;
    }

    /// Asks the pool for `amount` back and returns what actually arrived,
    /// measured by the escrow's own balance. Attribution is principal first:
    /// only what comes back beyond `principal_supplied` counts as yield. A
    /// failing call returns 0 and changes nothing.
    fn pool_withdraw(
        env: &Env,
        c: &Commitment,
        cfg: &YieldConfig,
        ys: &mut YieldState,
        amount: i128,
    ) -> i128 {
        if amount <= 0 {
            return 0;
        }
        let me = env.current_contract_address();
        let token_client = token::Client::new(env, &c.token);
        let before = token_client.balance(&me);
        let _ = env.try_invoke_contract::<Val, soroban_sdk::Error>(
            &cfg.pool,
            &Symbol::new(env, "withdraw"),
            (me.clone(), me.clone(), amount).into_val(env),
        );
        let received = (token_client.balance(&me) - before).max(0);
        if received > 0 {
            let principal = received.min(ys.principal_supplied);
            let yield_amount = received - principal;
            ys.principal_supplied -= principal;
            ys.yield_held += yield_amount;
        }
        received
    }

    /// The pool's reported value of this escrow's position, or `None` if the
    /// pool cannot answer (frozen, missing, or replying with a non-`i128`).
    fn pool_value(env: &Env, cfg: &YieldConfig) -> Option<i128> {
        match env.try_invoke_contract::<i128, soroban_sdk::Error>(
            &cfg.pool,
            &Symbol::new(env, "balance"),
            (env.current_contract_address(),).into_val(env),
        ) {
            Ok(Ok(v)) => Some(v.max(0)),
            _ => None,
        }
    }

    /// Withdraws the whole position: what the pool says it holds for us, or
    /// the principal on record if it cannot say.
    fn withdraw_all(env: &Env, c: &Commitment, cfg: &YieldConfig, ys: &mut YieldState) {
        let request = Self::pool_value(env, cfg).unwrap_or(ys.principal_supplied);
        Self::pool_withdraw(env, c, cfg, ys, request);
    }

    /// Insolvency check (#431): if the pool reports less than the principal
    /// supplied, the gap is written off — the owed legs in `ys.pending` are
    /// written down per the agreed `LossBearer` — and `principal_supplied`
    /// drops to what the pool can still return. A pool that cannot answer
    /// realizes nothing: illiquid is not insolvent.
    fn realize_pool_loss(env: &Env, cfg: &YieldConfig, ys: &mut YieldState) {
        let Some(value) = Self::pool_value(env, cfg) else {
            return;
        };
        if value >= ys.principal_supplied {
            return;
        }
        let loss = ys.principal_supplied - value;
        let unabsorbed = Self::write_down(&mut ys.pending, loss, cfg.loss_bearer);
        ys.principal_supplied = value;
        ys.loss_realized += loss;
        YieldLossRealized {
            loss,
            bearer: cfg.loss_bearer,
            unabsorbed,
        }
        .publish(env);
    }

    /// Writes `loss` off `legs` per `bearer`; returns what no leg could absorb.
    fn write_down(legs: &mut Vec<PendingWithdrawal>, loss: i128, bearer: LossBearer) -> i128 {
        let mut left = loss;
        if bearer == LossBearer::ProRata {
            let mut total = 0i128;
            for leg in legs.iter() {
                total += leg.amount;
            }
            if total > 0 {
                let base = loss.min(total);
                for i in 0..legs.len() {
                    let mut leg = legs.get_unchecked(i);
                    // `checked_mul`: a product that overflows skips the
                    // proportional cut for that leg; the sequential pass
                    // below still absorbs the whole loss.
                    let cut = leg
                        .amount
                        .checked_mul(base)
                        .map_or(0, |p| p / total)
                        .min(leg.amount)
                        .min(left);
                    leg.amount -= cut;
                    left -= cut;
                    legs.set(i, leg);
                }
            }
        }
        let order: [PayoutParty; 3] = match bearer {
            LossBearer::Cooperative => [
                PayoutParty::Cooperative,
                PayoutParty::Lender,
                PayoutParty::Buyer,
            ],
            LossBearer::Buyer | LossBearer::ProRata => [
                PayoutParty::Buyer,
                PayoutParty::Cooperative,
                PayoutParty::Lender,
            ],
        };
        for party in order {
            for i in 0..legs.len() {
                if left == 0 {
                    return 0;
                }
                let mut leg = legs.get_unchecked(i);
                if leg.party == party {
                    let cut = leg.amount.min(left);
                    leg.amount -= cut;
                    left -= cut;
                    legs.set(i, leg);
                }
            }
        }
        left
    }

    /// Pays queued payouts oldest first from liquid principal. Whatever stays
    /// unpaid stays queued; entries at index `first_new` or later were added
    /// by the current call, so their unpaid part is announced with
    /// `WithdrawalPending` (older entries were announced when first queued).
    fn pay_pending(env: &Env, c: &Commitment, ys: &mut YieldState, first_new: u32) {
        let token_client = token::Client::new(env, &c.token);
        let me = env.current_contract_address();
        let mut available = Self::liquid_principal(env, c, ys).max(0);
        let mut remaining = Vec::new(env);
        for (i, p) in ys.pending.iter().enumerate() {
            if p.amount <= 0 {
                continue;
            }
            let pay = p.amount.min(available);
            if pay > 0 {
                token_client.transfer(&me, &p.to, &pay);
                Payout {
                    reason: p.reason.clone(),
                    to: p.to.clone(),
                    amount: pay,
                }
                .publish(env);
                available -= pay;
            }
            let left = p.amount - pay;
            if left > 0 {
                if i as u32 >= first_new {
                    WithdrawalPending {
                        reason: p.reason.clone(),
                        to: p.to.clone(),
                        amount: left,
                    }
                    .publish(env);
                }
                remaining.push_back(PendingWithdrawal {
                    party: p.party,
                    to: p.to,
                    amount: left,
                    reason: p.reason,
                });
            }
        }
        ys.pending = remaining;
    }

    /// Pays out `ys.yield_held` per the agreed `YieldRecipient` (#430) and
    /// emits `YieldDistributed` — including a zero distribution, so every
    /// terminal path of a yield-configured commitment leaves the event behind.
    /// Yield is only paid once nothing is pending: owed principal comes first.
    fn distribute_yield(env: &Env, c: &Commitment, cfg: &YieldConfig, ys: &mut YieldState) {
        let total = if ys.pending.is_empty() {
            ys.yield_held.max(0)
        } else {
            0
        };
        let cooperative_amount = match cfg.recipient {
            YieldRecipient::Buyer => 0,
            YieldRecipient::Cooperative => total,
            YieldRecipient::Split(bps) => Self::bps_amount(total, bps),
        };
        let buyer_amount = total - cooperative_amount;
        let token_client = token::Client::new(env, &c.token);
        let me = env.current_contract_address();
        for (to, amount) in [
            (&c.buyer, buyer_amount),
            (&c.cooperative, cooperative_amount),
        ] {
            if amount > 0 {
                token_client.transfer(&me, to, &amount);
                Payout {
                    reason: symbol_short!("yield"),
                    to: to.clone(),
                    amount,
                }
                .publish(env);
            }
        }
        ys.yield_held -= total;
        ys.yield_distributed += total;
        YieldDistributed {
            recipient: cfg.recipient,
            buyer_amount,
            cooperative_amount,
            total,
        }
        .publish(env);
    }

    /// Splits each cooperative leg into a lender leg (first, up to what is
    /// left of `amount_cap`) and a cooperative remainder (#432). Buyer legs
    /// pass through untouched. No assignment on record: `legs` unchanged.
    fn apply_receivable(env: &Env, legs: Vec<PendingWithdrawal>) -> Vec<PendingWithdrawal> {
        let Some(mut r) = env
            .storage()
            .instance()
            .get::<_, ReceivableAssignment>(&DataKey::Receivable)
        else {
            return legs;
        };
        let mut out = Vec::new(env);
        let mut changed = false;
        for leg in legs.iter() {
            let room = r.amount_cap - r.paid;
            if leg.party != PayoutParty::Cooperative || leg.amount <= 0 || room <= 0 {
                out.push_back(leg);
                continue;
            }
            let to_lender = leg.amount.min(room);
            r.paid += to_lender;
            changed = true;
            out.push_back(PendingWithdrawal {
                party: PayoutParty::Lender,
                to: r.lender.clone(),
                amount: to_lender,
                reason: leg.reason.clone(),
            });
            if leg.amount > to_lender {
                out.push_back(PendingWithdrawal {
                    party: PayoutParty::Cooperative,
                    to: leg.to,
                    amount: leg.amount - to_lender,
                    reason: leg.reason,
                });
            }
        }
        if changed {
            env.storage().instance().set(&DataKey::Receivable, &r);
        }
        out
    }

    fn leg(party: PayoutParty, to: &Address, amount: i128, reason: Symbol) -> PendingWithdrawal {
        PendingWithdrawal {
            party,
            to: to.clone(),
            amount,
            reason,
        }
    }

    // No yield strategy: apply the receivable split and transfer each
    // non-zero leg — byte-for-byte the pre-yield behaviour when no
    // receivable is on record. With one: queue the legs behind any older
    // pending payouts, realize a pool loss per the `LossBearer`, split the
    // new cooperative legs for the lender, unwind the pool, pay what is
    // liquid (queueing the rest), and distribute the yield.
    /// Every terminal payout goes through here: the legs are the path's
    /// principal entitlements (computed against `escrow_principal`), in the
    /// order their `Payout` events have always been emitted.
    fn disburse(env: &Env, c: &Commitment, legs: Vec<PendingWithdrawal>) {
        let Some(cfg) = Self::yield_config(env) else {
            let token_client = token::Client::new(env, &c.token);
            let me = env.current_contract_address();
            for leg in Self::apply_receivable(env, legs).iter() {
                if leg.amount > 0 {
                    token_client.transfer(&me, &leg.to, &leg.amount);
                    Payout {
                        reason: leg.reason,
                        to: leg.to,
                        amount: leg.amount,
                    }
                    .publish(env);
                }
            }
            return;
        };
        let mut ys = Self::load_yield(env);
        let first_new = ys.pending.len();
        for leg in legs.iter() {
            ys.pending.push_back(leg);
        }
        Self::realize_pool_loss(env, &cfg, &mut ys);
        let mut queue = Vec::new(env);
        let mut fresh = Vec::new(env);
        for (i, p) in ys.pending.iter().enumerate() {
            if (i as u32) < first_new {
                queue.push_back(p);
            } else {
                fresh.push_back(p);
            }
        }
        for p in Self::apply_receivable(env, fresh).iter() {
            queue.push_back(p);
        }
        ys.pending = queue;
        Self::withdraw_all(env, c, &cfg, &mut ys);
        Self::pay_pending(env, c, &mut ys, first_new);
        Self::distribute_yield(env, c, &cfg, &mut ys);
        Self::save_yield(env, &ys);
    }

    /// A tranche claim or reclaim payout. No yield strategy: a plain transfer,
    /// as before. With one: older pending payouts are paid first, the pool is
    /// asked just in time for whatever this payout lacks, and any part it
    /// still cannot cover is queued (#431) instead of failing the call.
    fn pay_tranche(env: &Env, c: &Commitment, leg: PendingWithdrawal) {
        if leg.amount <= 0 {
            return;
        }
        let Some(cfg) = Self::yield_config(env) else {
            token::Client::new(env, &c.token).transfer(
                &env.current_contract_address(),
                &leg.to,
                &leg.amount,
            );
            return;
        };
        let mut ys = Self::load_yield(env);
        let first_new = ys.pending.len();
        Self::pay_pending(env, c, &mut ys, first_new);
        let liquid = Self::liquid_principal(env, c, &ys);
        // Liquid principal is negative when tokens owed to members (#384) are
        // still supplied: withdraw enough to cover them as well as this leg.
        // Nothing is withdrawn when liquid funds already cover it, as
        // `pool_withdraw` ignores an amount of zero or less.
        Self::pool_withdraw(env, c, &cfg, &mut ys, leg.amount - liquid);
        let pay = leg.amount.min(Self::liquid_principal(env, c, &ys).max(0));
        if pay > 0 {
            token::Client::new(env, &c.token).transfer(
                &env.current_contract_address(),
                &leg.to,
                &pay,
            );
        }
        if leg.amount > pay {
            let owed = leg.amount - pay;
            WithdrawalPending {
                reason: leg.reason.clone(),
                to: leg.to.clone(),
                amount: owed,
            }
            .publish(env);
            ys.pending.push_back(PendingWithdrawal {
                amount: owed,
                ..leg
            });
        }
        Self::save_yield(env, &ys);
    }

    fn can_configure_yield(env: &Env, c: &Commitment) -> Result<(), Error> {
        Self::require_status(c, Method::ConfigureYield)?;
        if env.storage().instance().has(&DataKey::YieldConfig) {
            return Err(Error::YieldAlreadyConfigured);
        }
        Ok(())
    }

    fn can_retry_withdrawal(env: &Env, c: &Commitment) -> Result<(), Error> {
        Self::require_status(c, Method::RetryWithdrawal)?;
        let Some(cfg) = Self::yield_config(env) else {
            return Err(Error::YieldNotConfigured);
        };
        let ys = Self::load_yield(env);
        // Accrued yield that a short-paying pool kept back at the terminal
        // unwind is in neither `principal_supplied` nor `yield_held`, so the
        // pool is asked too; without that, the yield would be stranded (#437).
        let terminal_leftover = TERMINAL.contains(&c.status)
            && (ys.principal_supplied > 0
                || ys.yield_held > 0
                || Self::pool_value(env, &cfg).is_some_and(|v| v > 0));
        if ys.pending.is_empty() && !terminal_leftover {
            return Err(Error::NoPendingWithdrawal);
        }
        Ok(())
    }

    fn can_assign_receivable(env: &Env, c: &Commitment) -> Result<(), Error> {
        Self::require_status(c, Method::AssignReceivable)?;
        if env.storage().instance().has(&DataKey::Receivable) {
            return Err(Error::ReceivableAlreadyAssigned);
        }
        Ok(())
    }

    fn can_revoke_receivable(env: &Env, c: &Commitment) -> Result<(), Error> {
        Self::require_status(c, Method::RevokeReceivable)?;
        if !env.storage().instance().has(&DataKey::Receivable) {
            return Err(Error::ReceivableNotAssigned);
        }
        Ok(())
    }

    fn set_status(env: &Env, c: &mut Commitment, next: Status) {
        let from = c.status;
        c.status = next;
        StatusChanged { from, to: next }.publish(env);
        if Self::status_is_terminal(&next) {
            Self::extend_member_claim_window(env, c);
        }
    }

    fn bps_amount(total: i128, bps: u32) -> i128 {
        total * i128::from(bps) / 10_000
    }

    /// Applies the optional index-linked adjustment to the settlement total
    /// (#455): measures the index's move since the base captured at `lock`,
    /// scales it by `participation_bps`, clamps it to ±`band_bps`, and
    /// applies it to `total`. Any missing/stale/malformed input returns
    /// `total` unchanged — the fixed-price fallback.
    fn adjust_for_price_index(env: &Env, total: i128) -> i128 {
        let Some(pc) = env
            .storage()
            .instance()
            .get::<_, PriceIndexConfig>(&DataKey::PriceIndexConfig)
        else {
            return total;
        };
        let Some(base) = env
            .storage()
            .instance()
            .get::<_, i128>(&DataKey::PriceIndexBase)
        else {
            return total;
        };
        if base <= 0 || total <= 0 {
            return total;
        }
        let Ok(current) = Self::read_sep40_rate(
            env,
            &pc.oracle_contract,
            &ReflectorAsset::Other(pc.price_asset.clone()),
            pc.max_age_secs,
        ) else {
            return total;
        };
        if current.price <= 0 {
            return total;
        }

        let Some(delta) = current.price.checked_sub(base) else {
            return total;
        };
        let Some(raw_move_bps) = delta.checked_mul(10_000).map(|v| v / base) else {
            return total;
        };
        let Some(participated) = raw_move_bps
            .checked_mul(i128::from(pc.participation_bps))
            .map(|v| v / 10_000)
        else {
            return total;
        };
        let band = i128::from(pc.band_bps);
        let clamped = participated.clamp(-band, band);
        let Some(adjusted) = total.checked_mul(10_000 + clamped).map(|v| v / 10_000) else {
            return total;
        };
        adjusted
    }

    /// Minimum total payout guaranteed by `floor_price_per_unit` for the
    /// attested `delivered_quantity`, capped at `total_amount` (#451).
    /// Returns `0` when the floor price is disabled (`floor_price_per_unit == 0`).
    fn floor_amount(c: &Commitment) -> i128 {
        if c.floor_price_per_unit <= 0 {
            return 0;
        }
        i128::from(c.delivered_quantity)
            .saturating_mul(c.floor_price_per_unit)
            .min(c.total_amount)
    }

    /// Evaluates whether a non-oracle commitment with an active floor price
    /// needs a buyer top-up given the current `available_balance` in escrow
    /// (#451). Opens a `remainder_window_secs` top-up window when needed.
    fn maybe_open_floor_topup(
        env: &Env,
        c: &mut Commitment,
        available_balance: i128,
    ) -> Result<Option<(i128, u64)>, Error> {
        if c.floor_price_per_unit <= 0
            || c.floor_topup_amount > 0
            || Self::tranches_resolved(env, c).is_err()
        {
            return Ok(None);
        }
        let floor_total = Self::floor_amount(c);
        let claimed_by_coop = Self::claimed_by_coop(c, &Self::load_extra_tranches(env));
        let floor_owed = (floor_total - claimed_by_coop).max(0);
        let topup = (floor_owed - available_balance).max(0);
        if topup > 0 {
            let deadline = env
                .ledger()
                .timestamp()
                .checked_add(c.remainder_window_secs)
                .ok_or(Error::InvalidWindow)?;
            c.floor_topup_amount = topup;
            c.floor_topup_funded = false;
            c.floor_topup_deadline = deadline;
            Ok(Some((topup, deadline)))
        } else {
            Ok(None)
        }
    }

    /// Overflow-free `balance * bps / 10_000` for caller bounties (#453).
    fn bounty_amount(balance: i128, bps: u32) -> i128 {
        if balance <= 0 || bps == 0 {
            return 0;
        }
        let bps = i128::from(bps);
        (balance / 10_000) * bps + (balance % 10_000) * bps / 10_000
    }

    fn validate_bounty_recipient(env: &Env, caller: &Option<Address>) -> Result<(), Error> {
        if let Some(recipient) = caller {
            if *recipient == env.current_contract_address() {
                return Err(Error::InvalidBountyRecipient);
            }
        }
        Ok(())
    }

    fn sweep_with_optional_bounty(
        env: &Env,
        c: &Commitment,
        party: PayoutParty,
        beneficiary: &Address,
        reason: Symbol,
        caller: Option<Address>,
    ) {
        let balance = Self::escrow_principal(env, c);
        if balance <= 0 {
            Self::disburse(env, c, soroban_sdk::vec![env]);
            return;
        }
        let bounty = match (&caller, c.caller_bounty_bps) {
            (Some(_), bps) if bps > 0 => Self::bounty_amount(balance, bps),
            _ => 0,
        };
        let beneficiary_amount = balance - bounty;
        if bounty > 0 {
            if let Some(recipient) = caller {
                let token_client = token::Client::new(env, &c.token);
                let contract_addr = env.current_contract_address();
                token_client.transfer(&contract_addr, &recipient, &bounty);
                CallerBountyPaid {
                    reason: reason.clone(),
                    caller: recipient,
                    amount: bounty,
                }
                .publish(env);
            }
        }
        Self::disburse(
            env,
            c,
            soroban_sdk::vec![
                env,
                Self::leg(party, beneficiary, beneficiary_amount, reason)
            ],
        );
    }

    fn do_expire_remainder_window(env: &Env, caller: Option<Address>) -> Result<(), Error> {
        let mut c = Self::load(env)?;
        Self::can_expire_remainder_window(&c, env.ledger().timestamp())?;
        Self::validate_bounty_recipient(env, &caller)?;

        // Effects before interaction — see `lock`'s comment for why.
        Self::set_status(env, &mut c, Status::Defaulted);
        Self::save(env, &c);

        Self::sweep_with_optional_bounty(
            env,
            &c,
            PayoutParty::Cooperative,
            &c.cooperative,
            symbol_short!("exp_rem"),
            caller,
        );
        Ok(())
    }

    fn do_expire_delivery_window(env: &Env, caller: Option<Address>) -> Result<(), Error> {
        let mut c = Self::load(env)?;
        Self::can_expire_delivery_window(&c, env.ledger().timestamp())?;
        Self::validate_bounty_recipient(env, &caller)?;

        // Effects before interaction — see `lock`'s comment for why.
        Self::set_status(env, &mut c, Status::Forfeited);
        Self::save(env, &c);

        Self::sweep_with_optional_bounty(
            env,
            &c,
            PayoutParty::Buyer,
            &c.buyer,
            symbol_short!("exp_del"),
            caller,
        );
        Ok(())
    }

    fn do_expire_fx_shortfall_window(env: &Env, caller: Option<Address>) -> Result<(), Error> {
        let mut c = Self::load(env)?;
        Self::can_expire_fx_shortfall_window(&c, env.ledger().timestamp())?;
        Self::validate_bounty_recipient(env, &caller)?;

        // Effects before interaction — see `lock`'s comment for why.
        Self::set_status(env, &mut c, Status::Defaulted);
        Self::save(env, &c);

        Self::sweep_with_optional_bounty(
            env,
            &c,
            PayoutParty::Cooperative,
            &c.cooperative,
            symbol_short!("exp_fx"),
            caller,
        );
        Ok(())
    }

    fn checked_fx_conversion(ngn_owed: i128, price: i128, decimals: u32) -> Result<i128, Error> {
        let numerator = ngn_owed
            .checked_mul(price)
            .ok_or(Error::OracleConversionOutOfRange)?;
        let divisor = 10i128
            .checked_pow(decimals)
            .ok_or(Error::OracleConversionOutOfRange)?;
        Ok(numerator / divisor)
    }

    /// Calls `require_auth()` once per distinct address, in first-seen order.
    ///
    /// Soroban's auth manager rejects a *second* `require_auth()` for the same
    /// address within a single call frame: the frame is already marked
    /// authorized and there is no further matching auth entry left to consume,
    /// so the host raises `Auth/InvalidAction` and the whole invocation aborts.
    /// When one address legitimately holds two of a commitment's named roles —
    /// a cooperative that also operates the warehouse, the realistic
    /// two-of-three case — blindly asking twice turns a valid single-signature
    /// authorization into a hard failure. Every multi-party check in this
    /// contract routes through here rather than calling `require_auth()`
    /// directly. The behavior is pinned by the `#139`/`#140` auth tests, which
    /// exercise it against genuinely distinct `MockAuth` entries instead of
    /// `mock_all_auths()` (whose recording mode silently tolerates the
    /// duplicate).
    fn require_once_each(addresses: &[&Address]) {
        for (i, addr) in addresses.iter().enumerate() {
            if addresses[..i].iter().all(|seen| seen != addr) {
                addr.require_auth();
            }
        }
    }

    /// The portion of `total_amount` that `lock` actually escrows —
    /// `advance1_bps + advance2_bps`. See module docs for why funding is
    /// split into this plus `fund_remainder`'s share instead of all at
    /// `lock`, the way earlier versions of this contract worked.
    ///
    /// Rounding: this floors the combined basis points once, while each
    /// tranche payout floors separately, so up to one token unit per
    /// commitment can stay in the contract after both advances are claimed.
    /// It is never lost — every terminal path sweeps `balance()`: `cancel`
    /// and `reclaim_on_nondelivery` refund it to the buyer, `settle` refunds
    /// it to the buyer unless the settlement obligation still exceeds the
    /// balance (then it goes to the cooperative with the rest), and
    /// `expire_remainder_window`/`expire_fx_shortfall_window` sweep it to the
    /// cooperative. Pinned by `tests/rounding_dust.rs` (#259).
    fn deposit_amount(c: &Commitment) -> i128 {
        Self::bps_amount(
            c.total_amount,
            c.advance1_bps.saturating_add(c.advance2_bps),
        )
    }

    /// What `fund_remainder` still has to escrow: `total_amount` minus the
    /// deposit `lock` already took. Zero exactly when the two advances add up
    /// to 10_000 bps on an amount large enough for the floor in
    /// `deposit_amount` to be exact — the fully-prepaid case #275 is about,
    /// where `ready_for_delivery` marks the remainder funded rather than
    /// asking the buyer for a zero-value transfer.
    fn remainder_amount(c: &Commitment) -> i128 {
        c.total_amount - Self::deposit_amount(c)
    }

    fn load_extra_tranches(env: &Env) -> Vec<ExtraTranche> {
        env.storage()
            .instance()
            .get(&DataKey::ExtraTranches)
            .unwrap_or_else(|| Vec::new(env))
    }

    fn save_extra_tranches(env: &Env, extra: &Vec<ExtraTranche>) {
        env.storage().instance().set(&DataKey::ExtraTranches, extra);
    }

    fn total_tranche_count(extra: &Vec<ExtraTranche>) -> u32 {
        2u32.saturating_add(extra.len())
    }

    fn total_advance_bps(c: &Commitment, extra: &Vec<ExtraTranche>) -> u32 {
        let mut sum = u64::from(c.advance1_bps) + u64::from(c.advance2_bps);
        for t in extra.iter() {
            sum = sum.saturating_add(u64::from(t.bps));
        }
        if sum > u64::from(u32::MAX) {
            u32::MAX
        } else {
            sum as u32
        }
    }

    fn extra_funded_amount(c: &Commitment, extra: &Vec<ExtraTranche>) -> i128 {
        let mut sum = 0i128;
        for t in extra.iter() {
            sum += Self::bps_amount(c.total_amount, t.bps);
        }
        sum
    }

    /// What `fund_remainder` still owes after both the initial deposit and
    /// any consented mid-season tranches (each funded in full by its own
    /// `add_tranche` call) have been accounted for.
    fn remainder_amount_with(c: &Commitment, extra: &Vec<ExtraTranche>) -> i128 {
        c.total_amount - Self::deposit_amount(c) - Self::extra_funded_amount(c, extra)
    }

    /// Sum of advance tranches already claimed by the cooperative (#285).
    fn claimed_by_coop(c: &Commitment, extra: &Vec<ExtraTranche>) -> i128 {
        let mut sum = (if c.advance1_claimed {
            Self::bps_amount(c.total_amount, c.advance1_bps)
        } else {
            0
        }) + (if c.advance2_claimed {
            Self::bps_amount(c.total_amount, c.advance2_bps)
        } else {
            0
        });
        for t in extra.iter() {
            if t.claimed {
                sum += Self::bps_amount(c.total_amount, t.bps);
            }
        }
        sum
    }

    /// Sum of advance tranches already reclaimed by the buyer after expiry (#285).
    fn reclaimed_by_buyer(c: &Commitment, extra: &Vec<ExtraTranche>) -> i128 {
        let mut sum = (if c.advance1_expired {
            Self::bps_amount(c.total_amount, c.advance1_bps)
        } else {
            0
        }) + (if c.advance2_expired {
            Self::bps_amount(c.total_amount, c.advance2_bps)
        } else {
            0
        });
        for t in extra.iter() {
            if t.expired {
                sum += Self::bps_amount(c.total_amount, t.bps);
            }
        }
        sum
    }

    fn can_add_tranche(c: &Commitment, extra: &Vec<ExtraTranche>) -> Result<(), Error> {
        Self::require_status(c, Method::AddTranche)?;
        if Self::total_tranche_count(extra) >= MAX_TRANCHES {
            return Err(Error::TrancheCapReached);
        }
        Ok(())
    }

    // -- receivable arithmetic (#433) --
    //
    // Each helper works in *lifetime* totals — everything the cooperative
    // ends up with, advances included — because that is the quantity
    // `settle` and the default sweeps fix. `get_receivable_view` subtracts what
    // has already been paid.

    /// What the cooperative holds once `settle` pays an entitlement of
    /// `adjusted_total` out of `pot`, the funds not returned to the buyer.
    /// Advances are never clawed back, hence the floor.
    fn coop_total_at_settlement(adjusted_total: i128, claimed: i128, pot: i128) -> i128 {
        adjusted_total.max(claimed).min(pot)
    }

    /// What the cooperative has been paid so far.
    fn paid_to_coop(env: &Env, c: &Commitment, status: Status) -> i128 {
        let extra = Self::load_extra_tranches(env);
        let claimed = Self::claimed_by_coop(c, &extra);
        let reclaimed = Self::reclaimed_by_buyer(c, &extra);
        // The share is chosen when the split is made, so it is recorded then
        // rather than derived here. A `SplitFunds` ruling ends in `Settled`.
        let split: Option<i128> = env.storage().instance().get(&DataKey::SplitPaid);
        if let Some(split) = split {
            return claimed + split;
        }
        match status {
            Status::Settled => {
                let (adjusted_total, top_up) = if c.fx_resolved {
                    (c.fx_adjusted_total, c.fx_shortfall_amount)
                } else {
                    (Self::bps_amount(c.total_amount, c.settlement_bps), 0)
                };
                Self::coop_total_at_settlement(
                    adjusted_total,
                    claimed,
                    c.total_amount + top_up - reclaimed,
                )
            }
            // Both default sweeps pay out the whole escrow: the deposit when
            // the remainder was never funded, everything otherwise.
            Status::Defaulted if c.remainder_funded => c.total_amount - reclaimed,
            Status::Defaulted => Self::deposit_amount(c) - reclaimed,
            _ => claimed,
        }
    }

    /// What the buyer has escrowed since `lock`, without an FX top-up. Once a
    /// top-up is funded, settling already pays out the whole escrow, so the
    /// best case of a resumed commitment includes it.
    fn funded_total(c: &Commitment) -> i128 {
        if c.remainder_funded {
            c.total_amount
        } else {
            Self::deposit_amount(c)
        }
    }

    /// The advances still unresolved, as `(claimable, lapsed)`: what the
    /// cooperative can still claim, and what only the buyer can now take.
    fn open_advances(env: &Env, c: &Commitment) -> (i128, i128) {
        let now = env.ledger().timestamp();
        let mut claimable = 0;
        let mut lapsed = 0;
        for (bps, deadline, resolved) in [
            (
                c.advance1_bps,
                c.advance1_deadline,
                c.advance1_claimed || c.advance1_expired,
            ),
            (
                c.advance2_bps,
                c.advance2_deadline,
                c.advance2_claimed || c.advance2_expired,
            ),
        ] {
            if resolved {
                continue;
            }
            let amount = Self::bps_amount(c.total_amount, bps);
            // A deadline of 0 is a window that has not opened yet.
            if deadline == 0 || now <= deadline {
                claimable += amount;
            } else {
                lapsed += amount;
            }
        }
        (claimable, lapsed)
    }

    /// The worst and best lifetime totals once delivery is attested.
    fn coop_total_after_delivery(
        env: &Env,
        c: &Commitment,
        fx_pending: bool,
    ) -> (i128, Option<i128>) {
        let claimed = Self::claimed_by_coop(c, &Self::load_extra_tranches(env));
        let pot = c.total_amount - Self::reclaimed_by_buyer(c, &Self::load_extra_tranches(env));

        if c.fx_resolved {
            let funded = Self::coop_total_at_settlement(
                c.fx_adjusted_total,
                claimed,
                pot + c.fx_shortfall_amount,
            );
            if c.fx_shortfall_funded {
                return (funded, Some(funded));
            }
            // Unpaid, the top-up ends in a default that sweeps the escrow.
            let best = if env.ledger().timestamp() > c.fx_shortfall_deadline {
                pot
            } else {
                funded
            };
            return (pot, Some(best));
        }

        // Worst case: the cooperative misses every advance it has not
        // claimed. Best case: it claims every one that has not lapsed.
        let (claimable, lapsed) = Self::open_advances(env, c);
        if fx_pending && c.settlement_bps > 0 {
            return (claimed, None);
        }
        let adjusted_total = Self::bps_amount(c.total_amount, c.settlement_bps);
        (
            Self::coop_total_at_settlement(adjusted_total, claimed, pot - claimable - lapsed),
            Some(Self::coop_total_at_settlement(
                adjusted_total,
                claimed + claimable,
                pot - lapsed,
            )),
        )
    }

    /// The best lifetime total while delivery is not attested. The worst is
    /// always what was already paid, so it needs no helper.
    fn best_coop_total_before_delivery(
        env: &Env,
        c: &Commitment,
        status: Status,
        fx_pending: bool,
    ) -> Option<i128> {
        let now = env.ledger().timestamp();
        let overdue = now > c.delivery_deadline;
        // `lock` refuses from here on, so nothing can ever be escrowed.
        if status == Status::Draft && overdue {
            return Some(0);
        }

        let (claimable, lapsed) = Self::open_advances(env, c);
        let claimed = Self::claimed_by_coop(c, &Self::load_extra_tranches(env)) + claimable;
        let reclaimed = Self::reclaimed_by_buyer(c, &Self::load_extra_tranches(env));
        let mut best = claimed;

        // The buyer defaults on the remainder. The sweep includes a lapsed
        // advance the buyer has not reclaimed.
        if !c.remainder_funded && Self::remainder_amount(c) > 0 {
            best = best.max(Self::deposit_amount(c) - reclaimed);
        }

        // A full delivery at the best agreed grade settles.
        let remainder_possible =
            c.remainder_funded || c.remainder_deadline == 0 || now <= c.remainder_deadline;
        if !overdue && remainder_possible {
            let best_bps = c.grade_price_bps.iter().max().unwrap_or(0);
            if fx_pending && best_bps > 0 {
                return None;
            }
            best = best.max(Self::coop_total_at_settlement(
                Self::bps_amount(c.total_amount, best_bps),
                claimed,
                c.total_amount - reclaimed - lapsed,
            ));
        }
        Some(best)
    }

    fn risk_reasons(
        env: &Env,
        c: &Commitment,
        status: Status,
        fx_pending: bool,
    ) -> Vec<RiskReason> {
        let before_delivery = PRE_DELIVERY.contains(&status);
        let live = before_delivery || status == Status::Delivered;
        let mut reasons = Vec::new(env);
        for (applies, reason) in [
            (c.status == Status::Disputed, RiskReason::Disputed),
            (status == Status::Draft, RiskReason::NotFunded),
            (
                live && Self::tranches_resolved(env, c).is_err(),
                RiskReason::AdvanceUnresolved,
            ),
            (
                before_delivery && !c.remainder_funded && Self::remainder_amount(c) > 0,
                RiskReason::RemainderUnfunded,
            ),
            (before_delivery, RiskReason::DeliveryUnconfirmed),
            (
                before_delivery && env.ledger().timestamp() > c.delivery_deadline,
                RiskReason::DeliveryOverdue,
            ),
            (live && fx_pending, RiskReason::FxUnresolved),
            (
                live && c.fx_shortfall_amount > 0 && !c.fx_shortfall_funded,
                RiskReason::FxShortfallUnfunded,
            ),
        ] {
            if applies {
                reasons.push_back(reason);
            }
        }
        reasons
    }

    /// Field accessors for a given tranche, so `claim_tranche`/
    /// `reclaim_tranche`/`open_tranche` have one implementation shared by
    /// both `_1` and `_2` entry points instead of two copies that could
    /// silently drift apart.
    fn tranche_bps(c: &Commitment, t: Tranche) -> &u32 {
        match t {
            Tranche::One => &c.advance1_bps,
            Tranche::Two => &c.advance2_bps,
        }
    }

    fn tranche_mut(c: &mut Commitment, t: Tranche) -> TrancheRef<'_> {
        match t {
            Tranche::One => TrancheRef {
                deadline: &mut c.advance1_deadline,
                claimed: &mut c.advance1_claimed,
                expired: &mut c.advance1_expired,
            },
            Tranche::Two => TrancheRef {
                deadline: &mut c.advance2_deadline,
                claimed: &mut c.advance2_claimed,
                expired: &mut c.advance2_expired,
            },
        }
    }

    /// The transition-table row for opening a tranche's window. Which
    /// status admits each tranche is declared in `Method::allowed_from`, not
    /// here — this only names which row applies.
    fn open_tranche_method(t: Tranche) -> Method {
        match t {
            Tranche::One => Method::ReleaseAdvance1,
            Tranche::Two => Method::ReleaseAdvance2,
        }
    }

    /// The transition-table row for claiming a tranche. That row is
    /// deliberately ungated (`None`) — see `Method`'s doc — so this is only
    /// the name of the row, not an extra status rule.
    fn claim_tranche_method(t: Tranche) -> Method {
        match t {
            Tranche::One => Method::ClaimAdvance1,
            Tranche::Two => Method::ClaimAdvance2,
        }
    }

    /// The transition-table row for reclaiming a tranche; ungated for the
    /// same reason as `claim_tranche_method`.
    fn reclaim_tranche_method(t: Tranche) -> Method {
        match t {
            Tranche::One => Method::ReclaimAdvance1,
            Tranche::Two => Method::ReclaimAdvance2,
        }
    }

    fn tranche_next_status(t: Tranche) -> Status {
        match t {
            Tranche::One => Status::Advance1Released,
            Tranche::Two => Status::Advance2Released,
        }
    }

    fn can_open_tranche(c: &Commitment, t: Tranche) -> Result<(), Error> {
        Self::require_status(c, Self::open_tranche_method(t))
    }

    fn can_claim_tranche(c: &mut Commitment, t: Tranche, now: u64) -> Result<(), Error> {
        // Asks the table for this method's status rule (which is `None`:
        // an opened window stays claimable whatever the status has since
        // become) so every public method's rule is consulted in one place.
        Self::require_status(c, Self::claim_tranche_method(t))?;
        let tranche = Self::tranche_mut(c, t);
        if *tranche.deadline == 0 {
            return Err(Error::NotYetOpened);
        }
        if *tranche.claimed {
            return Err(Error::AlreadyClaimed);
        }
        if *tranche.expired {
            return Err(Error::AlreadyExpired);
        }
        if now > *tranche.deadline {
            return Err(Error::ClaimWindowPassed);
        }
        Ok(())
    }

    fn can_reclaim_tranche(c: &mut Commitment, t: Tranche, now: u64) -> Result<(), Error> {
        // Ungated row, same reasoning as `can_claim_tranche` above.
        Self::require_status(c, Self::reclaim_tranche_method(t))?;
        let tranche = Self::tranche_mut(c, t);
        if *tranche.deadline == 0 {
            return Err(Error::NotYetOpened);
        }
        if *tranche.claimed {
            return Err(Error::AlreadyClaimed);
        }
        if *tranche.expired {
            return Err(Error::AlreadyExpired);
        }
        if now <= *tranche.deadline {
            return Err(Error::ClaimWindowNotPassed);
        }
        Ok(())
    }

    fn open_tranche(env: &Env, t: Tranche) -> Result<(), Error> {
        let mut c = Self::load(env)?;
        Self::can_open_tranche(&c, t)?;
        let deadline = env.ledger().timestamp() + c.claim_window_secs;
        *Self::tranche_mut(&mut c, t).deadline = deadline;
        Self::set_status(env, &mut c, Self::tranche_next_status(t));
        Self::save(env, &c);
        Ok(())
    }

    fn tranche_snapshot(
        c: &Commitment,
        extra: &Vec<ExtraTranche>,
        num: u32,
    ) -> Result<(u32, u64, bool, bool), Error> {
        match num {
            1 => Ok((
                c.advance1_bps,
                c.advance1_deadline,
                c.advance1_claimed,
                c.advance1_expired,
            )),
            2 => Ok((
                c.advance2_bps,
                c.advance2_deadline,
                c.advance2_claimed,
                c.advance2_expired,
            )),
            _ if num >= 3 => {
                let t = extra.get(num - 3).ok_or(Error::InvalidTranche)?;
                Ok((t.bps, t.deadline, t.claimed, t.expired))
            }
            _ => Err(Error::InvalidTranche),
        }
    }

    fn set_tranche_claimed(
        c: &mut Commitment,
        extra: &mut Vec<ExtraTranche>,
        num: u32,
    ) -> Result<(), Error> {
        match num {
            1 => c.advance1_claimed = true,
            2 => c.advance2_claimed = true,
            _ if num >= 3 => {
                let idx = num - 3;
                let mut t = extra.get(idx).ok_or(Error::InvalidTranche)?;
                t.claimed = true;
                extra.set(idx, t);
            }
            _ => return Err(Error::InvalidTranche),
        }
        Ok(())
    }

    fn set_tranche_expired(
        c: &mut Commitment,
        extra: &mut Vec<ExtraTranche>,
        num: u32,
    ) -> Result<(), Error> {
        match num {
            1 => c.advance1_expired = true,
            2 => c.advance2_expired = true,
            _ if num >= 3 => {
                let idx = num - 3;
                let mut t = extra.get(idx).ok_or(Error::InvalidTranche)?;
                t.expired = true;
                extra.set(idx, t);
            }
            _ => return Err(Error::InvalidTranche),
        }
        Ok(())
    }

    fn claim_tranche_by_index(env: &Env, num: u32) -> Result<(), Error> {
        let mut c = Self::load(env)?;
        Self::ensure_claim_status(&c)?;
        c.cooperative.require_auth();
        let mut extra = Self::load_extra_tranches(env);
        let method = match num {
            1 => Method::ClaimAdvance1,
            2 => Method::ClaimAdvance2,
            _ if num >= 3 && (num - 3) < extra.len() => Method::ClaimExtraTranche,
            _ => return Err(Error::InvalidTranche),
        };
        Self::require_status(&c, method)?;
        let (bps, deadline, claimed, expired) = Self::tranche_snapshot(&c, &extra, num)?;
        if deadline == 0 {
            return Err(Error::NotYetOpened);
        }
        if claimed {
            return Err(Error::AlreadyClaimed);
        }
        if expired {
            return Err(Error::AlreadyExpired);
        }
        if env.ledger().timestamp() > deadline {
            return Err(Error::ClaimWindowPassed);
        }

        let amount = Self::bps_amount(c.total_amount, bps);
        // Effects before interaction — see `lock`'s comment for why.
        Self::set_tranche_claimed(&mut c, &mut extra, num)?;
        let floor_topup_event = if c.status == Status::Delivered
            && c.floor_price_per_unit > 0
            && !env.storage().instance().has(&DataKey::OracleConfig)
            && Self::tranches_resolved(env, &c).is_ok()
        {
            let cur_bal = Self::escrow_principal(env, &c);
            let post_bal = (cur_bal - amount).max(0);
            Self::maybe_open_floor_topup(env, &mut c, post_bal)?
        } else {
            None
        };
        Self::save(env, &c);
        Self::save_extra_tranches(env, &extra);
        // #384: with an allocation root, the members' part of the tranche
        // stays in the contract for them to claim, split like the settlement.
        let coop_amount = Self::fund_member_pool(env, &c, amount, Some(num));
        Self::pay_tranche(
            env,
            &c,
            Self::leg(
                PayoutParty::Cooperative,
                &c.cooperative,
                coop_amount,
                symbol_short!("adv_claim"),
            ),
        );
        TrancheClaimed {
            tranche: num,
            to: c.cooperative.clone(),
            amount,
        }
        .publish(env);
        if let Some((topup_amount, deadline)) = floor_topup_event {
            FloorTopupRequired {
                amount: topup_amount,
                deadline,
            }
            .publish(env);
        }
        Ok(())
    }

    /// After terminal statuses the balance has already been swept; a claim
    /// would reach token.transfer and trap on insufficient balance. Reject
    /// with a clean contract error rather than a token-level trap. Disputed
    /// is deliberately excluded — see dispute-stalling.md §2.
    fn ensure_claim_status(c: &Commitment) -> Result<(), Error> {
        match c.status {
            Status::Cancelled | Status::Forfeited | Status::Defaulted | Status::SettledBySplit => {
                Err(Error::InvalidState)
            }
            _ => Ok(()),
        }
    }

    /// Shared claim logic, with status and auth already checked by the
    /// caller, so `claim_advance_1`/`claim_advance_2` and
    /// `claim_all_open_tranches` cannot drift apart.
    fn claim_tranche_inner(env: &Env, c: &mut Commitment, t: Tranche) -> Result<(), Error> {
        Self::can_claim_tranche(c, t, env.ledger().timestamp())?;

        let tranche_num = match t {
            Tranche::One => 1u32,
            Tranche::Two => 2u32,
        };
        let amount = Self::bps_amount(c.total_amount, *Self::tranche_bps(c, t));
        // Effects before interaction — see `lock`'s comment for why.
        *Self::tranche_mut(c, t).claimed = true;
        let floor_topup_event = if c.status == Status::Delivered
            && c.floor_price_per_unit > 0
            && !env.storage().instance().has(&DataKey::OracleConfig)
            && Self::tranches_resolved(env, c).is_ok()
        {
            let cur_bal = Self::escrow_principal(env, c);
            let post_bal = (cur_bal - amount).max(0);
            Self::maybe_open_floor_topup(env, c, post_bal)?
        } else {
            None
        };
        Self::save(env, &c);
        // #384: as in `claim_tranche_by_index`.
        let coop_amount = Self::fund_member_pool(env, c, amount, Some(tranche_num));
        Self::pay_tranche(
            env,
            &c,
            Self::leg(
                PayoutParty::Cooperative,
                &c.cooperative,
                coop_amount,
                symbol_short!("adv_claim"),
            ),
        );
        TrancheClaimed {
            tranche: tranche_num,
            to: c.cooperative.clone(),
            amount,
        }
        .publish(env);
        if let Some((topup_amount, deadline)) = floor_topup_event {
            FloorTopupRequired {
                amount: topup_amount,
                deadline,
            }
            .publish(env);
        }
        Ok(())
    }

    fn reclaim_tranche_by_index(env: &Env, num: u32) -> Result<(), Error> {
        let mut c = Self::load(env)?;
        // After terminal statuses the balance has already been swept;
        // a claim/reclaim would reach token.transfer and trap on insufficient
        // balance. Reject with a clean contract error rather than a token-level
        // trap. Disputed is deliberately excluded — see dispute-stalling.md §2.
        match c.status {
            Status::Cancelled | Status::Forfeited | Status::Defaulted | Status::SettledBySplit => {
                return Err(Error::InvalidState);
            }
            _ => {}
        }
        c.buyer.require_auth();
        let mut extra = Self::load_extra_tranches(env);
        let method = match num {
            1 => Method::ReclaimAdvance1,
            2 => Method::ReclaimAdvance2,
            _ if num >= 3 && (num - 3) < extra.len() => Method::ReclaimExtraTranche,
            _ => return Err(Error::InvalidTranche),
        };
        Self::require_status(&c, method)?;
        let (bps, deadline, claimed, expired) = Self::tranche_snapshot(&c, &extra, num)?;
        if deadline == 0 {
            return Err(Error::NotYetOpened);
        }
        if claimed {
            return Err(Error::AlreadyClaimed);
        }
        if expired {
            return Err(Error::AlreadyExpired);
        }
        if env.ledger().timestamp() <= deadline {
            return Err(Error::ClaimWindowNotPassed);
        }

        let amount = Self::bps_amount(c.total_amount, bps);
        // Effects before interaction — see `lock`'s comment for why.
        Self::set_tranche_expired(&mut c, &mut extra, num)?;
        let floor_topup_event = if c.status == Status::Delivered
            && c.floor_price_per_unit > 0
            && !env.storage().instance().has(&DataKey::OracleConfig)
            && Self::tranches_resolved(env, &c).is_ok()
        {
            let cur_bal =
                token::Client::new(env, &c.token).balance(&env.current_contract_address());
            let post_bal = (cur_bal - amount).max(0);
            Self::maybe_open_floor_topup(env, &mut c, post_bal)?
        } else {
            None
        };
        Self::save(env, &c);
        Self::save_extra_tranches(env, &extra);
        Self::pay_tranche(
            env,
            &c,
            Self::leg(
                PayoutParty::Buyer,
                &c.buyer,
                amount,
                symbol_short!("adv_recl"),
            ),
        );
        TrancheReclaimed {
            tranche: num,
            to: c.buyer.clone(),
            amount,
        }
        .publish(env);
        if let Some((topup_amount, deadline)) = floor_topup_event {
            FloorTopupRequired {
                amount: topup_amount,
                deadline,
            }
            .publish(env);
        }
        Ok(())
    }
}

#[cfg(test)]
mod test;
