# Authorization matrix — every `require_auth()` in the escrow contract, cross-checked against the PRD

Issue #66 asked for a complete pass: list every `require_auth()` call in
`contracts/escrow/src/lib.rs`, name the party each one requires, and hold
the result against the PRD's authorization statements. This doc is that
pass. It also names the two places where the as-built auth is
*deliberately stricter* than a plain reading of the PRD, so nobody
"corrects" them back.

Ground truth is the code (`contracts/escrow/src/lib.rs`); the spec is the
PRD ([`docs/PRD.md`](https://github.com/Agrisettle/HarvestLock/blob/main/docs/PRD.md)
in the sibling `HarvestLock` repo). Where this doc and the PRD disagree
about intent, the PRD wins; where they disagree about what the contract
*does*, the code wins. The dispute trio (`flag_dispute` /
`resolve_dispute` / `expire_dispute_window`) has its own deeper doc —
[`dispute-scope.md`](./dispute-scope.md) — this one only places it in the
full matrix.

## TL;DR

- 46 public functions, 5 authorization shapes, **zero un-gated
  fund-moving paths**: 24 auth-gated calls and 22 permissionless calls
  (9 permissionless state changes + 13 no-auth views).
- **Permissionless is deliberate, and safe by construction** — a
  permissionless call can only complete a check the deal already fixed at
  lock-in (a deadline lapsed, both tranches resolved, FX comparison
  computed). It can never grant anyone anything they weren't already
  entitled to under the agreed terms, and never redirects anything.
- **No admin surface exists at all**: no owner, no pause, no upgrade, no
  privileged entry point. That is the contract's strongest match to PRD
  §4.5's "no unilateral drain, pause, or redirect" claim.
- Two deliberate divergences from a plain PRD reading — both *stricter*
  than the PRD, both documented below: `reassign_buyer` requires a third
  signature (the incoming buyer's) beyond §4.8's "cooperative consent";
  and the PRD's member-list "joint amendment" path does not exist on
  chain (the ledger is immutable, as §4.9's record-only design intends).

## 1. The complete matrix

`require_once_each` = one `require_auth()` per *distinct* address
(same-address parties don't double-sign). "Permissionless" = the function
calls no `require_auth()` at all.

| Function | Auth required | PRD basis |
| --- | --- | --- |
| `initialize` | **Buyer only** | §4.5 — the buyer fixes the deal's release conditions at creation; cooperative/operator co-signing creation is not asked for. |
| `set_allocation` | **Cooperative** | §4.9 Rung 1 — the cooperative authors the member entitlement record. Cooperative-gated, not buyer-consented (it is the cooperative's own membership data). |
| `set_allocation_root` | **Cooperative** | #388 — commits the member wallet list as a Merkle root, the same author and `Draft`-only rule as `set_allocation`. Only on a Rung 2/3 commitment (#378). |
| `claim_share` | **The member's wallet** (the one in the leaf) | #388 — a correct proof signed by anyone else is refused; the wallet is part of what the root commits to. |
| `sweep_member_pool` | **Permissionless** | #388 — after the claim window, pays what is left to the cooperative, a recipient fixed by the terms. |
| `push_shares` | **Permissionless** | #378 — pays leaves of the committed root to their bound wallets, or to the cooperative for a member who has none. The caller chooses who is paid next, never to whom or how much; every destination is a wallet in the root the buyer agreed to. |
| `bind_member_wallet` | **Member's wallet + cooperative** | #379 — opts a member in to Rung 3 pushes. The wallet signs so nobody is made a payee without their key; the cooperative signs because the member is its own. Re-binding needs both again plus `wallet_rebind_cooldown_secs`. Routes no money: a push still goes only to the wallet in the leaf. |
| `set_member_registry` | **Buyer + cooperative** | #391 — agrees the member-uniqueness registry, `Draft` only. |
| `consent_multi_commitment` | **Cooperative** | #391 — half of the two-party multi-crop override. |
| `release_members` | **Permissionless** | #391 — frees a terminal commitment's members in the registry; moves no funds. |
| `get_allocation_root`, `get_member_pool`, `has_claimed`, `quote_share`, `get_member_registry`, `get_member_wallet` | **None (views)** | Read-only (#388–#391, #379). |
| `set_cover` | **Buyer + cooperative** | #435 — attaches or detaches a parametric cover before the lock. Both sign because it changes what `lock` charges the buyer and what the cooperative is protected by. |
| `lock` | **Buyer** | §8 — deposit of the advance tranches happens "on lock-in". |
| `release_advance_1` | **Permissionless** | §8 tranche 1 — merely opens the claim window; can't move funds. |
| `claim_advance_1` | **Cooperative** | §8 — the tranche-1 entitlement holder claims it. |
| `claim_all_open_tranches` | **Cooperative** | #457 batch helper — same cooperative auth as the individual claims, asked once for the whole batch. Never requires a sponsor or relayer signature (#458). |
| `reclaim_advance_1` | **Buyer** | §8 — "expiring back to the buyer if unclaimed within N days". |
| `mark_checkpoint` | **Warehouse operator** | §8 tranche 2 — "on mid-season checkpoint attestation". |
| `release_advance_2` | **Permissionless** | §8 tranche 2 — opens the claim window; can't move funds. |
| `claim_advance_2` | **Cooperative** | §8 — same as tranche 1. |
| `reclaim_advance_2` | **Buyer** | §8 — same as tranche 1. |
| `ready_for_delivery` | **Cooperative** | Signals intent to deliver; opens the remainder-payment window. |
| `fund_remainder` | **Buyer** | The second half of two-phase funding (Dep. 5) — buyer pays the balance of the escrow. |
| `expire_remainder_window` | **Permissionless** | Buyer-default consequence: the deadline either passed unfunded or it didn't — who calls changes nothing. Sweeps to the cooperative per the terms fixed at lock-in. |
| `reclaim_on_nondelivery` | **Buyer** | Seller-non-delivery: returns the current balance to the buyer once the delivery deadline passes unfulfilled. Pays the caller's own reclaim right, so gated on the caller. |
| `extend_delivery_deadline` | **Buyer + cooperative** | Both parties may agree to move the delivery deadline later while the deal remains pre-delivery and the existing deadline has not passed. Shortening and dispute-state calls are rejected. |
| `confirm_delivery` | **Warehouse operator** | §4.1/§4.5 — the operator is the independent delivery oracle; "release requires buyer plus warehouse-operator attestation". |
| `confirm_delivery_with_evidence` | **Warehouse operator** | Same attestation as `confirm_delivery`, with the quality readings and document hash committed alongside it (#411). The evidence is the operator's record, so only the operator signs it. |
| `settle` | **Permissionless** | §4.1 — conditional release executes pre-agreed math on already-recorded state; nobody (not even the buyer) can withhold it once conditions are met. This is what "no unilateral drain" actually buys. |
| `resolve_fx_shortfall` | **Permissionless** | §4.2 option (b)/§16.3 — a one-time comparison of escrowed-vs-converted obligation; deterministic on the oracle read. |
| `refresh_fx_quote_status` | **Permissionless** | #1 — records the answer of the same staleness check (`Commitment::fx_quote_stale`, the "waiting on a fresh quote" signal). Informational only: takes no outcome parameter, moves nothing, and no guard reads the flag back. |
| `fund_fx_shortfall` | **Buyer** | §4.2 option (b) — "buyer tops up" at settlement when the rate moved. Fund-mover, correctly gated to the payer. |
| `expire_fx_shortfall_window` | **Permissionless** | Buyer-default path if the top-up never funds; same uncontested deadline logic as `expire_remainder_window`. |
| `cancel` | **Buyer + cooperative** | Edge table — "Mutual cancellation: defined unwind… no penalty, logged". Mutual by definition, both signatures required. |
| `reassign_buyer` | **Current buyer + cooperative + incoming buyer** | §4.8 — "transferable to another KYB-verified buyer with cooperative consent". The *incoming buyer's* signature is deliberately beyond the PRD (see §3.1). |
| `set_buyer_approval` | **Cooperative** | §4.8 "with cooperative consent", given ahead of time (#434). Decides which addresses `transfer_buyer` accepts; moves nothing. Also legal while `Disputed`, so an approval can be withdrawn before a lapsed freeze lets the position move again. |
| `transfer_buyer` | **Current buyer + incoming buyer** | §4.8 — `reassign_buyer` with the cooperative's recorded approval in place of its live signature (#434). An address without one is refused with `BuyerNotApproved`. |
| `reassign_operator` | **Current buyer + cooperative + incoming operator** | #203 — three-party consent transfers the `warehouse_operator` position. Requires the incoming operator's signature so a third party cannot be saddled with the `confirm_delivery` attestation obligation without their knowledge. |
| `flag_dispute` | **The flagger**, who must be one of the three named parties (own auth; strangers rejected `NotAParty`) | §4.8 must-have "dispute flagging with defined escalation"; optionally records `reason_code` and anchors an initial `evidence_hash` (#445). See `dispute-scope.md`. |
| `add_evidence` | **The caller**, who must be one of the three named parties (own auth; strangers rejected `NotAParty`) | Anchors a 32-byte evidence digest while `Disputed`, capped at `MAX_DISPUTE_EVIDENCE` (#445). |
| `resolve_dispute` | **All three parties** | Unanimous resume — `dispute-scope.md` §2; refunds any active arbitration fees and returns any posted arbiter bond (#446). |
| `resolve_dispute_split` | **Buyer + cooperative** | Agreed partial split of remaining escrow into `SettledBySplit` (#443); refunds any active arbitration fees and returns any posted arbiter bond (#446). |
| `expire_dispute_window` | **Permissionless** | Timeout resume so one refuser can't freeze a commitment forever; refused (`ArbitrationActive`) while an accepted arbiter holds a bond; refunds unaccepted arbitration fees (#446). |
| `configure_arbitration` | **Buyer + cooperative** | One-time opt-in configuration of `ArbiterConfig` in `Draft` before `lock` (#446). |
| `fund_arbiter_fee` | **The payer**, who must be `buyer` or `cooperative` | Escrows the payer's share of `ArbiterConfig::fee_amount` while `Disputed` (#446). |
| `accept_arbitration` | **Configured arbiter** | Posts `bond_amount`, opens `ruling_deadline`, and extends `dispute_deadline` to at least `ruling_deadline` (#446). |
| `arbiter_rule_split` | **Configured arbiter** | Issues binding partial-split ruling within `ruling_deadline`, receiving `fee + bond` and settling remaining escrow into `SettledBySplit` (#443, #446). |
| `forfeit_arbiter_bond` | **Permissionless** | Callable strictly after `ruling_deadline` on arbiter no-show: refunds paid fees and splits forfeited bond 50/50 between buyer and cooperative (#446). |
| `configure_arbiter_panel` | **Buyer + cooperative** | One-time opt-in k-of-n arbiter panel in `Draft` before `lock` (#442). No panel member may be a named party. |
| `commit_panel_vote`, `reveal_panel_vote` | **The voting arbiter**, who must be on the panel (strangers rejected `NotAPanelArbiter`) | Commit and open one hidden vote in the active dispute (#442). |
| `tally_panel` | **Permissionless** | Applies the result the revealed votes already fix; the caller chooses nothing (#442). |
| `get_panel_config`, `get_panel_state` | **None (views)** | Read-only (#442). |
| `configure_yield` | **Buyer + cooperative** | One-time opt-in yield strategy, distribution policy and loss-bearer rule in `Draft` before `lock` (#429–#431). |
| `retry_withdrawal` | **Permissionless** | Pays only payouts already recorded as owed (`PendingWithdrawal`), oldest first; not status-gated so terminal commitments can still collect (#431). |
| `assign_receivable` | **Cooperative + lender** | Assigns the cooperative's terminal payouts to `lender` up to `amount_cap` (#432). The buyer is notified by event, not asked: its own payouts are untouched. |
| `revoke_receivable` | **Cooperative + lender** | Revocation only with the lender's consent (#432). |
| `get_yield_config`, `get_yield_state`, `get_receivable` | **None (views)** | Read-only (#429–#432). |
| `configure_depeg_breaker` | **Buyer + cooperative** | One-time depeg circuit breaker — oracle feed, peg, threshold, maximum hold and loss-allocation rule — agreed in `Draft` before `lock` (#417). No setter and no admin override afterwards. |
| `check_peg` | **Permissionless** | Records an oracle fact only: opens the one peg hold (token off-peg or feed unreadable) or closes it on a fresh in-band quote (#417). Takes no outcome parameter and moves nothing. |
| `get_depeg_config`, `get_peg_hold` | **None (views)** | Read-only (#417). |
| `claim_all_open_tranches` | **Cooperative** | #457 — claims every open, unclaimed tranche in one call; once, for the whole batch. |
| `get_oracle_config`, `get_metadata`, `get_price_index_config`, `get_price_index_base`, `oracle_rate`, `get_allocation`, `get_dispute_evidence`, `get_arbiter_config`, `get_arbitration_state`, `get_status`, `get_commitment`, `get_commitment_view`, `available_actions` | **None (views)** | Read-only; no state change, no funds. `get_commitment_view` is the versioned read model (#256, schema version 4 since #378); `get_commitment` stays for backward compatibility. `available_actions` reports each currently legal state-changing call's function name, `AuthParty` and `ActionDeadline`; it is derived from the same private `can_*` predicates the real guards call. `get_metadata` (#456), `get_price_index_config` and `get_price_index_base` (#455) expose the new stored config and snapshot. |
| `get_oracle_config`, `oracle_rate`, `get_allocation`, `get_dispute_evidence`, `get_arbiter_config`, `get_arbitration_state`, `get_status`, `get_commitment`, `get_commitment_view`, `get_receivable_view`, `is_buyer_approved`, `get_cover`, `available_actions` | **None (views)** | Read-only; no state change, no funds. `get_commitment_view` is the versioned read model (#256); `get_commitment` stays for backward compatibility. `available_actions` reports each currently legal state-changing call's function name, `AuthParty` and `ActionDeadline`; it is derived from the same private `can_*` predicates the real guards call. |

Auth internals worth knowing when reading the code: `claim_advance_1/2`
and `claim_all_open_tranches` route through the private `claim_tranche` /
`claim_tranche_inner` path (cooperative auth) and
`reclaim_advance_1/2` through `reclaim_tranche` (buyer auth), so the
matrix reads the site of enforcement, not the public wrapper.
`require_once_each` deduplicates — if two named roles share one address,
that address signs once (tests: `cancel_succeeds_when_buyer_and_cooperative_share_one_address`,
`reassign_buyer_succeeds_when_buyer_and_cooperative_share_one_address`,
`all_three_identical_parties_accept_only_that_principals_signature`,
`two_of_three_identical_parties_still_require_the_distinct_partys_auth`).
For a runnable client-side walkthrough of collecting those signatures —
including the shared-address case — see
[`examples/ts/cancel-multiparty.ts`](../examples/ts/cancel-multiparty.ts) and
its [README](../examples/ts/README.md).

**Contract-account parties are supported.** Every gate is
`Address::require_auth()`, and the host dispatches that to the address's
`__check_auth` when the party is a deployed contract rather than a classic
account — there is no allow-list of account types, no signature-count
assumption and no change needed in this contract. A cooperative shared wallet
or a buyer treasury can therefore be a multisig/custom account, including in
the multi-party methods where `require_once_each` builds one auth tree across
all three parties. [`tests/custom_account.rs`](../contracts/escrow/tests/custom_account.rs)
pins this end to end with a test-only 2-of-3 ed25519 account: the full
lifecycle with the account as cooperative and separately as buyer, plus
below-threshold-rejected then accepted pairs for the single-party `lock` and
`set_allocation` and the two-party `cancel`, the three-party
`reassign_buyer`, the `flag_dispute`/`resolve_dispute` round-trip, and
`settle`. The account also asserts it receives the complete context list —
`lock` is the escrow call plus the nested `token.transfer`, not just the outer
call.

### 1.1 What the buyer's wallet actually signs

The three buyer-gated funding calls — `lock`, `fund_remainder`,
`fund_fx_shortfall` — each make a nested `token.transfer(buyer, contract,
amount)` inside the top-level invocation. The authorization a wallet shows is
that **tree**, not just the method name, so the buyer is signing the exact
amount as well as the call:

| Call | Amount covered by the buyer's signature tree |
| --- | --- |
| `lock` | `deposit_amount` = `(advance1_bps + advance2_bps)` of `total_amount`, and a second transfer of the premium to the cover when `set_cover` attached one |
| `fund_remainder` | `total_amount - deposit_amount` |
| `fund_fx_shortfall` | `Commitment::fx_shortfall_amount` as computed by `resolve_fx_shortfall` |

That binding is pinned by `lock_auth_tree_carries_exactly_the_deposit`,
`fund_remainder_auth_tree_carries_exactly_the_remainder`,
`fund_fx_shortfall_auth_tree_carries_exactly_the_shortfall`, and the three
matching `..._rejects_a_buyer_auth_tree_signed_for_a_different_...` tests,
which assert the recorded `env.auths()` sub-invocation argument and reject a
`mock_auths` entry scoped to a different amount (#253). A change to
`deposit_amount`'s rounding, or to how the remainder is computed, therefore
changes what the wallet is asked to approve — the signature is the last line of
defence, and these tests are what keeps it honest.

## 2. Why "permissionless" is safe here, not sloppy

The eight permissionless functions share one property, and it is worth
stating as an invariant a reviewer can check each against: **the call can
only complete a fact the deal already fixed at lock-in.**

- `release_advance_1/2` move nothing — they timestamp a claim window
  that the state machine already defined. (Security-reviewed on the
  record in [permissionless-release-review.md](./permissionless-release-review.md),
  #2, with the adversarial-timing scenarios pinned by
  `tests/permissionless_release_review.rs`.)
- `expire_remainder_window` / `expire_fx_shortfall_window` execute a
  deadline the buyer's own funding behavior decided. Waiting for the
  *other* side to call the buyer-default path would hand the defaulting
  party a veto over the consequence of its own default.
- `settle` pays recorded, already-determined amounts (settlement_bps,
  already-claimed advances, funded shortfall) — the math is closed
  before the call.
- `resolve_fx_shortfall` is one-time and deterministic on the oracle
  read; re-resolving isn't allowed (`FxAlreadyResolved`), so timing of
  the call buys nobody anything.
- `refresh_fx_quote_status` merely records what a fresh oracle read
  said (the #1 "waiting on a fresh quote" flag); no outcome parameter,
  no guard reads the flag, and the worst a wrong flag can do is mislead
  a display.
- `expire_dispute_window` restores exactly the pre-dispute status — it
  cannot decide anything the parties hadn't already agreed.

None of them accepts an outcome parameter from the caller. That is the
line between this and the "privileged entry point" the non-custodial
claim would forbid — and it is the same line PRD §4.5 draws ("no
unilateral drain, pause, or redirect").

## 3. Drift against the PRD — deliberate, and documented

### 3.1 `reassign_buyer`: three signers, where §4.8 says one consent

PRD §4.8: the buyer position is "transferable to another KYB-verified
buyer with cooperative consent". The contract requires **three**
signatures: current buyer, cooperative, *and the incoming buyer*. This is
stricter than the PRD, deliberately (HANDOFF Deployment 4): novation
forced onto an unwilling incoming buyer is not a transfer anyone should
want, and the incoming buyer is the one party the PRD text leaves
unmentioned precisely because transfer mechanics were underspecified
there. The contract took the safe superset. **Do not "fix" this to two
signatures without a product decision that an unwilling buyer can be
assigned a live obligations contract.**

### 3.2 Member-list disputes: no on-chain "joint amendment"

The PRD's edge-case table says allocation is "immutable post-lock-in
except by joint amendment; disputes resolve off-chain against the
recorded list." The contract implements the immutable half — no amend
function exists — and the off-chain-resolve-against-the-recorded-list
half is a process matter that needs no contract surface. The "except by
joint amendment" clause has no on-chain path today. This is consistent
with §4.9 Rung 1 (record-only ledger), but if a pilot ever needs an
on-chain amendment, it is new work with real design questions (what
counts as joint — buyer too? — and how to audit the change); it must not
be smuggled in as a relaxed guard on `set_allocation`.

### 3.3 Where the PRD and code agree, verbatim

- §4.5 "HarvestLock holds no keys… is not a signer" — there is no
  HarvestLock address, admin key, or pause anywhere in the contract.
- §16.3's least-bad answer for upgradeability — "no upgrade key" — is the
  as-built state in its strongest form: no upgrade function was ever
  written.
- §4.6 "contract terms bind the cooperative entity, not the lead's
  personal key" — the contract's only notion of a party is an `Address`;
  the social-recovery machinery lives at the wallet layer by design.
- §4.5 "release requires buyer plus warehouse-operator attestation" — as
  built: buyer funds (`lock` / `fund_remainder` / `fund_fx_shortfall`),
  operator attests (`confirm_delivery`), release (`settle`) then runs
  permissionlessly. The buyer's authorization is exercised at funding
  time, not as a per-payout veto — once the conditions the buyer set at
  creation are met, no one can unilaterally hold the money back. That
  inversion is the point of the non-custodial design, and it is the one
  place a reader should double-check their intuition.

## 4. Guardrails for future contributors

- **Every new public function must pick a shape from §1** and say so in
  its doc comment — CI enforces the comment half
  (`.github/scripts/check_auth_docs.sh`: auth vocabulary required on
  every public method), and this file is the human-readable other half.
- **Multi-party functions compose through `require_once_each`**, never
  chained raw `require_auth()` calls — the dedupe and replay-safety
  properties are test-pinned (`auth_entry_for_one_method_cannot_authorize_a_different_method`,
  `auth_entry_for_one_argument_set_cannot_authorize_a_different_argument_set`,
  `cancel_auth_entry_for_one_instance_cannot_cancel_another`,
  `resolve_dispute_auth_entry_for_one_instance_cannot_resolve_another`,
  `expired_staged_auth_entry_fails_cleanly_with_no_partial_state`). The
  two per-instance tests are the realistic one-contract-per-commitment case:
  the same cooperative's consent for deal A cannot authorize deal B, even
  when both deals name the same three parties.
- **A permissionless function may not take an outcome parameter.** If a
  proposed function needs one, it is a party-gated action wearing the
  wrong clothes.
- **No privileged role may be added without revisiting §4.5.** There is
  currently no admin surface to extend; the regulatory posture in the
  PRD depends on that staying true.
