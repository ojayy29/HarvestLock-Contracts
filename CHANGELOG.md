# Changelog

Notable changes to `harvestlock-escrow`, one entry per testnet deployment.

This contract has no versioned releases yet — it's pre-pilot, and nothing is
on mainnet — so **the deployments are the versions**. Each entry is the WASM
build uploaded and exercised on testnet on that date. Source lives in
[`contracts/escrow`](./contracts/escrow); the transaction-level record of each
walk-through is in [`HANDOFF.md`](./HANDOFF.md), which this file links to
rather than repeating. `HANDOFF.md` remains the source of truth when the two
disagree.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/).

Dates here are the ledger's, not the write-up's: each is the day that
deployment's instance was created on Stellar testnet, read back from
stellar.expert, with the instance's WASM hash cross-checked against the hash
HANDOFF.md records for that deployment. Every contract address below is a
testnet throwaway — a validation artifact, not infrastructure. Don't build
anything that depends on one still existing.

## [Unreleased]

**Warehouse receipt registry and its events (#409)**: a new
`contracts/receipts` crate holds lots of stored grain. Each lot has an
operator, depositor, commodity, quantity, grade, intake time, evidence hash
and a status (`Stored`, `Pledged`, `Delivered`, `Released`). Registered
operators issue, deliver and release lots. Owners pledge, split and redeem
them, and pledgees release their pledges. Every transition publishes one
event: `lot_issued`, `lot_pledged`, `lot_unpledged`, `lot_delivered`,
`lot_released`, `lot_split`, `lot_tokenized` and `operator_set`. Their shapes
are pinned in `contracts/receipts/events.snapshot`, and
`tests/event_cost.rs` measures each transition. `docs/receipts-events.md`
documents the events and a suggested Postgres schema for indexers. The
registry is the minimum #408 and #409 need; the full scope of #399 (budget
numbers, bindings, TTL design doc) is not covered here.

**Tokenized receipts (#408)**: a new `contracts/receipt-token` crate is a
SEP-41 token for one lot. Its decimals are 0, and only the registry mints and
retires it. `tokenize` mints the lot's quantity to the depositor. Holder
transfers and burns are refused while the lot is not `Stored`, so a pledged
lot's tokens cannot leave the pledger. `redeem` and delivery under a pledge
retire the outstanding supply. `docs/receipt-tokens.md` covers the design
and a regulatory note on receipt tokens and securities (PRD §4.5).

**Quality evidence on delivery (#411)** — `confirm_delivery_with_evidence`
does what `confirm_delivery` does and also commits a `DeliveryEvidence
{ moisture_bp, aflatoxin_ppb, evidence_hash }`: the moisture reading in basis
points (at most 10 000), the aflatoxin result in parts per billion (at most
1 000 000 000) and the SHA-256 of the lab sheet (not all zeros). Out-of-bounds
evidence returns the new `InvalidDeliveryEvidence` (134) before the operator's
signature is asked for. The evidence is stored once, shown as
`delivery.evidence` by `get_commitment_view` (schema 4 → 5), and carried in
`delivery_confirmed`, whose data map gains `evidence` (`Void` after a plain
`confirm_delivery`). Settlement is unchanged.

**Advances paid per member, a live entitlement view, and payout property and
limit tests (#384–#387)** — builds on Rungs 2 and 3 below. With an allocation
root, claiming an advance tranche (`claim_advance_1`/`_2`, `claim_advance`,
`claim_all_open_tranches`) now splits it like the settlement: the cooperative
is paid its part and the members' part stays in the contract, announced by the
new `member_advance_funded` event ahead of the unchanged `tranche_claimed`.
The member pool is one running total, so a member's entitlement is their
floored share of everything funded. `claim_share` works from the first advance
on, paying what is new each time (`NothingToClaim` when nothing is), and the
first claim after the commitment ends is final; `push_shares` pays only the
rest. Tokens held for members are excluded from every principal formula, and a
commitment that ends unsettled after an advance gives its members a full claim
window from the end; `sweep_member_pool` works in any ended status. New view
`get_member_entitlement(member_hash)` returns a member's share, advance
received, projected range and what they have been paid, from the contract's
own arithmetic, in every status (`MemberNotInAllocation` for an unknown
member). `member_share` no longer overflows near `MAX_TOTAL_AMOUNT`. New
errors 132–133. **Behaviour change at Rungs 2/3:** the cooperative's advance
receipts shrink to its part, and every member's total grows by their share of
the advances. Rung 1 is unchanged. New tests: `member_advances`,
`member_entitlement`, the `member_payout_conservation` property test (fixed
seed in CI, a nightly high-iteration run in `member-payouts-nightly.yml`) and
`member_payout_limits`, which fails above 80% of any per-transaction limit.
Details: [`docs/transparency-ladder.md`](./docs/transparency-ladder.md) §7a,
[`docs/gas-costs.md`](./docs/gas-costs.md).

**Transparency Ladder Rung 3, the rung as a term, and the rounding disclosure
(#376–#379)** — builds on the Rung 2 pool below. `CommitmentTerms` gains
`payout_rung` (`Transparent` | `MemberClaims` | `DirectByDefault`),
`coop_margin_bps` (Rung 3 only, `0..=10_000`) and
`wallet_rebind_cooldown_secs`, fixed at `initialize` and shown in
`get_commitment_view` (schema 3 → 4). `set_allocation_root` now needs Rung 2
or 3, and those rungs cannot `lock` without a root. In Rung 3 the cooperative
keeps only its margin and the members split the rest by share; the new
permissionless `push_shares` pays up to 20 leaves a call to members' bound
wallets — or to the cooperative, with `share_to_cooperative`, for a member
whose leaf names it — and skips anything else, which stays claimable.
`bind_member_wallet` (wallet + cooperative signatures, re-binding cooldown)
is the push opt-in and routes no money. `sweep_member_pool` now discloses the
rounding remainder with `allocation_remainder`. New pure helpers
`member_share` and `allocation_remainder`; new errors 118–123; golden
fixtures shared by the TypeScript example and the Rust tests. Typed clients
and Rust struct literals must add the three terms fields. Details:
[`docs/transparency-ladder.md`](./docs/transparency-ladder.md) §14.

**Transparency Ladder Rung 2: members claim their own shares (#388, #389)** —
`set_allocation_root` lets the cooperative commit, in `Draft`, to a Merkle root
over its member wallet list. With a root set, `settle` keeps the members' part
of the cooperative's payment in the contract and each member pulls their share
with `claim_share(member_hash, share_bps, wallet, proof)`, authorized by the
wallet committed in the leaf. `sweep_member_pool` pays whatever nobody claimed
to the cooperative once the claim window closes. New views
`get_allocation_root`, `get_member_pool`, `has_claimed` and `quote_share`, new
events `AllocationRootSet` / `MemberPoolFundedEvent` / `ShareClaimed` /
`MemberPoolSwept`, and errors 112–117. **Off by default**: a commitment with no
root settles exactly as before, which is Rung 1 and every commitment already on
the network. Specified in
[`docs/transparency-ladder.md`](./docs/transparency-ladder.md) and exercised
from a wallet by [`examples/ts/member-claim`](./examples/ts/member-claim/README.md).
Regenerate bindings.

**Cross-contract member uniqueness (#391)** — a new
`contracts/member-registry` contract maps a member's hashed reference to the
one live commitment counting them, the check PRD §16.3 asks for. An escrow
opts in with `set_member_registry` (`Draft`, buyer + cooperative consent); with
one configured, `set_allocation` claims every member against it and returns
`MemberAlreadyCommitted` (110) if another live commitment already counts one.
`consent_multi_commitment` is half of a two-party override for legitimate
multi-crop membership. The registry treats a slot held by a terminal commitment
as free, so a missed release can never strand a member;
`release_members(offset, limit)` reclaims the entries. Errors 108–111. Off by
default. See
[`allocation-salt-analysis.md`](./docs/allocation-salt-analysis.md#cross-commitment-stability--reviewed-for-the-uniqueness-registry-391)
for why the salt must stay stable across commitments.

**Factory deployment index (#390)** — `deploy_and_initialize`, `rollover` and
`rollover_into` now index each commitment by buyer, cooperative and warehouse
operator, readable with `commitments_by_buyer` / `_cooperative` / `_operator`
(paged, capped at `MAX_INDEX_PAGE`) and `*_commitment_count`. The API is no
longer the only index of what a party has committed to. Measured cost of the
index is 224,434 CPU instructions and six ledger writes per deployment, recorded
in [`docs/storage-ttl.md`](./docs/storage-ttl.md#factory-deployment-index-390)
with its TTL strategy.


**Second oracle source and time-weighted FX rate (#419, #420)** —
`OracleConfig` gains six optional fields. `secondary_oracle` (with
`max_divergence_bps` and an optional asset override) adds another SEP-40 source: the rate is the median of both, `OraclePricesDiverged` (106) while they
differ by more than `max_divergence_bps`, and the surviving source's rate when
one is stale or down. `twap_records` (up to 12) and `twap_window_secs` average recent prices, weighted by how long each held, with `OracleHistoryTooThin` (107)
when too little of the window is covered. Both default to off, and configs
encoded without the new keys still decode. Rust struct literals and typed
clients must add the fields. Details:
[`docs/0002-interface-spec.md`](./docs/0002-interface-spec.md#2-get_oracle_config).

**Depeg circuit breaker and FX collar (#417, #421)** — new opt-in entry point
`configure_depeg_breaker` (buyer + cooperative, `Draft` only), permissionless
`check_peg`, and views `get_depeg_config`, `get_peg_hold`; `settle` now waits
in a bounded peg hold while the settlement token is off its peg and applies
the agreed loss-allocation rule if the hold runs out. `OracleConfig` gains
`fx_floor` / `fx_cap`, and `resolve_fx_shortfall` converts at the collared
rate. New error variants 90–94; new events `depeg_breaker_configured`,
`peg_hold_entered`, `peg_hold_recovered`, `depeg_loss_allocated`;
`fx_resolved` gains `raw_rate` (**BREAKING** event shape and `OracleConfig`
shape, per docs/versioning.md §2). See `docs/fx.md`.

**Yield property test (#437)**: `retry_withdrawal` on a terminal commitment
now also runs when nothing is queued but the pool still holds yield that
accrued after the supply. Before, a pool that paid back only the principal at
the unwind left that yield stranded, and the call refused with
`NoPendingWithdrawal`. Found by the new property test
`tests/yield_principal_model.rs`. PATCH per docs/versioning.md §2.

**Arbiter panel, `SettleAsAttested`, Blend adapter, drought-cover funding
(#436, #438, #441, #442)** — new opt-in entry points `configure_arbiter_panel`,
`commit_panel_vote`, `reveal_panel_vote`, `tally_panel` and views
`get_panel_config`, `get_panel_state`; new events `panel_vote_committed`,
`panel_vote_revealed`, `panel_ruled`; new `RulingOutcome::SettleAsAttested`,
`AuthParty::PanelArbiter` and error variants 95–105. New crate
`contracts/blend-adapter`. Behaviour changes to existing calls:

- `arbiter_rule` now pays from the deal principal. Before, it paid out the raw
  token balance: arbitration fees and bond held at the time went to the winner,
  and principal supplied to a yield pool was stranded.
- `configure_arbiter` refuses the buyer or cooperative as the arbiter;
  `reassign_buyer`, `transfer_buyer` and `reassign_operator` refuse to make an
  arbiter a party.
- `get_receivable_view` reports the split a `SplitFunds` ruling paid, not the
  attested amount.

MINOR per docs/versioning.md §2. Design: `docs/dispute-scope.md` §5,
`docs/blend-testnet-integration.md`, `docs/drought-cover-funding.md`.

**Yield-bearing escrow and receivable financing (#429, #430, #431, #432)** —
new opt-in entry points `configure_yield`, `retry_withdrawal`,
`assign_receivable`, `revoke_receivable` and views `get_yield_config`,
`get_yield_state`, `get_receivable`; new error variants 60–66; new events
`yield_configured`, `yield_distributed`, `withdrawal_pending`,
`yield_loss_realized`, `receivable_assigned`, `receivable_revoked`; new
`AuthParty::CooperativeAndLender`. `claim_advance_*` / `reclaim_advance_*` now
refuse `SettledBySplit` with `InvalidState` (before, they trapped at the token
layer). Nothing changes for a commitment that uses neither feature. MINOR per
docs/versioning.md §2 (additive). Design: `docs/yield-and-receivables.md`.
**The release WASM (149,302 bytes) exceeds the 131,072-byte network
contract-size cap**; see that doc's §8 before any deployment.

Changes since Deployment 10, none of which uploaded a new WASM: auth-model
scrutiny of the staged multi-party flow (#138–#141, which surfaced and fixed a
real overlapping-role bug in `cancel`/`reassign_buyer`/`resolve_dispute`),
edge-case coverage (#130–#133), exact-boundary coverage at the deadline second
itself for all four absolute deadlines (`remainder_deadline`,
`delivery_deadline`, `fx_shortfall_deadline`, `dispute_deadline`; #112–#115,
with the inclusive/exclusive rule now stated in the doc comments rather than
left implicit), the `Commitment`-footprint audit (#143), dispatch-cost
benchmarks, two CI guard scripts (Error-discriminant stability,
public-method auth doc completeness), and the #95–#98 review set: the
`confirm_delivery` bounds-check ordering recorded as analyzed (no gap —
check runs before any mutation; #95), the abandoned-at-`Draft` funds
answer documented (nothing ever moved at that stage; #96), a runnable
minimal-commitment walkthrough in `docs/minimal-example.md` (#97), and
a storage-TTL audit with a real fix — `bump_instance_ttl` re-rents the
contract instance (and code) entry from `load`/`initialize` when its
lifetime has decayed below half the network max, closing the gap where
a dormant `Locked` escrow's own state could be archived while still
needed (`docs/storage-ttl.md`; #98).

`initialize` now bounds `total_amount` at `MAX_TOTAL_AMOUNT`
(`i128::MAX / 10_000`) and rejects anything above it with the new
`Error::AmountTooLarge` (#249). Previously it only rejected non-positive
amounts, so it would accept a commitment whose `bps_amount` multiply
(`total * bps`) overflows — with `overflow-checks = true` in the release
profile that is a trap in `lock`, `claim_*`, `deposit_amount` or `settle`,
three calls after the value was supplied. Every `bps_amount` call site is
safe by construction once the bound holds; tests cover the bound itself,
one stroop over it, and the multiply at the bound. An absurd total that
could never have been locked is now refused at the call that took it.

Two reference docs for operating across the ten live WASM builds:
`docs/commitment-schema-history.md` (#248) records, per deployment, the
`Commitment`/`OracleConfig`/`AllocationMember`/`Status`/`Error` shape,
its ScMap key order and the functions that build added, cross-checked
against `git log -p contracts/escrow/src/lib.rs`, and states which
differences break a decoder built against the latest bindings;
`docs/migration-runbook.md` (#250) covers what a new hash means for deals
that are already open, the per-status cost of unwinding one with `cancel`,
and the exact signing sequence for replacing it. Both are linked from
`docs/versioning.md`. What a buyer's signature covers at the token-transfer
level is now pinned too — `lock`, `fund_remainder` and `fund_fx_shortfall`
assert their exact nested `transfer` amount and reject a `mock_auths` entry
scoped to a different one (#253), with the amounts documented in
`docs/authorization-matrix.md` §1.1.

Security review of the permissionless tranche-opening calls, on the
record (#2): `docs/permissionless-release-review.md` answers the open
"is this actually safe?" question with a full reader audit of
`advance1_deadline`/`advance2_deadline` and the adversarial-timing
scenarios the issue named, pinned by a dedicated regression suite
(`contracts/escrow/tests/permissionless_release_review.rs`, its own CI
job). Verdict: the permissionless shape holds — recorded confirmation,
no auth gate added; the `release_advance_1/2` doc comments now state the
conclusion instead of only the defensive one-liner.

A distinct "waiting on a fresh quote" signal for stale-oracle
settlement blocks (#1): new permissionless `refresh_fx_quote_status`
records a stale oracle quote into the new `Commitment::fx_quote_stale`
flag, which `get_commitment` surfaces, so callers can see settlement is
waiting on a fresh Reflector quote instead of inferring it from a
failed `resolve_fx_shortfall`. Deliberately a boolean flag alongside
`fx_resolved`, not a new `Status` variant; informational only — no
guard reads it (`resolve_fx_shortfall` still enforces staleness
itself, and its `OracleStale` refusal still can't persist a marker of
its own, which is exactly why the probe is a separate call). No
deployment entry until the next build goes to testnet.

Coverage for two scenarios no existing test pinned — `confirm_delivery()`
called twice on the same commitment (#56) and `claim_advance_1()`
attempted by the buyer rather than the cooperative (#57) — plus two
supply-chain CI gates: a `cargo audit` job checking every Cargo.lock crate
against the RustSec advisory database on every push/PR (#58), and
`cargo deny check licenses` running against a new explicit allowed-license
list in `deny.toml` (#59), whose first run surfaced and triaged
`wasmparser`'s `Apache-2.0 WITH LLVM-exception`. Docs-only otherwise — no
contract code changed.

Oracle hardening, build metadata, and an interface guard (#244–#247). Not
uploaded yet. Under docs/versioning.md §2 the next build is a **MINOR**:
there is a new error code, and `initialize` now refuses inputs it used to
accept.

- **`initialize` validates `OracleConfig::denominated_amount` (#247).** A
  value `<= 0` or `> MAX_DENOMINATED_AMOUNT` (`i128::MAX / 10_000`, the
  largest value for which `bps_amount(_, 10_000)` can't overflow) is now
  refused with the existing `InvalidOracleConfig`. Before this, a zero or
  negative value was accepted, and after a full delivery `settle` would pay
  the cooperative nothing and refund the buyer in full. An oversized value
  would have trapped at settlement.
- **New `Error::OracleUnavailable` (= 46, appended) (#245).**
  `read_oracle_rate` and `resolve_fx_shortfall` now use the generated
  `try_lastprice` / `try_decimals`. An oracle address with no contract
  behind it, a callee that panics, or a reply that doesn't decode now
  returns a contract error from `oracle_rate`, `resolve_fx_shortfall` and
  `refresh_fx_quote_status` instead of aborting the invocation. This fixes
  fault-injection finding F1. Budget exhaustion inside the oracle still
  aborts, because the host gives the caller nothing to recover with; the
  harness header in `tests/oracle_fault_injection.rs` documents this.
- **Contract metadata embedded in the WASM (#246).** `contractmeta!` writes
  `version` (`escrow-v` + the Cargo package version) and `repository` (the
  workspace repository URL) into the `contractmetav0` section. Read them
  with `stellar contract info meta --wasm …`. Neither value depends on the
  build environment, so two clean builds still give the same hash.
- **Exported-interface snapshot (#244).** New committed
  `contracts/escrow/interface.snapshot`, plus
  `.github/scripts/check_interface_snapshot.sh`. The script fails on any
  change to the exported functions, events or types and prints a PATCH /
  MINOR / MINOR **BREAKING** hint. Not yet wired into CI; that is a
  maintainer step per the PR template.

Four small Wave backlog items landed together — one test suite, two
property/edge tests, and one script-and-vendor-tree chore. The
non-standard SEP-41 token suite (#264,
`contracts/escrow/tests/nonstandard_token.rs`) runs `lock`/`settle`/`cancel`
against a fee-on-transfer token and a token that lies upward about its
balance, pinning what the escrow actually does and extending threat-model
entry 30 with the written-down "use a SAC" requirement. A new oracle-path
test (#265) mirrors the existing non-oracle
`severe_shortfall_does_not_claw_back_advances_already_claimed` on the
`resolve_fx_shortfall` + `settle` path, where `fx_adjusted_total`
collapses below the already-claimed advances. A property test (#267)
proves that a dispute round-trip — `flag_dispute` followed by either
`resolve_dispute` or `expire_dispute_window` — changes `Commitment` in
exactly three fields (`status` restored, `dispute_pre_status` back to
`Draft`, `dispute_deadline` back to 0) and moves no tokens, across every
allowed pre-status, flagger and exit path (the `Commitment` struct gains
a test-only `PartialEq`/`Eq`/`Debug` derive behind `cfg(test)` so the
WASM pays nothing for it). The TypeScript bindings now live in-tree at
[`bindings/typescript/`](./bindings/typescript/), produced from the
WASM by [`scripts/gen-bindings.sh`](./scripts/gen-bindings.sh), with a
`--check` drift mode a maintainer wires into CI separately per the PR
template's "CI is maintainer-managed" note (#266). No contract code
changed; no deployment entry until the next build goes to testnet.

`initialize` now takes its eight agreed terms as one named
`CommitmentTerms` struct (#270) — a **MINOR `**BREAKING**`** change per
docs/versioning.md §2, because a caller written against the positional form
must reshape one call. The parties and the optional `oracle_config` stay
standalone arguments: an `Address` cannot be confused by position the way
the numeric terms could. Eight positional parameters had become a real
hazard — `advance1_bps`/`advance2_bps` are adjacent `u32`s and
`claim_window_secs`/`remainder_window_secs`/`delivery_window_secs` are
adjacent `u64`s, so a swap type-checked and silently produced a different
deal. No validation, stored field or state transition changed: every
existing rejection test still returns the same `Error` for the same input,
only its call shape moved. `get_commitment_view`'s `terms` is now the same
type, with `delivery_deadline` replaced by the agreed
`delivery_window_secs`, so the view's `schema_version` moves to `2`
(docs/versioning.md §2.1). Migration: reshape the call site, and where a
view consumer read `terms.delivery_deadline`, compute
`created_at + terms.delivery_window_secs`. Generated TypeScript bindings
must be refreshed with `scripts/gen-bindings.sh`; the committed
`examples/ts` snapshot predates the change and is not checked by CI.

Three coverage issues landed with it. A differential proptest (#269) runs
the same plan — random bps splits, claim windows, open times and attempt
times — against tranche 1 (from `Locked`) and tranche 2 (from
`CheckpointPassed`) and asserts identical rule-level observations: the
deadline the open wrote, whether the attempt was accepted or which exact
`Error` refused it, the claimed/expired flags, and that each transfer
matches that tranche's own bps amount and pays the party the action names.
`tests/window_overflow.rs` gains `resolve_fx_shortfall`'s
`fx_shortfall_deadline = now + remainder_window_secs` as its fifth
property, plus pinned `u64::MAX` boundary cases (#271), using the shared
minimal mock Reflector now in `tests/common/mod.rs`; the paragraph that
left that site out as out of scope is gone. And a `Draft`-stage
reassignment test (#273) proves that swapping the buyer before `lock`
charges the **new** buyer's wallet, leaves the outgoing buyer's balance
untouched, refuses the outgoing buyer's signature for `lock`, and pays
both refund paths (`cancel`, `reclaim_on_nondelivery`) to the new buyer.

`get_receivable_view` (#433, additive) reports what the cooperative has already
been paid and the least and most it can still receive, with the reasons the
payment is uncertain, so a lender can price it. The bounds are the extremes
over every terminal status still reachable: `min` is always zero before
delivery is attested, and `max` is `None` while an unresolved FX rate decides
the amount. While a dispute is open the range also covers every split
`resolve_dispute_split` or the arbiter could make of the escrow. `assigned_to`
is always `None` until #432 adds assignment.
`tests/receivable.rs` drives each lifecycle stage to its worst and best real
outcome and compares the balances with the bounds.

The buyer position can be held and moved as a token (#434, additive). The
cooperative approves addresses ahead of time with `set_buyer_approval`
(event `buyer_approval_set`, view `is_buyer_approved`), and `transfer_buyer`
moves the position to an approved one with the outgoing and incoming buyers'
signatures only; anyone else is refused with `BuyerNotApproved`. The new
`contracts/position` crate is a one-token contract per escrow whose owner is
read from the escrow's `buyer`, so the two cannot disagree. `reassign_buyer`
is unchanged.

A commitment can carry parametric drought cover (#435, additive). The new
`contracts/cover` crate is a pre-funded pool per escrow that pays the buyer
and the cooperative, in an agreed split, when an index oracle reports a final
season value at or below a threshold; `claim_cover` is permissionless. The
escrow gains `set_cover` (both parties, `Draft` only, event `cover_set`) and
`get_cover`. With a cover attached, `lock` also pays its premium from the
buyer and fails with `CoverNotActivated` if it cannot come into force. Without
one, nothing changes. Payouts and limits: `docs/parametric-cover.md`.

### Added — commitment metadata, index-linked band, batch claims, sponsored claims (#455–#458)

- **#456 — commitment metadata:** `initialize` takes a `CommitmentMeta`
  (`crop`, `region`, `season`, `agreement_hash`) stored on `Commitment` and
  exposed as top-level `meta` in `CommitmentView` (schema version `2` → `3`),
  through the new `get_metadata` view, and in the new `commitment_created`
  event. `initialize` now emits that event instead of emitting no event.
- **#455 — index-linked settlement band:** `initialize` accepts an optional
  `PriceIndexConfig` (`oracle_contract`, `price_asset`, `max_age_secs`,
  `participation_bps`, `band_bps`), validated at creation and rejected with the
  new `Error::InvalidPriceIndexConfig=49`. `lock` snapshots the index base
  (`get_price_index_base` / `get_price_index_config` views); `settle` applies a
  checked, band-clamped adjustment and falls back to the fixed price when the
  index quote is stale or missing.
- **#457 — `claim_all_open_tranches`:** cooperative-gated batch claim for every
  open, unclaimed tranche, reusing the individual claim guards. Atomic: a bad
  tranche reverts the batch.
- **#458 — sponsored member claims:** `scripts/fee-bump-submit.mjs` allows
  `claim_advance_2` and `claim_all_open_tranches`; `docs/trustline-prerequisites.md`
  documents sponsored reserves, relayer fee-bumping, per-member abuse limits,
  and the zero-XLM testnet transcript procedure. The claim methods require only
  the cooperative's auth, never a sponsor's.

The public interface grows from 36 to 40 methods. The `interface.snapshot`,
TypeScript bindings and XDR fixtures still need regeneration with a fresh
`stellar contract build` / `stellar contract bindings`; no live testnet
transcript for #458 was captured in this environment.

## [Deployment 11] — 2026-10-20

### Added

- A measured resource-cost baseline for the delivery group. `mark_checkpoint`
  and `confirm_delivery` had only ever been correctness-tested; this
  deployment measured them against a live testnet instance with
  [`soroban-cost-estimator`](https://github.com/Stellar-Cost-Labs/soroban-cost-estimator)
  and recorded the numbers in [`docs/gas-costs.md`](./docs/gas-costs.md) —
  CPU instructions, memory, read/write entries and bytes, tx size, and the
  fee split into its non-refundable and refundable halves.

### Measured

- `mark_checkpoint` — 1,523,347 CPU instructions, 2 read / 2 write entries,
  4,579 non-refundable stroops. `confirm_delivery` — 1,530,217 CPU
  instructions, 2 read / 2 write entries, 4,584 non-refundable stroops.
  Both were also really submitted, and were charged 4,181 and 4,242 stroops
  in total: 99.5% of the estimator's headline "total" is simulated storage
  rent, not execution.
- The auth-gated calls are the expensive ones, not the money-moving ones:
  both of these move zero stroops and still cost ~53% more CPU than the
  permissionless `release_advance_1` measured on the same build and the same
  instance — the extra read entry, write entry and ~527k CPU instructions
  appear only on the auth-gated path.
- A real upstream limitation, recorded in full in `docs/gas-costs.md`: the
  estimator's `--arg` infers an argument's type from the literal alone, so
  v0.1.0 cannot invoke any contract with a `u32`/`i32`/`u64` parameter at
  all — including this contract's `confirm_delivery`. Upstream `main` has
  the same defect.

No contract code changed. WASM `e097f1ff…` · 60,043 bytes · 29 exported
functions · instances `CCTQTECYATFFE3GJWYSND6CJOGB6KLGSF3JKK5KW3HRBNTKLFBFJEUWJ`
(walk-through), `CDG2V5HIJ5KJS6D3QK4VI4NRCRVUZYHHZQWYSONULUKQYJMOPFDBWAQ7`
and `CBTFFKL24HYNUUG4K26FBB3B47T5KROWR3FTMBH4SST5NA3NCT5IFATV` (controls),
`CDKP2KUIDUJ4MS3G4GDS372BK3HMRZZEMJGM4C5GULTGAISI2FFGZAXK` (independent
reproduction) · [walk-through][handoff-deployments]

## [Deployment 10] — 2026-09-06

### Added

- Dispute flagging with defined escalation (PRD's must-have): `flag_dispute`
  lets any one named party freeze a commitment from `Locked` through
  `Delivered`; `resolve_dispute` (unanimous three-party auth) or
  `expire_dispute_window` (permissionless, once `dispute_deadline` passes)
  restores the exact pre-dispute status. A bounded pause, not arbitration of
  who was right — by explicit design.

WASM `21a4bb2e…` · 47,171 bytes optimized · 29 exported functions · instance
`CCHQLA3LZXWXWJJR75TWFM4POBPA673VIWJX4YWSAHUZEWUSXSF6HJBO` ·
[walk-through][handoff-deployments]

## [Deployment 9] — 2026-09-06

### Added

- `resolve_fx_shortfall` / `fund_fx_shortfall` / `expire_fx_shortfall_window`:
  PRD §4.2 option (b) — buyer tops up or is refunded at settlement — actually
  wired into `settle`'s payout math, using a fresh oracle rate.

### Changed

- `OracleConfig` gained `denominated_amount`, the deal's true value in
  `price_asset`.

WASM `7940147d…` · 42,175 bytes optimized · 26 exported functions · instance
`CBOZLCNHWFHTK24WO7RCDBEWUFV6LWQKZFHJUIOZZRVBMNRTGLXRMKKH` ·
[walk-through][handoff-deployments]

## [Deployment 8] — 2026-09-04

### Added

- `oracle_rate` and `get_oracle_config`: a staleness-bounded FX read against a
  live Reflector SEP-40 oracle (PRD §16.3), with a stale quote a hard error
  rather than a silently-old number. Read primitive only — `settle`'s math is
  unchanged at this point.

### Changed

- `initialize` gained an optional `oracle_config` (oracle address, price
  asset, max quote age). Reflector's live testnet fiat oracle does not quote
  NGN — confirmed by calling it, not assumed — so the live walk used GBP.

WASM `5322b601…` · 33,488 bytes optimized · 23 exported functions · instance
`CCUDE3MMW5JGK4QM3CA5PGW23KCYEIXFJ46754LKIWNJR4OKACU6HMA4` ·
[walk-through][handoff-deployments]

## [Deployment 7] — 2026-09-04

### Added

- `set_allocation` / `get_allocation`: the PRD §4.8/§16.1 allocation ledger.
  Each member farmer's entitlement is recorded as a per-member salted hash plus
  a `share_bps`, cooperative-gated, one-time, callable only from `Draft`.
  Record-only in v1 — `settle` still pays the cooperative wallet as a lump sum.

WASM `9f1843c9…` · 28,767 bytes optimized · 21 exported functions · instance
`CBRZPZPXBYW2QHGU5KOFWG27AS4YM7EQLULOALYAE3VGJ7BMZTZLKARZ` ·
[walk-through][handoff-deployments]

## [Deployment 6] — 2026-09-03

### Added

- The PRD §7 shortfall/grade adjustment schedule: `initialize` takes
  `contracted_quantity` and a pre-agreed `grade_price_bps` table;
  `confirm_delivery` takes `delivered_quantity`/`grade_index` and computes
  `settlement_bps`.

### Changed

- `settle` pays the cooperative only what's still owed against
  `settlement_bps` and refunds the rest of the remainder to the buyer as a
  shortfall credit. Already-claimed advances are never clawed back. A real
  behavior change from Deployment 5's "sweep the whole balance to the
  cooperative", not an additive feature.

WASM `f935d469…` · 25,370 bytes optimized · 19 exported functions · instance
`CBDDWE4CKHAAFZPNNUVZRCHKAJQ3F2PMQA547LMPPM6ULRZJ6AKAHXAQ` ·
[walk-through][handoff-deployments]

## [Deployment 5] — 2026-09-02

### Added

- Two-phase funding and both uncontested terminal outcomes: `ready_for_delivery`
  and `fund_remainder` escrow the remainder later; `expire_remainder_window`
  (permissionless, buyer default) and `reclaim_on_nondelivery` (buyer-gated,
  seller non-delivery) close the deal out when the other side doesn't show.
  Three separate instances proved the happy path, the buyer-default path, and
  the seller-non-delivery path.

### Changed

- `lock` now escrows only the deposit (`advance1_bps + advance2_bps`), not the
  whole `total_amount`.
- `cancel` and `reassign_buyer` extended to reach `ReadyForDelivery`;
  `confirm_delivery` re-gated on the remainder being funded.

WASM `3351e0de…` · 22,048 bytes optimized · 19 exported functions · instances
`CB5MR3IYQ6R4QTFMTXTBFG4WSCZTJ3QTND6GMBSASGORPQSD3VKYCTCW` (happy path),
`CA3AB4QXJ5ZZ4SIIH3VHI7C37MDWBUQSZECT64XBVHPDQI473BJK4G52` (buyer default),
`CCOVWDEWTQPI57OCUUHGSIFSMAUQWJOX5SVZI2J5KFYDRVGNDVTFXSNQ` (non-delivery) ·
[walk-through][handoff-deployments]

## [Deployment 4] — 2026-09-02

### Added

- `reassign_buyer`: buyer-position assignability (PRD §4.8), consented by the
  outgoing buyer, the cooperative, and the incoming buyer.

WASM `667e4a50…` · 16,130 bytes optimized · 15 exported functions · uploaded
only, no standalone instance recorded (the `api/` repo's tests deploy fresh
instances from the hash) · [walk-through][handoff-deployments]

## [Deployment 3] — 2026-09-01

### Added

- `cancel`: the PRD §7 mutual-consent unwind, buyer- and cooperative-co-signed,
  reachable from `Draft` through `Advance2Released`, refunding the contract's
  current balance to the buyer.

WASM `c6b73c5c…` · 14,825 bytes optimized · 14 exported functions · instance
`CAVWBS5USXL5WRIB2HBGKBEABQZ6AT6YH7P4JO452WWEMWPWER5T6RDF` ·
[walk-through][handoff-deployments]

## [Deployment 2] — 2026-08-27

### Added

- Claimable-balance-with-expiry semantics for both advance tranches, built
  natively in the contract rather than via classic Stellar
  `ClaimableBalanceEntry` interop: opening a tranche starts a claim window, the
  cooperative can claim within it, the buyer can reclaim once it passes. Both
  tranches must be resolved before `settle` will run.

WASM `27b867fb…` · 13,472 bytes optimized · 13 exported functions · instance
`CDVF6UVJOLF3OHCFSYSJ72RMG2T6DUQ42VRJ6IHL6MVEFDYEBZ3KTFK4` ·
[walk-through][handoff-deployments]

## [Deployment 1] — 2026-08-27

### Added

- The escrow happy path: the `Draft` → `Locked` → … → `Settled` state machine
  with a single-shot funding model.

Superseded — this build predates the claimable-balance tranche semantics that
replaced its funding model, so don't use it as a reference for current
behavior. Kept as an entry because it was a real deployment. Instance
`CDUWXPAC2AT353J4UF5WWJVW3ZUMATZH7PGNZ2AEXWOGT2USDRR77JSO` ·
[walk-through][handoff-deployments]

[handoff-deployments]: ./HANDOFF.md#verified-on-testnet--twice-now-and-the-second-time-specifically-exercised-the-new-mechanic
