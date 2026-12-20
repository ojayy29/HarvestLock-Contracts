import { Buffer } from "buffer";
import { Address } from "@stellar/stellar-sdk";
import {
  AssembledTransaction,
  Client as ContractClient,
  ClientOptions as ContractClientOptions,
  MethodOptions,
  Result,
  Spec as ContractSpec,
} from "@stellar/stellar-sdk/contract";
import type {
  u32,
  i32,
  u64,
  i64,
  u128,
  i128,
  u256,
  i256,
  Option,
  Timepoint,
  Duration,
} from "@stellar/stellar-sdk/contract";
export * from "@stellar/stellar-sdk";
export * as contract from "@stellar/stellar-sdk/contract";
export * as rpc from "@stellar/stellar-sdk/rpc";

if (typeof window !== "undefined") {
  //@ts-ignore Buffer exists
  window.Buffer = window.Buffer || Buffer;
}




/**
 * Errors returned by contract entry points. Each variant is encoded as a
 * fixed `u32` discriminant (`#[contracterror]`) so the generated host value
 * is stable across builds and can be matched by off-chain clients without
 * inspecting source.
 */
export const Errors = {
  1: {message:"AlreadyInitialized"},
  2: {message:"NotInitialized"},
  3: {message:"InvalidState"},
  4: {message:"InvalidBps"},
  5: {message:"ZeroAmount"},
  6: {message:"InvalidWindow"},
  7: {message:"NotYetOpened"},
  8: {message:"AlreadyClaimed"},
  9: {message:"AlreadyExpired"},
  10: {message:"ClaimWindowPassed"},
  11: {message:"ClaimWindowNotPassed"},
  /**
   * A tranche is neither claimed nor expired yet — `settle` refuses to
   * run until someone resolves it via `claim_advance_*` or
   * `reclaim_advance_*`.
   */
  12: {message:"TrancheUnresolved"},
  13: {message:"RemainderAlreadyFunded"},
  /**
   * `fund_remainder` called after `remainder_deadline` has *strictly*
   * passed — the deadline second itself is still in time.
   */
  14: {message:"RemainderWindowPassed"},
  /**
   * `expire_remainder_window` called at or before
   * `remainder_deadline` — the deadline second itself still belongs to
   * the buyer's funding window, so expiry needs strictly more than the
   * deadline, not merely the deadline.
   */
  15: {message:"RemainderWindowNotPassed"},
  /**
   * `confirm_delivery` called while `ReadyForDelivery` but the buyer
   * hasn't funded the remainder yet.
   */
  16: {message:"RemainderNotFunded"},
  /**
   * `reclaim_on_nondelivery` called at or before `delivery_deadline` —
   * the deadline second itself still belongs to the cooperative.
   */
  17: {message:"DeliveryDeadlineNotPassed"},
  /**
   * `contracted_quantity` was zero at `initialize`.
   */
  18: {message:"InvalidQuantity"},
  /**
   * `grade_price_bps` was empty, or contained an entry over 10_000
   * (a grade worth more than the pre-agreed full unit price) at
   * `initialize`.
   */
  19: {message:"InvalidGradeSchedule"},
  /**
   * `confirm_delivery`'s `grade_index` didn't land inside
   * `grade_price_bps`.
   */
  20: {message:"InvalidGradeIndex"},
  /**
   * `set_allocation` called a second time — the allocation ledger is
   * one-time and immutable once recorded.
   */
  21: {message:"AllocationAlreadySet"},
  /**
   * `set_allocation`'s `members` was empty, or the sum of every
   * entry's `share_bps` exceeded 10_000.
   */
  22: {message:"InvalidAllocation"},
  /**
   * `get_allocation` called before `set_allocation` ever ran.
   */
  23: {message:"AllocationNotSet"},
  /**
   * The supplied oracle config has one of these problems:
   * - both asset fields are present or both are missing;
   * - `max_age_secs == 0`: a zero staleness bound would reject every
   * real quote, which is never what a caller actually wants (that's
   * what leaving `oracle_config` as `None` is for); or
   * - `denominated_amount <= 0` or `> MAX_DENOMINATED_AMOUNT` (#247):
   * a non-positive value would make `resolve_fx_shortfall` owe the
   * cooperative nothing after a full delivery, and an oversized one
   * would overflow `bps_amount` and trap at settlement.
   */
  24: {message:"InvalidOracleConfig"},
  /**
   * `oracle_rate` or `resolve_fx_shortfall` called but `initialize`
   * never set an `oracle_config` for this commitment — the only two
   * functions that read the oracle at all (#124).
   */
  25: {message:"OracleNotConfigured"},
  /**
   * The configured Reflector oracle returned `None` for
   * the configured asset — it doesn't quote that asset at all
   * (call the oracle's own `assets()` to check what it does quote).
   */
  26: {message:"OraclePriceUnavailable"},
  /**
   * The most recent quote is older than `oracle_config.max_age_secs`
   * allows (PRD §16.3's staleness bound) — refused rather than
   * returned, since a caller silently getting a too-old rate is worse
   * than getting no rate at all.
   */
  27: {message:"OracleStale"},
  /**
   * `resolve_fx_shortfall` called a second time — one-time and
   * immutable, same reasoning as `set_allocation`: re-resolving later
   * against a different rate would let either side game the number
   * by choosing when to call it.
   */
  28: {message:"FxAlreadyResolved"},
  /**
   * `fund_fx_shortfall`/`expire_fx_shortfall_window`/`settle` called
   * before `resolve_fx_shortfall` has run for an oracle-configured
   * commitment.
   */
  29: {message:"FxNotResolved"},
  /**
   * `settle` called while a resolved FX shortfall is still unfunded.
   */
  30: {message:"FxShortfallUnfunded"},
  /**
   * `fund_fx_shortfall`/`expire_fx_shortfall_window` called but
   * `resolve_fx_shortfall` found no shortfall at all (the escrowed
   * amount already covered the fresh-rate-converted obligation) —
   * there's nothing to fund or expire.
   */
  31: {message:"NoFxShortfall"},
  /**
   * `fund_fx_shortfall` called a second time.
   */
  32: {message:"FxShortfallAlreadyFunded"},
  /**
   * `fund_fx_shortfall` called after `fx_shortfall_deadline` has
   * *strictly* passed — too late to cure, though the deadline second
   * itself is still in time.
   */
  33: {message:"FxShortfallWindowPassed"},
  /**
   * `expire_fx_shortfall_window` called at or before
   * `fx_shortfall_deadline` — the deadline second itself still belongs
   * to the buyer's funding window, matching `fund_fx_shortfall`'s own
   * inclusive cut-off (`now > deadline`).
   */
  34: {message:"FxShortfallWindowNotPassed"},
  /**
   * `flag_dispute`'s `flagger` argument wasn't the buyer, cooperative,
   * or warehouse operator — only a named party to the deal can flag
   * one, not an arbitrary third address.
   */
  35: {message:"NotAParty"},
  /**
   * `expire_dispute_window` called at or before `dispute_deadline` — the
   * deadline second itself is still inside the freeze.
   */
  36: {message:"DisputeWindowNotPassed"},
  /**
   * `initialize`'s `grade_price_bps` held more than
   * `MAX_GRADE_ENTRIES` entries — longer than any real grading
   * schedule needs, and unbounded work the contract shouldn't accept.
   */
  37: {message:"GradeScheduleTooLong"},
  /**
   * `set_allocation`'s `members` held more than
   * `MAX_ALLOCATION_MEMBERS` entries — beyond the PRD's specified
   * cooperative scale, and unbounded storage the contract shouldn't
   * accept.
   */
  38: {message:"AllocationTooLarge"},
  /**
   * `initialize`'s `total_amount` exceeded `MAX_TOTAL_AMOUNT`
   * (`i128::MAX / 10_000`) — a commitment whose `bps_amount` arithmetic
   * would overflow, and therefore one that could never be locked or
   * settled.
   */
  39: {message:"AmountTooLarge"},
  /**
   * The configured Reflector oracle returned a zero or negative price;
   * non-positive exchange rates cannot produce a valid settlement amount.
   */
  40: {message:"OraclePriceInvalid"},
  /**
   * `expire_delivery_window` called before `delivery_deadline +
   * remainder_window_secs` has strictly passed.
   */
  41: {message:"DeliveryGraceWindowNotPassed"},
  /**
   * `flag_dispute` called after the per-commitment `MAX_DISPUTE_FLAGS`
   * cap has been reached.
   */
  42: {message:"DisputeCapReached"},
  /**
   * `confirm_delivery` called after `delivery_deadline` has *strictly*
   * passed (`now > delivery_deadline`).
   */
  43: {message:"DeliveryDeadlinePassed"},
  /**
   * The oracle conversion's numerator or decimal divisor cannot be
   * represented as an `i128`; settlement must not trap on unusable oracle
   * values.
   */
  44: {message:"OracleConversionOutOfRange"},
  /**
   * The configured Reflector oracle returned a quote timestamp later than
   * the current ledger timestamp; future quotes cannot satisfy freshness.
   */
  45: {message:"OracleTimestampInFuture"},
  /**
   * The configured oracle contract could not answer at all (#245): the
   * cross-contract `lastprice` or `decimals` call failed in a way the
   * host lets the caller recover from.
   */
  46: {message:"OracleUnavailable"},
  /**
   * `lock` called after `delivery_deadline` has *strictly* passed (`now
   * > delivery_deadline`) — the deadline second itself is still in time,
   * matching every other deadline here.
   */
  47: {message:"LockAfterDeliveryDeadline"},
  /**
   * `extend_delivery_deadline` was asked to move the deadline backwards
   * or leave it unchanged.
   */
  48: {message:"DeliveryDeadlineNotExtended"},
  /**
   * `flag_dispute` (with an `evidence_hash`) or `add_evidence` would exceed
   * `MAX_DISPUTE_EVIDENCE` anchored hashes for this commitment (#445).
   */
  49: {message:"EvidenceCapReached"},
  /**
   * `configure_arbitration` or `configure_arbiter` called a second time —
   * terms are one-time and immutable once fixed (#444, #446).
   */
  50: {message:"ArbiterAlreadyConfigured"},
  /**
   * An arbitration or escalation method was called with no arbiter
   * configured (#444, #446).
   */
  51: {message:"ArbiterNotConfigured"},
  /**
   * `configure_arbitration` received invalid parameters: negative or
   * oversized `fee_amount` / `bond_amount` (`> MAX_TOTAL_AMOUNT`),
   * `buyer_fee_bps > 10_000`, `ruling_window_secs == 0`, or `arbiter`
   * equal to `buyer` or `cooperative` (#446). Also returned by
   * `configure_arbiter` / `configure_arbiter_panel` for an arbiter who is a
   * party, a panel that is empty, too large or has duplicates, or a
   * threshold outside `1..=arbiters.len()`; and by `reassign_buyer` /
   * `reassign_operator` when the incoming party is an arbiter (#441, #442).
   */
  52: {message:"InvalidArbiterConfig"},
  /**
   * `fund_arbiter_fee` called by a party whose share is already funded, or
   * after the full arbitration fee has already been escrowed (#446).
   */
  53: {message:"ArbiterFeeAlreadyFunded"},
  /**
   * `accept_arbitration` called before both parties' shares of the arbiter
   * fee have been funded (#446).
   */
  54: {message:"ArbiterFeeNotFunded"},
  /**
   * `accept_arbitration` called when the arbiter has already accepted and
   * posted the no-show bond (#446).
   */
  55: {message:"ArbitrationAlreadyAccepted"},
  /**
   * `arbiter_rule_split` or `forfeit_arbiter_bond` called when no arbiter
   * has accepted the dispute (#446).
   */
  56: {message:"ArbitrationNotAccepted"},
  /**
   * `arbiter_rule_split` called strictly after `ruling_deadline` — the
   * arbiter's ruling window has closed and the bond is subject to
   * `forfeit_arbiter_bond` (#446).
   */
  57: {message:"RulingWindowPassed"},
  /**
   * `forfeit_arbiter_bond` called at or before `ruling_deadline` — the
   * deadline second itself still belongs to the arbiter's ruling window (#446).
   */
  58: {message:"RulingWindowNotPassed"},
  /**
   * `expire_dispute_window` called while an accepted arbitration holds an
   * active arbiter bond — the arbitration must conclude via
   * `arbiter_rule_split`, party settlement (`resolve_dispute` /
   * `resolve_dispute_split`), or `forfeit_arbiter_bond` first (#446).
   */
  59: {message:"ArbitrationActive"},
  /**
   * `configure_yield` called a second time — the yield strategy, its
   * distribution policy and its loss-bearer rule are one-time and immutable
   * once agreed in `Draft` (#429, #430, #431).
   */
  60: {message:"YieldAlreadyConfigured"},
  /**
   * A yield-only method (`retry_withdrawal`) was called on a commitment
   * with no `YieldConfig` (#431).
   */
  61: {message:"YieldNotConfigured"},
  /**
   * `configure_yield` received invalid parameters: `max_utilisation_bps`
   * outside `1..=10_000`, a `YieldRecipient::Split` share over 10_000 bps,
   * or a `pool` equal to the settlement token or to this contract (#429).
   */
  62: {message:"InvalidYieldConfig"},
  /**
   * `retry_withdrawal` called with nothing to retry: no pending payout is
   * queued and no funds of a terminal commitment remain in the pool (#431).
   */
  63: {message:"NoPendingWithdrawal"},
  /**
   * `assign_receivable` called while an assignment is already on record —
   * revoke it (with the lender's consent) before assigning again (#432).
   */
  64: {message:"ReceivableAlreadyAssigned"},
  /**
   * `revoke_receivable` called with no receivable assignment on record (#432).
   */
  65: {message:"ReceivableNotAssigned"},
  /**
   * `assign_receivable` received an `amount_cap` outside
   * `1..=MAX_TOTAL_AMOUNT`, or a `lender` equal to the cooperative (#432).
   */
  66: {message:"InvalidReceivable"},
  /**
   * `initialize`'s `price_index_config` was `Some` with
   * `max_age_secs == 0` or a `participation_bps`/`band_bps` over
   * 10_000.
   */
  67: {message:"InvalidPriceIndexConfig"},
  /**
   * `escalate_dispute` or `arbiter_rule` called at or before
   * `escalation_deadline` (`now <= escalation_deadline`): the negotiation
   * window is still open and arbiter authority opens strictly after it
   * (#444).
   */
  68: {message:"NegotiationWindowNotPassed"},
  /**
   * `escalate_dispute` called when the active dispute has already been
   * escalated to the arbiter (#444).
   */
  69: {message:"DisputeAlreadyEscalated"},
  /**
   * `flag_dispute_with_reason` called with `DisputeReason::Grade`: per
   * `docs/dispute-scope.md`, grade disputes are adjudicated exclusively
   * through the warehouse operator's grading appeals process, not on-chain
   * escrow arbitration (#449).
   */
  70: {message:"GradeDisputeUseOperatorAppeals"},
  /**
   * `arbiter_rule` requested a `RulingOutcome` that is not permitted for
   * the active dispute's `DisputeReason` (#449).
   */
  71: {message:"DisallowedDisputeOutcome"},
  /**
   * `initialize_rollover` called with a `previous_escrow` that is
   * self-referential, uninitialized, unreachable, or not in terminal
   * `Status::Settled` (#450).
   */
  72: {message:"PredecessorNotSettled"},
  /**
   * `initialize_rollover` called with a `buyer` or `cooperative` that does
   * not match the settled predecessor commitment's parties (#450).
   */
  73: {message:"RolloverPartyMismatch"},
  /**
   * `initialize`'s `floor_price_per_unit` was negative or exceeded
   * `total_amount` (#451).
   */
  74: {message:"InvalidFloorPrice"},
  /**
   * `settle` called while a computed floor-price top-up has not been
   * funded by the buyer (#451).
   */
  75: {message:"FloorTopupUnfunded"},
  /**
   * `fund_floor_topup` or `expire_floor_topup_window` called when no
   * floor-price top-up is required (`floor_topup_amount == 0`) (#451).
   */
  76: {message:"NoFloorTopup"},
  /**
   * `fund_floor_topup` or `expire_floor_topup_window` called after the
   * floor-price top-up has already been funded (#451).
   */
  77: {message:"FloorTopupAlreadyFunded"},
  /**
   * `fund_floor_topup` called strictly after `floor_topup_deadline`
   * (`now > floor_topup_deadline`) (#451).
   */
  78: {message:"FloorTopupWindowPassed"},
  /**
   * `expire_floor_topup_window` called at or before `floor_topup_deadline`
   * (`now <= floor_topup_deadline`) (#451).
   */
  79: {message:"FloorTopupWindowNotPassed"},
  /**
   * `cancel_with_unwind` received invalid unwind terms — e.g.
   * `RepaidByDate` not strictly in the future (`date <= now`), or
   * `OffsetAgainstSuccessor` pointing at this escrow contract itself (#452).
   */
  80: {message:"InvalidUnwindTerms"},
  /**
   * `initialize`'s `caller_bounty_bps` exceeded `MAX_CALLER_BOUNTY_BPS`
   * (#453).
   */
  81: {message:"InvalidCallerBounty"},
  /**
   * A bounty-enabled expiry call was passed this escrow contract's own
   * address as the bounty recipient (#453).
   */
  82: {message:"InvalidBountyRecipient"},
  /**
   * `expire_draft` called on a commitment initialized without a draft
   * expiry (`draft_expiry_secs == 0`) (#454).
   */
  83: {message:"DraftExpiryNotSet"},
  /**
   * `expire_draft` called at or before `draft_deadline`
   * (`now <= draft_deadline`) (#454).
   */
  84: {message:"DraftNotExpired"},
  /**
   * `lock` called strictly after `draft_deadline` (`now > draft_deadline`
   * when a draft expiry is configured) (#454).
   */
  85: {message:"DraftExpired"},
  /**
   * `transfer_buyer` was asked to move the position to an address the
   * cooperative has not approved with `set_buyer_approval`, or whose
   * approval it has revoked.
   */
  86: {message:"BuyerNotApproved"},
  /**
   * `lock` could not put the attached cover in force: its provider has not
   * funded it, its season is over, or the premium transfer failed.
   */
  87: {message:"CoverNotActivated"},
  /**
   * `add_tranche` called when the commitment already has [`MAX_TRANCHES`]
   * tranches (the two fixed tranches plus the extra ones) (#440).
   */
  88: {message:"TrancheCapReached"},
  /**
   * A tranche index passed to `add_tranche`'s downstream callers or to
   * `claim_advance`/`reclaim_advance` does not exist (#440).
   */
  89: {message:"InvalidTranche"},
  /**
   * `configure_depeg_breaker` called a second time — the depeg circuit
   * breaker is agreed once, in `Draft`, and never changed (#417).
   */
  90: {message:"DepegAlreadyConfigured"},
  /**
   * `configure_depeg_breaker` received invalid parameters: not exactly
   * one asset selector, `max_age_secs == 0`, `peg_price <= 0`,
   * `depeg_threshold_bps` outside `1..=10_000`, `max_hold_secs` outside
   * `1..=MAX_PEG_HOLD_SECS`, or `buyer_loss_share_bps > 10_000`, or an
   * oracle address that is the settlement token or this escrow (#417).
   */
  91: {message:"InvalidDepegConfig"},
  /**
   * `check_peg` called on a commitment with no depeg circuit breaker
   * configured (#417).
   */
  92: {message:"DepegNotConfigured"},
  /**
   * `settle` called while a peg hold is open (`now <= expires_at`): the
   * settlement token is off its peg and the agreed hold has not yet run
   * out. Wait for `check_peg` to record a recovery, or for the hold to
   * expire (#417).
   */
  93: {message:"PegHoldActive"},
  /**
   * `settle` read the settlement token's price outside the agreed depeg
   * band and no peg hold has been opened yet. Call `check_peg` to open
   * the hold; this error cannot record it itself, since a failed call
   * writes nothing (#417).
   */
  94: {message:"DepegDetected"},
  /**
   * A `RulingOutcome::SettleAsAttested` was requested for a dispute flagged
   * before `Delivered`: there is no attestation to settle on (#441).
   */
  95: {message:"DeliveryNotAttested"},
  /**
   * `commit_panel_vote` or `reveal_panel_vote` called by an address that is
   * not on the configured panel (#442).
   */
  96: {message:"NotAPanelArbiter"},
  /**
   * `commit_panel_vote` called after `commit_deadline` (#442).
   */
  97: {message:"PanelCommitClosed"},
  /**
   * The arbiter has already committed (or already revealed) its vote for
   * this dispute (#442).
   */
  98: {message:"PanelVoteAlreadyCast"},
  /**
   * `reveal_panel_vote` called at or before `commit_deadline` (#442).
   */
  99: {message:"PanelRevealNotOpen"},
  /**
   * `reveal_panel_vote` called after `reveal_deadline` (#442).
   */
  100: {message:"PanelRevealClosed"},
  /**
   * `reveal_panel_vote` called by an arbiter that never committed (#442).
   */
  101: {message:"PanelVoteNotCommitted"},
  /**
   * The revealed vote and salt do not hash to the arbiter's commitment
   * (#442).
   */
  102: {message:"PanelCommitmentMismatch"},
  /**
   * `tally_panel` called while a vote can still be cast or revealed (#442).
   */
  103: {message:"PanelVotingOpen"},
  /**
   * `tally_panel` found no single outcome with enough votes (a tie, a split
   * vote, or too few reveals). The dispute ends through `resolve_dispute`,
   * `resolve_dispute_split`, or `expire_dispute_window` instead (#442).
   */
  104: {message:"PanelNoRuling"},
  /**
   * `expire_dispute_window` refused because the panel reached a ruling that
   * `tally_panel` has not applied yet (#442).
   */
  105: {message:"PanelRulingPending"},
  /**
   * The two oracle sources differ by more than `max_divergence_bps` (#419).
   */
  106: {message:"OraclePricesDiverged"},
  /**
   * Oracle records cover under half of the TWAP window (#420).
   */
  107: {message:"OracleHistoryTooThin"},
  /**
   * `set_member_registry` called when one is already configured (#391).
   * The registry is immutable once agreed: repointing it mid-commitment
   * would strand every member already registered under the old one.
   */
  108: {message:"MemberRegistryAlreadySet"},
  /**
   * A member-uniqueness call was made on a commitment with no registry
   * configured (#391).
   */
  109: {message:"MemberRegistryNotSet"},
  /**
   * `set_allocation` was refused because the configured registry reports a
   * member as already counted by another live commitment (#391, PRD
   * §16.3). The cooperatives can agree an explicit two-party override for
   * legitimate multi-crop membership.
   */
  110: {message:"MemberAlreadyCommitted"},
  /**
   * `release_members` was called before the commitment reached a terminal
   * status (#391). A live commitment's members stay counted.
   */
  111: {message:"MemberReleaseNotTerminal"},
  /**
   * `set_allocation_root` called when one is already set (#388). The root
   * is immutable: a root that can change after `lock` is one the buyer
   * never agreed to.
   */
  112: {message:"AllocationRootAlreadySet"},
  /**
   * A Rung 2 claim was made on a commitment with no allocation root (#388).
   */
  113: {message:"AllocationRootNotSet"},
  /**
   * `claim_share`'s proof does not reconstruct the committed root (#388).
   */
  114: {message:"InvalidProof"},
  /**
   * This member has already claimed their share (#388).
   */
  115: {message:"MemberAlreadyClaimed"},
  /**
   * The claim window has closed, or the pool has already been swept (#388).
   */
  116: {message:"ClaimWindowClosed"},
  /**
   * `sweep_member_pool` called while the claim window is still open (#388).
   */
  117: {message:"ClaimWindowOpen"},
  /**
   * `coop_margin_bps` is over 10_000, or non-zero in a rung other than
   * `DirectByDefault` (#378).
   */
  118: {message:"InvalidCoopMargin"},
  /**
   * The call needs a different `payout_rung` than the one agreed at
   * `initialize` (#378, #379): an allocation root on a Rung 1 commitment,
   * or a push or wallet binding outside Rung 3.
   */
  119: {message:"PayoutRungMismatch"},
  /**
   * `lock` in Rung 2 or 3 without an allocation root (#378). Those rungs
   * pay members from the root, and it cannot be committed after `lock`.
   */
  120: {message:"AllocationRootRequired"},
  /**
   * The member's wallet was bound less than
   * `wallet_rebind_cooldown_secs` ago (#379).
   */
  121: {message:"WalletRebindTooSoon"},
  /**
   * The wallet to bind is this contract or the cooperative itself (#379).
   */
  122: {message:"InvalidMemberWallet"},
  /**
   * `push_shares` was given more than `MAX_PUSH_SHARES` entries (#378).
   */
  123: {message:"PushBatchTooLarge"},
  /**
   * `agree_fallback_rate` called before the fallback grace period has
   * strictly passed since the last failed oracle probe (#422).
   */
  124: {message:"FallbackGraceNotPassed"},
  /**
   * `agree_fallback_rate` or `settle` attempted to use a fallback rate
   * while a fresh oracle quote is still available (#422).
   */
  125: {message:"FreshOracleAvailable"},
  /**
   * `agree_fallback_rate` called when a fallback rate has already been
   * agreed for this commitment — the rate is one-time and immutable (#422).
   */
  126: {message:"FallbackRateAlreadySet"},
  /**
   * `settle` asked to use the fallback rate but none has been agreed yet (#422).
   */
  127: {message:"FallbackRateNotSet"},
  /**
   * `settle` received a `max_slippage_bps` over 10_000 (#423).
   */
  128: {message:"InvalidSlippageBps"},
  /**
   * The on-chain swap returned less than `min_out`, breaching the slippage
   * bound; `settle` fell back to paying the cooperative in the escrow token
   * instead (#423).
   */
  129: {message:"SwapSlippageBreached"},
  /**
   * `settle` requested a swap but no router is configured for this
   * commitment (#423).
   */
  130: {message:"SwapNotConfigured"},
  /**
   * The router contract could not answer at all (unreachable, panicking, or
   * undecodable reply) (#423).
   */
  131: {message:"RouterUnavailable"},
  /**
   * `claim_share` before settlement found nothing new to pay this member:
   * every advance funded so far has already been claimed (#384). Their
   * settlement share becomes claimable when `settle` funds it.
   */
  132: {message:"NothingToClaim"},
  /**
   * `get_member_entitlement` was asked about a member hash that is not
   * in the recorded allocation (#385).
   */
  133: {message:"MemberNotInAllocation"}
}


/**
 * One state-changing call that the current commitment permits.
 */
export interface Action {
  /**
 * Which party (or parties) must authorize the call.
 */
auth: AuthParty;
  /**
 * The timestamp boundary that gates this action, if any.
 */
deadline: ActionDeadline;
  /**
 * The public entry-point to invoke, as a Soroban `Symbol` (e.g.
 * `"claim_advance_1"`).
 */
function: string;
}

/**
 * The lifecycle state of a commitment. Advances monotonically through the
 * main sequence; `Disputed` is a re-entrant pause; `Settled`, `Cancelled`,
 * `Defaulted`, and `Forfeited` are terminal states from which no further
 * state-changing call will succeed.
 */
export type Status = {tag: "Draft", values: void} | {tag: "Locked", values: void} | {tag: "Advance1Released", values: void} | {tag: "CheckpointPassed", values: void} | {tag: "Advance2Released", values: void} | {tag: "ReadyForDelivery", values: void} | {tag: "Delivered", values: void} | {tag: "Settled", values: void} | {tag: "Cancelled", values: void} | {tag: "Defaulted", values: void} | {tag: "Forfeited", values: void} | {tag: "Disputed", values: void} | {tag: "SettledBySplit", values: void};



/**
 * The commitment's peg hold (#417). At most one is ever opened, so the
 * whole delay a depeg can add to settlement is bounded by `max_hold_secs`.
 */
export interface PegHold {
  /**
 * `false` once a fresh in-band quote has closed the hold.
 */
active: boolean;
  /**
 * The last second of the hold: `settle` refuses while
 * `now <= expires_at` and the hold is still `active`.
 */
expires_at: u64;
  /**
 * The last fresh off-peg price `check_peg` read, used by the
 * loss-allocation rule if the hold expires. `0` when the hold opened on
 * an unreadable oracle, or once the peg recovered.
 */
observed_price: i128;
  /**
 * When `check_peg` opened the hold.
 */
started_at: u64;
}


/**
 * Read-only FX health view (#424). Reports the live oracle rate's freshness,
 * divergence from the delivery-attested peg, and whether the rate sits inside
 * an acceptable collar. Zero side effects: no storage writes, no events.
 */
export interface FxHealth {
  /**
 * Divergence of `last_rate` from the delivery-attested peg
 * (`fx_recorded_price`), in basis points. `0` when no peg is recorded
 * or no rate could be read. Positive means the current rate is above the
 * peg; negative means below.
 */
divergence_bps: i128;
  /**
 * `true` when `|divergence_bps|` is within the collar bound
 * (`FX_COLLAR_BPS`), or when there is no peg to collared against.
 * `false` when the rate has drifted outside the collar (#424).
 */
in_collar: boolean;
  /**
 * The last live oracle price, in the oracle's raw `price` units. `0`
 * when no rate could be read (oracle not configured, unavailable, or
 * erroring).
 */
last_rate: i128;
  /**
 * The ledger timestamp of the last quote, or `0` when no quote was read.
 */
last_timestamp: u64;
  /**
 * `true` when a fresh, non-stale rate is available and inside the collar
 * (`!stale && in_collar && last_rate > 0`). `false` means settlement
 * cannot rely on a live oracle quote and may need the fallback path
 * (#422 / #424).
 */
peg_ok: boolean;
  /**
 * `true` when the most recent quote is older than
 * `oracle_config.max_age_secs`, or when no quote could be read at all.
 * Same staleness bound as `refresh_fx_quote_status` (#424).
 */
stale: boolean;
}


/**
 * Whose authorization a callable action needs, as advertised by
 * [`Self::available_actions`].
 */
export type AuthParty = {tag: "Anyone", values: void} | {tag: "Buyer", values: void} | {tag: "Cooperative", values: void} | {tag: "WarehouseOperator", values: void} | {tag: "BuyerAndCooperative", values: void} | {tag: "AllParties", values: void} | {tag: "AnyNamedParty", values: void} | {tag: "BuyerCooperativeAndNewBuyer", values: void} | {tag: "BuyerCooperativeAndNewOperator", values: void} | {tag: "BuyerAndNewBuyer", values: void} | {tag: "BuyerOrCooperative", values: void} | {tag: "Arbiter", values: void} | {tag: "CooperativeAndLender", values: void} | {tag: "PanelArbiter", values: void};


/**
 * One revealed panel vote (#442). Two votes match only if both fields match.
 */
export interface PanelVote {
  /**
 * The cooperative's share for `SplitFunds`; `0` for any other outcome.
 */
coop_bps: u32;
  /**
 * The outcome voted for.
 */
outcome: RulingOutcome;
}


/**
 * On-chain state for a single escrow commitment instance.
 * 
 * **Footprint Audit & Storage Necessity Finding**:
 * A comprehensive review of every field in this struct confirmed that all 33
 * fields are genuinely necessary in on-chain instance storage and cannot be
 * moved off-chain or derived from events:
 * 1. **Auth & Token Routing** (`buyer`, `cooperative`, `warehouse_operator`, `token`):
 * Enforces `require_auth()` and routes token transfers across every lifecycle call.
 * 2. **Financial Terms & Schedules** (`total_amount`, `advance1_bps`, `advance2_bps`,
 * `claim_window_secs`, `remainder_window_secs`, `delivery_deadline`, `contracted_quantity`,
 * `grade_price_bps`):
 * Smart contracts cannot query historical event logs; every guard, deadline check,
 * and settlement payout equation requires these baseline terms on-chain.
 * 3. **State & Lifecycle Flags** (`status`, `created_at`, `advance1_deadline`,
 * `advance1_claimed`, `advance1_expired`, `advance2_deadline`, `advance2_claimed`,
 * `advance2_expired`, `remainder_deadline`, `remainder_funde
 */
export interface Commitment {
  /**
 * Basis points (of `total_amount`) released at lock-in.
 */
advance1_bps: u32;
  /**
 * `true` once `claim_advance_1` has transferred tranche 1 to the
 * cooperative.
 */
advance1_claimed: boolean;
  /**
 * 0 = not yet opened. Once `release_advance_1` runs, this is set to
 * the ledger timestamp after which the cooperative can no longer
 * claim and the buyer becomes eligible to reclaim.
 */
advance1_deadline: u64;
  /**
 * `true` once `reclaim_advance_1` has returned tranche 1 to the buyer.
 */
advance1_expired: boolean;
  /**
 * Basis points released at the mid-season checkpoint.
 */
advance2_bps: u32;
  /**
 * `true` once `claim_advance_2` has transferred tranche 2 to the
 * cooperative.
 */
advance2_claimed: boolean;
  /**
 * 0 = not yet opened. Set by `release_advance_2` to
 * `ledger.timestamp() + claim_window_secs`.
 */
advance2_deadline: u64;
  /**
 * `true` once `reclaim_advance_2` has returned tranche 2 to the buyer.
 */
advance2_expired: boolean;
  /**
 * Account that funded the deposit and receives settlement shortfall
 * refunds.
 */
buyer: string;
  /**
 * Caller bounty in basis points (`0..=MAX_CALLER_BOUNTY_BPS`) paid out of
 * swept balances on permissionless terminal expiry calls (#453).
 */
caller_bounty_bps: u32;
  /**
 * How long the cooperative has to claim an advance once it opens, in
 * seconds.
 */
claim_window_secs: u64;
  /**
 * The quantity (caller-defined unit, e.g. kg) the buyer is contracting
 * for.
 */
contracted_quantity: u32;
  /**
 * Agricultural cooperative — receives advance payouts and the final
 * settlement amount at `settle`.
 */
cooperative: string;
  /**
 * Ledger timestamp when `initialize` ran. Base for
 * `delivery_deadline`.
 */
created_at: u64;
  /**
 * Set by `confirm_delivery`. 0 until then (also a legitimate real
 * value — total crop failure — but nothing reads this field before
 * `Status::Delivered`, so no separate sentinel is needed).
 */
delivered_quantity: u32;
  /**
 * Absolute deadline (`created_at + delivery_window_secs`), computed
 * once at `initialize` — unlike the tranche/remainder deadlines, this
 * one doesn't depend on some other call happening first, so there's no
 * "0 = unset" state for it.
 */
delivery_deadline: u64;
  /**
 * Number of lapsed dispute windows accumulated so far.
 */
dispute_count: u32;
  /**
 * 0 whenever `status` isn't `Disputed`. Reuses `remainder_window_secs`
 * as the window length, same reasoning as `fx_shortfall_deadline`
 * above — see `flag_dispute`'s doc comment for why a dispute freeze
 * needs a bound at all.
 */
dispute_deadline: u64;
  /**
 * Set by `flag_dispute`, the status to restore on `resolve_dispute` or
 * `expire_dispute_window`.
 */
dispute_pre_status: Status;
  /**
 * Absolute deadline (`created_at + draft_expiry_secs`) strictly after
 * which an unlocked `Draft` may be closed permissionlessly via
 * `expire_draft` (#454). `0` means no draft expiry was configured.
 */
draft_deadline: u64;
  /**
 * Minimum guaranteed payout per delivered unit in the settlement token's
 * smallest units, regardless of attested grade (#451). `0` = disabled.
 */
floor_price_per_unit: i128;
  /**
 * Additional buyer top-up owed at settlement because the floor-price
 * guarantee exceeds what is currently escrowed (#451). `0` when no
 * top-up is owed.
 */
floor_topup_amount: i128;
  /**
 * Inclusive deadline (`now + remainder_window_secs`) by which the buyer
 * must fund `floor_topup_amount` (#451). `0` when `floor_topup_amount == 0`.
 */
floor_topup_deadline: u64;
  /**
 * `true` once `fund_floor_topup` has paid `floor_topup_amount`, or when
 * no floor top-up is required (#451).
 */
floor_topup_funded: boolean;
  /**
 * `oracle_config.denominated_amount`, adjusted by `settlement_bps` and
 * converted to the settlement token at the fresh rate
 * `resolve_fx_shortfall` read.
 */
fx_adjusted_total: i128;
  /**
 * Set by `refresh_fx_quote_status` (#1): the most recent
 * oracle-freshness probe found a quote older than
 * `oracle_config.max_age_secs`, i.e.
 */
fx_quote_stale: boolean;
  /**
 * The price and timestamp of the Reflector quote recorded at
 * `confirm_delivery` — if an oracle is configured,
 * `resolve_fx_shortfall` uses this recorded snapshot instead of
 * reading a live quote, fixing the rate at the moment the delivery was
 * attested (PRD §4.2 option (b) first-caller fix).
 */
fx_recorded_price: i128;
  fx_recorded_timestamp: u64;
  /**
 * Set by `resolve_fx_shortfall`, only meaningful when `oracle_config`
 * is `Some`.
 */
fx_resolved: boolean;
  /**
 * How much more the buyer owes beyond what's already escrowed, per
 * `resolve_fx_shortfall`'s comparison.
 */
fx_shortfall_amount: i128;
  /**
 * 0 if `fx_shortfall_amount` is 0 (no deadline needed).
 */
fx_shortfall_deadline: u64;
  /**
 * `true` once `fund_fx_shortfall` has paid the computed top-up, or set
 * immediately by `resolve_fx_shortfall` when no shortfall exists
 * (`fx_shortfall_amount == 0`).
 */
fx_shortfall_funded: boolean;
  /**
 * Set by `confirm_delivery` — which `grade_price_bps` entry the
 * warehouse operator attested.
 */
grade_index: u32;
  /**
 * Pre-agreed grade -> price-multiplier table, in basis points of
 * `total_amount`'s implied unit price (10_000 = full price), set at
 * `initialize` and never changed — "pre-agreed," per the PRD, means
 * agreed before delivery, not decided at settlement time.
 */
grade_price_bps: Array<u32>;
  /**
 * Immutable descriptor of what the commitment is about, set at
 * `initialize` (#456). Also returned by `get_metadata`, included in
 * `get_commitment_view`, and published in the `CommitmentCreated`
 * creation event.
 */
meta: CommitmentMeta;
  /**
 * Address of the settled predecessor commitment this escrow was rolled
 * over from (#450), or `None` for a first-season / standalone commitment.
 */
previous_escrow: Option<string>;
  /**
 * Set by `ready_for_delivery` when the remainder is non-zero and by
 * `fund_remainder` once the buyer's second deposit lands.
 */
remainder_deadline: u64;
  /**
 * `true` once `fund_remainder` has transferred the second-phase
 * payment into escrow.
 */
remainder_funded: boolean;
  /**
 * How long the buyer has to fund the remainder once
 * `ready_for_delivery` opens the window.
 */
remainder_window_secs: u64;
  /**
 * Set by `confirm_delivery`: the combined quantity x grade multiplier,
 * in basis points of `total_amount`, that `settle` pays out against.
 */
settlement_bps: u32;
  /**
 * Current lifecycle state. Updated exclusively through `set_status`,
 * which also emits a `StatusChanged` event.
 */
status: Status;
  /**
 * SAC or native-XLM token contract used for all in-escrow transfers.
 */
token: string;
  /**
 * Full face value of the deal in the settlement token's smallest unit
 * (e.g. stroops for XLM).
 */
total_amount: i128;
  /**
 * Attests crop progress via `mark_checkpoint` and `confirm_delivery`.
 */
warehouse_operator: string;
}

/**
 * Who absorbs principal lost to an insolvent lending pool (#431). Agreed
 * once, in `Draft`, as part of `YieldConfig`.
 */
export type LossBearer = {tag: "Buyer", values: void} | {tag: "Cooperative", values: void} | {tag: "ProRata", values: void};


/**
 * The part of a settlement the members may claim (Rung 2, #388 §4).
 */
export interface MemberPool {
  /**
 * Ledger timestamp after which unclaimed shares may be swept to the
 * cooperative. `settle` sets it to `now + claim_window_secs`.
 */
claim_deadline: u64;
  /**
 * How many members have claimed so far, for the sweep event's count.
 */
claimed_count: u32;
  /**
 * What is left to claim, in settlement-token units.
 */
remaining: i128;
}


/**
 * A live rate read from the configured Reflector oracle, returned by
 * `oracle_rate`. Mirrors Reflector's own `PriceData` shape (see
 * `reflector.rs`) rather than reusing that type directly, since this is
 * this contract's own public interface, not a re-export of Reflector's.
 */
export interface OracleRate {
  /**
 * `price / 10^decimals` is the actual rate, where `decimals` comes
 * from the oracle contract's own `decimals()` (14, for Reflector's
 * fiat exchange rate oracle as of this writing) — not duplicated
 * into `OracleConfig`, since it's a property of the oracle, not of
 * this commitment, and callers can read it directly off the oracle
 * contract if they need it. Always 14 with a `secondary_oracle`.
 */
price: i128;
  /**
 * The ledger timestamp the oracle recorded this quote at — already
 * checked against `max_age_secs` by the time this is returned, but
 * surfaced anyway so a caller can display "as of" freshness.
 */
timestamp: u64;
}


/**
 * The panel's phases and ballots for the active dispute (#442).
 */
export interface PanelState {
  /**
 * Ballots in commit order, at most one per arbiter.
 */
ballots: Array<PanelBallot>;
  /**
 * Votes may be revealed while `commit_deadline < now <= reveal_deadline`.
 * Also identifies the dispute round inside the vote hash.
 */
commit_deadline: u64;
  /**
 * Votes may be committed while `commit_opens < now <= commit_deadline`.
 */
commit_opens: u64;
  /**
 * Last second a vote may be revealed.
 */
reveal_deadline: u64;
}

/**
 * PRD §4.9's transparency ladder (#378, `docs/transparency-ladder.md` §1):
 * how `settle` pays the members' part. Fixed at `initialize`, so a buyer
 * funds a deal knowing how its settlement will be distributed.
 */
export type PayoutRung = {tag: "Transparent", values: void} | {tag: "MemberClaims", values: void} | {tag: "DirectByDefault", values: void};


/**
 * What the cooperative can still be paid by this commitment (#433), for a
 * lender pricing that payment stream.
 * 
 * `min` and `max` cover payments **from now on** and are in the settlement
 * token's smallest unit. They are the extremes over every terminal status
 * still reachable at the current ledger time, so a commitment that has not
 * been delivered always has `min == 0`: a cancellation or a forfeiture
 * returns the escrow to the buyer. They say nothing about *when* a terminal
 * status is reached.
 * 
 * Computed from this contract's own storage alone. Tokens sent to the
 * contract outside its entry points are therefore not counted, although a
 * final sweep would pay them out.
 */
export interface Receivable {
  /**
 * The lender named by the receivable assignment on record (#432), if
 * any. The assignment may be capped below the remaining payments; see
 * `get_receivable` for the cap and what has been paid against it.
 */
assigned_to: Option<string>;
  /**
 * Why the payment is uncertain, in the order [`RiskReason`] declares.
 * When it is empty, `min == max`. A dispute flagged later can still end in
 * a split outside an earlier range; nothing before it can rule that out.
 */
at_risk_reasons: Array<RiskReason>;
  /**
 * The most the cooperative can still receive. `None` while an
 * unresolved FX rate decides the amount: the buyer's top-up has no
 * ceiling this contract knows before `resolve_fx_shortfall` runs.
 */
max: Option<i128>;
  /**
 * The least the cooperative can still receive.
 */
min: i128;
  /**
 * What the cooperative has already been paid.
 */
settled: i128;
}

/**
 * Why a [`Receivable`] is not yet a fixed amount, or not yet collectable.
 */
export type RiskReason = {tag: "Disputed", values: void} | {tag: "NotFunded", values: void} | {tag: "AdvanceUnresolved", values: void} | {tag: "RemainderUnfunded", values: void} | {tag: "DeliveryUnconfirmed", values: void} | {tag: "DeliveryOverdue", values: void} | {tag: "FxUnresolved", values: void} | {tag: "FxShortfallUnfunded", values: void};


/**
 * Yield accounting, kept strictly apart from principal (#429).
 */
export interface YieldState {
  /**
 * Running total of principal written off to pool insolvency.
 */
loss_realized: i128;
  /**
 * Payouts owed but not yet made, oldest first (#431).
 */
pending: Array<PendingWithdrawal>;
  /**
 * Principal currently supplied to the pool (cost basis, not market
 * value). Reduced as withdrawals return principal, and written down if
 * the pool turns out to be insolvent.
 */
principal_supplied: i128;
  /**
 * Running total of yield distributed (`YieldDistributed` events).
 */
yield_distributed: i128;
  /**
 * Yield withdrawn into the escrow but not yet distributed. Only ever
 * non-zero once every supplied unit of principal has come back.
 */
yield_held: i128;
}




/**
 * The optional depeg circuit breaker (#417, PRD §16.3 "Stablecoin depeg or
 * issuer failure"). Agreed once, in `Draft`, by `configure_depeg_breaker`
 * with buyer + cooperative consent, so both sides know the threshold, the
 * hold and the loss-allocation rule before any money is escrowed.
 * 
 * `settle` compares the settlement token's oracle price with `peg_price`.
 * Outside `depeg_threshold_bps` of it, settlement waits in a peg hold of at
 * most `max_hold_secs`; see `check_peg` for how a hold opens and closes.
 * No admin key exists: every exit is a fresh in-band quote (oracle-driven)
 * or the hold running out (time-driven).
 */
export interface DepegConfig {
  /**
 * The loss-allocation rule, applied only when a hold expires with the
 * token still off its peg: the share of the depeg, in basis points,
 * the buyer bears (`0..=10_000`). `0` leaves the cooperative's token
 * payment unchanged (it bears the depeg); `10_000` grosses the payment
 * up to its on-peg value, out of the buyer's refund. Symmetric: a token
 * trading above its peg scales the payment down by the same rule.
 */
buyer_loss_share_bps: u32;
  /**
 * Largest deviation from `peg_price`, in basis points of it, that still
 * counts as on-peg (`1..=10_000`).
 */
depeg_threshold_bps: u32;
  /**
 * Maximum age, in seconds, a quote may have and still be used. Must be
 * > 0.
 */
max_age_secs: u64;
  /**
 * How long, in seconds, a peg hold may last before settlement goes
 * ahead under the loss-allocation rule (`1..=MAX_PEG_HOLD_SECS`).
 */
max_hold_secs: u64;
  /**
 * The SEP-40 oracle quoting the settlement token.
 */
oracle_contract: string;
  /**
 * The price the token is meant to hold, in the oracle's raw units —
 * e.g. `10^14` for $1.00 on a 14-decimal oracle. Must be > 0.
 */
peg_price: i128;
  /**
 * Fiat/CEX feed for the settlement token, e.g. `Other(USDC)`. Leave
 * unset for a DEX quote.
 */
price_asset: Option<string>;
  /**
 * DEX feed, quoted as `Stellar(token_contract)`.
 */
stellar_asset: Option<string>;
}


/**
 * One leaf of the allocation root, with its proof, as `push_shares` takes it
 * (#378). The same four values `claim_share` takes as arguments.
 */
export interface MemberShare {
  /**
 * The member's salted hash.
 */
member_hash: Buffer;
  /**
 * The leaf's bottom-up sibling path.
 */
proof: Array<Buffer>;
  /**
 * The member's share, as committed in the leaf.
 */
share_bps: u32;
  /**
 * The wallet committed in the leaf.
 */
wallet: string;
}


/**
 * One arbiter's ballot for the active dispute (#442).
 */
export interface PanelBallot {
  /**
 * The arbiter that committed.
 */
arbiter: string;
  /**
 * The hash it committed to; see [`panel_commitment`].
 */
commitment: Buffer;
  /**
 * The vote once revealed, empty until then. (A list of at most one:
 * `Option` of a contract struct is not supported by `#[contracttype]`.)
 */
vote: Array<PanelVote>;
}


/**
 * A k-of-n arbiter panel with commit-reveal voting (#442). Agreed once, in
 * `Draft`, by buyer + cooperative via `configure_arbiter_panel`; mutually
 * exclusive with the single-arbiter configurations.
 */
export interface PanelConfig {
  /**
 * The panel: `1..=MAX_PANEL_ARBITERS` distinct addresses, none of them a
 * named party.
 */
arbiters: Array<string>;
  /**
 * Seconds the commit phase lasts after the negotiation window.
 */
commit_window_secs: u64;
  /**
 * Seconds after a dispute is flagged before votes may be committed.
 */
negotiation_window_secs: u64;
  /**
 * Seconds the reveal phase lasts after the commit phase.
 */
reveal_window_secs: u64;
  /**
 * Matching votes an outcome needs, in `1..=arbiters.len()`.
 */
threshold: u32;
}

/**
 * Which party a payout (or a queued pending withdrawal) is owed to.
 */
export type PayoutParty = {tag: "Buyer", values: void} | {tag: "Cooperative", values: void} | {tag: "Lender", values: void};


/**
 * One advance tranche's claim state. `deadline == 0` means not opened yet.
 */
export interface TrancheView {
  claimed: boolean;
  deadline: u64;
  expired: boolean;
}

/**
 * How already-claimed advances are treated when a commitment is mutually
 * cancelled via [`EscrowContract::cancel_with_unwind`] (PRD §7, #452).
 * 
 * Remaining unclaimed escrow still held by the contract always returns to the
 * buyer immediately; this schedule records the agreed disposition of advances
 * that already left escrow, with **no reputation penalty** to either party.
 */
export type UnwindTerms = {tag: "Forgiven", values: void} | {tag: "OffsetAgainstSuccessor", values: readonly [string]} | {tag: "RepaidByDate", values: readonly [u64]};


/**
 * The optional yield strategy for the idle deposit (#429), its distribution
 * policy (#430) and its pool-insolvency loss rule (#431). Set once, in
 * `Draft`, by `configure_yield` with buyer + cooperative consent; absent
 * means the escrow never supplies anything anywhere (Rung 1, unchanged).
 */
export interface YieldConfig {
  /**
 * Who absorbs a pool-insolvency loss (#431).
 */
loss_bearer: LossBearer;
  /**
 * The most of the deposit, in basis points (`1..=10_000`), that may be
 * supplied at once. The amount actually supplied at `lock` is the smaller
 * of this cap and the deposit minus tranche 1 (which stays liquid, since
 * it can be released immediately).
 */
max_utilisation_bps: u32;
  /**
 * The lending-pool (Blend adapter) contract the idle deposit is supplied to.
 */
pool: string;
  /**
 * Who receives the yield (#430).
 */
recipient: YieldRecipient;
}



/**
 * PRD §4.2 option (b)'s FX-resolution state. All fields are zero/false for a
 * commitment initialized without an `oracle_config`; `configured` tells the
 * two apart without a second storage read.
 */
export interface CommitmentFx {
  adjusted_total: i128;
  configured: boolean;
  quote_stale: boolean;
  resolved: boolean;
  shortfall_amount: i128;
  shortfall_deadline: u64;
  shortfall_funded: boolean;
}


/**
 * A member's Rung 3 push opt-in (#379): the wallet that proved it is live
 * and agreed to receive pushes, countersigned by the cooperative.
 * 
 * It never routes money. Where a share goes is fixed by the leaf in the
 * allocation root (`docs/transparency-ladder.md` §6); `push_shares` only
 * pushes to a leaf whose wallet is the bound one.
 */
export interface MemberWallet {
  /**
 * Ledger timestamp of the binding, which starts the re-binding cooldown.
 */
bound_at: u64;
  /**
 * The bound wallet: an account (`G...`) or a contract wallet (`C...`).
 */
wallet: string;
}


/**
 * Which Reflector oracle instance and asset `oracle_rate` and
 * `resolve_fx_shortfall` read from, how old a quote they'll accept, and
 * what the deal is actually worth in that currency. Exactly one asset
 * field selects the feed. A legacy map with only `price_asset` still
 * decodes as a symbol quote on Protocol 30.
 */
export interface OracleConfig {
  /**
 * The deal's true value in the selected asset, in the same "smallest
 * unit, 7 decimal places" convention `total_amount` already uses
 * for the settlement token (so e.g. 1 NGN == 10_000_000 units here,
 * matching how 1 XLM == 10_000_000 stroops) — **not** the same
 * number as `total_amount`, which is `denominated_amount`'s value
 * *at whatever rate happened to hold when the deal was funded*.
 * `resolve_fx_shortfall` reprices this at a fresh rate; the gap
 * between that and what's actually escrowed is PRD §4.2's FX risk,
 * make concrete. This field always uses the 7-decimal convention;
 * `resolve_fx_shortfall` converts the result to the settlement token's
 * own `decimals()` (which is not necessarily 7 — see #258) before
 * comparing it with the escrowed balance. See that function's doc
 * comment for the worked example.
 * 
 * **Not** the oracle's `decimals()` — that is a property of the
 * oracle, read live at settlement and assumed immutable (see
 * `docs/reflector-decimals-assumption.md`, issue #63); this field is
 * the deal's value in the s
 */
denominated_amount: i128;
  /**
 * Highest rate `resolve_fx_shortfall` will convert at — the FX
 * collar's cap (#421). Same units as `fx_floor`. A quote above the cap
 * is clamped down to it, which caps the buyer's top-up. `None` leaves
 * the rate unbounded above. Must be > 0 when set.
 */
fx_cap: Option<i128>;
  /**
 * Lowest rate `resolve_fx_shortfall` will convert at — the FX collar's
 * floor (#421, PRD §4.2). Same units as `OracleRate::price` (the
 * oracle's raw price, scaled by the oracle's own `decimals()`, or
 * 14 decimals with a `secondary_oracle`). A
 * quote below the floor is clamped up to it, which caps the
 * cooperative's downside. `None` leaves the rate unbounded below.
 * Must be > 0 when set, and no greater than `fx_cap`.
 */
fx_floor: Option<i128>;
  /**
 * Maximum age, in seconds, a quote may have and still be accepted —
 * PRD §16.3's oracle staleness bound.
 */
max_age_secs: u64;
  /**
 * Largest accepted gap, in bps of the lower price (`1..=10_000`).
 */
max_divergence_bps: Option<u32>;
  /**
 * The Reflector oracle contract to call — e.g. the testnet
 * "Fiat exchange rates" instance, `CCSSOHTBL3LEWUCBBEB5NJFC2OKFRC74OWEIJIZLRJBGAAU4VMU5NV4W`
 * (see `reflector.rs`).
 */
oracle_contract: string;
  /**
 * Fiat/CEX feed, e.g. `Other(EUR)`. Leave unset for a DEX quote.
 */
price_asset: Option<string>;
  /**
 * Optional second SEP-40 source for the same pair (#419).
 */
secondary_oracle: Option<string>;
  /**
 * Symbol at the second source, if not the primary's asset.
 */
secondary_price_asset: Option<string>;
  /**
 * Likewise, as a token contract address.
 */
secondary_stellar_asset: Option<string>;
  /**
 * DEX feed, quoted as `Stellar(token_contract)`.
 */
stellar_asset: Option<string>;
  /**
 * Average this many recent records (`2..=12`) by time (#420).
 */
twap_records: Option<u32>;
  /**
 * How far back the average reaches.
 */
twap_window_secs: Option<u64>;
}








/**
 * Pre-agreed arbitration parameters set once in `Draft` by buyer and
 * cooperative consent (#446).
 */
export interface ArbiterConfig {
  /**
 * Designated arbiter address authorized to accept and rule on a dispute.
 */
arbiter: string;
  /**
 * No-show bond posted by the arbiter upon calling `accept_arbitration`.
 * Must be in `0..=MAX_TOTAL_AMOUNT`.
 */
bond_amount: i128;
  /**
 * Buyer's share of `fee_amount`, in basis points (`0..=10_000`).
 * Buyer pays `fee_amount * buyer_fee_bps / 10_000`; cooperative pays
 * `fee_amount - buyer_fee` so both shares sum to `fee_amount` exactly.
 */
buyer_fee_bps: u32;
  /**
 * Total arbitration fee in the settlement token's smallest unit.
 * Must be in `0..=MAX_TOTAL_AMOUNT`.
 */
fee_amount: i128;
  /**
 * Duration (in seconds) after acceptance within which the arbiter must
 * issue a ruling before `forfeit_arbiter_bond` becomes callable. Must be > 0.
 */
ruling_window_secs: u64;
}

/**
 * Categorized reason code for flagging a dispute (#449).
 * 
 * Each valid reason maps to an explicit allowlist of [`RulingOutcome`]s
 * enforced on-chain by `arbiter_rule`. [`Self::Grade`] is deliberately
 * rejected at flag time with [`Error::GradeDisputeUseOperatorAppeals`] so
 * callers are pointed directly to the warehouse operator's grading appeals
 * process (`docs/dispute-scope.md`).
 */
export type DisputeReason = {tag: "NonDelivery", values: void} | {tag: "Quantity", values: void} | {tag: "CounterpartyConduct", values: void} | {tag: "Payment", values: void} | {tag: "Other", values: void} | {tag: "Grade", values: void};

/**
 * Binding resolution outcome an arbiter (`arbiter_rule`) or an arbiter panel
 * (`tally_panel`) may order once the negotiation window has strictly passed
 * (#444, #449, #442).
 */
export type RulingOutcome = {tag: "Resume", values: void} | {tag: "CancelAndRefund", values: void} | {tag: "ForfeitToBuyer", values: void} | {tag: "DefaultToCooperative", values: void} | {tag: "SplitFunds", values: void} | {tag: "SettleAsAttested", values: void};



/**
 * The timestamp, if any, that bounds a callable action. The variant says
 * which side of the boundary the action lives on, so a client can tell
 * "claim closes at T" from "expiry opens just after T" without knowing
 * each function's guard by heart.
 */
export type ActionDeadline = {tag: "None", values: void} | {tag: "Inclusive", values: readonly [u64]} | {tag: "Exclusive", values: readonly [u64]};


/**
 * Commitment metadata set once at `initialize` and never changed:
 * what the deal is about (crop, region, season) and the hash of the
 * signed off-chain agreement the on-chain terms must match (#456).
 */
export interface CommitmentMeta {
  /**
 * SHA-256 of the signed legal agreement, so either party can prove the
 * paper document matches the on-chain terms.
 */
agreement_hash: Buffer;
  crop: string;
  region: string;
  season: u32;
}


/**
 * A stable, versioned read model for a commitment (#256).
 * 
 * [`Commitment`] is the storage struct: every field exists because some guard
 * or payout needs it on chain, and its shape is free to change for storage
 * reasons. Off-chain clients read this view instead, so a storage-layout
 * change does not rewrite their ABI.
 * 
 * **Stability promise.** Fields are only added, or their meaning changed, in
 * a release that increments [`COMMITMENT_VIEW_SCHEMA_VERSION`]; readers
 * should refuse a `schema_version` newer than they understand and may assume
 * that a `schema_version` they do understand keeps the same field meanings.
 * The storage struct can change without a version bump — only this view's
 * shape is contractual.
 * 
 * The grouping is semantic, not storage order: `parties` (who), `terms`
 * (agreed before funding), `tranches` (advance claim state), `funding`
 * (two-phase payment), `delivery` (the operator's attestation), `fx` (oracle
 * conversion), and `dispute` (the bounded freeze). `status`, `created_at`
 * and `meta` stay top-level because 
 */
export interface CommitmentView {
  created_at: u64;
  delivery: CommitmentDelivery;
  dispute: CommitmentDispute;
  funding: CommitmentFunding;
  fx: CommitmentFx;
  meta: CommitmentMeta;
  parties: CommitmentParties;
  schema_version: u32;
  status: Status;
  terms: CommitmentTerms;
  tranches: CommitmentTranches;
}


/**
 * Active dispute metadata persisted while `status == Status::Disputed`
 * (#444, #449). Cleared whenever the dispute ends.
 */
export interface DisputeContext {
  /**
 * `true` once `escalate_dispute` has recorded escalation for the active
 * dispute window.
 */
escalated: boolean;
  /**
 * Ledger timestamp after which arbiter escalation opens
 * (`now > escalation_deadline`), or `0` if no arbiter was configured.
 */
escalation_deadline: u64;
  /**
 * Categorized reason the active dispute was flagged under.
 */
reason: DisputeReason;
}

/**
 * How a dispute ended (#208, #443, #446).
 */
export type DisputeOutcome = {tag: "Resolved", values: void} | {tag: "Expired", values: void} | {tag: "Split", values: void} | {tag: "Arbitrated", values: void};

/**
 * Who receives the yield the escrowed deposit earns in the lending pool
 * (#430). Agreed once, in `Draft`, as part of `YieldConfig`.
 */
export type YieldRecipient = {tag: "Buyer", values: void} | {tag: "Cooperative", values: void} | {tag: "Split", values: readonly [u32]};





/**
 * The deal's agreed terms and windows, fixed at `initialize`.
 * 
 * **The one definition of "the terms" (#270).** `initialize` takes this
 * struct instead of a run of eight positional arguments, and
 * `get_commitment_view` returns the same struct as `terms` — so the
 * generated bindings, the read model, and `docs/0002-interface-spec.md`
 * all name the same fields. That is the whole point: `advance1_bps` and
 * `advance2_bps` are adjacent `u32`s, and `claim_window_secs`,
 * `remainder_window_secs` and `delivery_window_secs` are adjacent `u64`s,
 * so a positional swap type-checked and silently produced a different
 * deal. A named field cannot be swapped silently, and generated clients
 * carry the names through.
 * 
 * `delivery_window_secs` is the *window length*, not the absolute
 * deadline: `initialize` computes `delivery_deadline = created_at +
 * delivery_window_secs` once and stores that absolute value in
 * [`Commitment`]. The view reconstructs the window as
 * `delivery_deadline - created_at`, which is exactly the value passed
 * here, so the read 
 */
export interface CommitmentTerms {
  /**
 * Basis points of `total_amount` released at lock-in.
 */
advance1_bps: u32;
  /**
 * Basis points released at the mid-season checkpoint.
 */
advance2_bps: u32;
  /**
 * Caller bounty in basis points paid out of swept balances on
 * permissionless terminal expiry calls (#453). `0` disables bounties;
 * must be `<= MAX_CALLER_BOUNTY_BPS`.
 */
caller_bounty_bps: u32;
  /**
 * How long the cooperative has to claim an advance once it opens.
 */
claim_window_secs: u64;
  /**
 * The quantity the buyer is contracting for, in caller-defined units.
 */
contracted_quantity: u32;
  /**
 * The cooperative's agreed service margin in Rung 3, in basis points of
 * the settlement payment (#378). `0..=10_000`; must be `0` in Rungs 1
 * and 2, where the cooperative keeps the unallocated share instead.
 */
coop_margin_bps: u32;
  /**
 * How long after `created_at` the cooperative has to reach
 * `Delivered`.
 */
delivery_window_secs: u64;
  /**
 * Optional lifetime (in seconds) for an unlocked `Draft` commitment
 * (#454). `0` disables draft expiry.
 */
draft_expiry_secs: u64;
  /**
 * Minimum guaranteed payout per delivered unit in the settlement token's
 * smallest units, regardless of attested grade (#451). `0` disables the
 * floor price. Must be in `0..=total_amount`.
 */
floor_price_per_unit: i128;
  /**
 * Pre-agreed grade -> price multiplier table, in basis points (10_000
 * = full price).
 */
grade_price_bps: Array<u32>;
  /**
 * Which rung of the transparency ladder settlement follows (#378,
 * `docs/transparency-ladder.md` §1). Fixed at `initialize`.
 */
payout_rung: PayoutRung;
  /**
 * How long the buyer has to fund the remainder once
 * `ready_for_delivery` opens the window.
 */
remainder_window_secs: u64;
  total_amount: i128;
  /**
 * Minimum time between two bindings of the same member's wallet (#379).
 * `0` allows re-binding at any time, still only with both signatures.
 */
wallet_rebind_cooldown_secs: u64;
}


/**
 * One on-chain anchored dispute evidence digest (#445).
 * 
 * Only the 32-byte digest (e.g. SHA-256 of an off-chain evidence bundle) is
 * stored on chain; raw documents stay off-chain so PII remains erasable per
 * NDPA without touching immutable ledger history.
 */
export interface DisputeEvidence {
  /**
 * Fixed 32-byte digest anchoring the off-chain evidence artifact.
 */
evidence_hash: Buffer;
  /**
 * Ledger timestamp when the digest was anchored.
 */
submitted_at: u64;
  /**
 * Named party (`buyer`, `cooperative`, or `warehouse_operator`) that
 * anchored this digest.
 */
submitter: string;
}







/**
 * One farmer member's recorded share of a commitment, captured by
 * `set_allocation`. `member_hash` is a per-member salted hash — never a
 * bare phone number or other PII — computed off-chain (API) as
 * `HMAC-SHA256(salt, phone_number)` with a fresh random salt per
 * member. The salt and the phone-number mapping live only in the API's
 * Postgres, which is what makes this genuinely erasable per NDPA s.34:
 * delete the off-chain row and this hash becomes permanently
 * unlinkable to a real person, since the salt is gone and brute-
 * forcing a random salt is infeasible regardless of how small the
 * phone-number keyspace is.
 */
export interface AllocationMember {
  /**
 * Off-chain farmer identity, stored as `HMAC-SHA256(salt,
 * phone_number)` — never bare PII. The random salt and plaintext map
 * live only in the API's Postgres; deleting that row makes this hash
 * permanently unlinkable to a real person (NDPA s.34 erasability).
 */
member_hash: Buffer;
  /**
 * Basis points of the commitment's total payout this member is
 * entitled to, off-chain. Record-only in v1 — see `set_allocation`'s
 * doc comment for why `settle` doesn't pro-rate against this.
 */
share_bps: u32;
}

/**
 * Lifecycle phase of an arbitration case inside `Status::Disputed` (#446).
 */
export type ArbitrationPhase = {tag: "None", values: void} | {tag: "Funding", values: void} | {tag: "FeeFunded", values: void} | {tag: "Accepted", values: void};


/**
 * Active arbitration accounting for the current dispute (#446).
 * 
 * Tracks every arbitration stroop separately from the underlying deal escrow
 * so arbitration fees and the arbiter's bond can never leak into escrow
 * sweeps or split calculations.
 */
export interface ArbitrationState {
  /**
 * Exact no-show bond currently escrowed by the arbiter.
 */
bond_held: i128;
  /**
 * `true` once the buyer's share of `fee_amount` has been satisfied.
 */
buyer_fee_funded: boolean;
  /**
 * Exact token amount funded by the buyer toward the arbiter fee.
 */
buyer_fee_paid: i128;
  /**
 * `true` once the cooperative's share of `fee_amount` has been satisfied.
 */
cooperative_fee_funded: boolean;
  /**
 * Exact token amount funded by the cooperative toward the arbiter fee.
 */
cooperative_fee_paid: i128;
  /**
 * Current phase of arbitration.
 */
phase: ArbitrationPhase;
  /**
 * Ledger timestamp by which the arbiter must issue a ruling (0 unless
 * `phase == ArbitrationPhase::Accepted`).
 */
ruling_deadline: u64;
}


/**
 * Arbiter escalation configuration for a commitment (#444).
 * 
 * Configured once by mutual buyer + cooperative consent via
 * `configure_arbiter`. The arbiter gains authority to rule on an active
 * dispute only strictly after `negotiation_window_secs` has elapsed from
 * `flag_dispute` / `flag_dispute_with_reason` (`now > escalation_deadline`).
 */
export interface EscalationConfig {
  /**
 * Address authorized to issue a binding ruling via `arbiter_rule` once
 * the negotiation window has strictly passed.
 */
arbiter: string;
  /**
 * Duration, in seconds, after a dispute is flagged during which only the
 * named parties may resolve via `resolve_dispute` and arbiter calls are
 * rejected (`now <= escalation_deadline`). Must be `> 0`.
 */
negotiation_window_secs: u64;
}


/**
 * Read-model shape for one extra tranche: its bps plus the same claim state
 * the fixed tranches expose.
 */
export interface ExtraTrancheView {
  bps: u32;
  claimed: boolean;
  deadline: u64;
  expired: boolean;
}


/**
 * Optional index-linked price adjustment (#455, PRD §4.4). When set,
 * `lock` snapshots the current index value as the base, and `settle`
 * adjusts the contract total by the index's move since then — limited
 * to `participation_bps` of the move and clamped to ±`band_bps`. A stale
 * or missing quote at either point falls back to the fixed price.
 */
export interface PriceIndexConfig {
  /**
 * Maximum absolute adjustment, in bps of the contract total. Must be
 * <= 10_000.
 */
band_bps: u32;
  /**
 * Maximum age, in seconds, a quote may have and still be used. Must
 * be > 0.
 */
max_age_secs: u64;
  /**
 * SEP-40 oracle contract to read the index from.
 */
oracle_contract: string;
  /**
 * Share of the index move passed through to the contract total, in
 * basis points (10_000 = full pass-through, 0 = no adjustment).
 */
participation_bps: u32;
  /**
 * Index symbol to quote via `ReflectorAsset::Other`.
 */
price_asset: string;
}












/**
 * Dispute freeze state; `pre_status` is `Draft` when not disputed.
 */
export interface CommitmentDispute {
  deadline: u64;
  pre_status: Status;
}


/**
 * Two-phase funding state: the deposit is escrowed by `lock`, the remainder
 * by `fund_remainder` once `ready_for_delivery` opens its window, and any
 * floor-price top-up by `fund_floor_topup`.
 */
export interface CommitmentFunding {
  /**
 * Additional floor-price top-up owed by the buyer (`0` when none is owed).
 */
floor_topup_amount: i128;
  /**
 * Inclusive deadline for funding the floor-price top-up (`0` when none).
 */
floor_topup_deadline: u64;
  /**
 * `true` once the floor-price top-up has been funded.
 */
floor_topup_funded: boolean;
  remainder_deadline: u64;
  remainder_funded: boolean;
}


/**
 * The three named parties plus the settlement token.
 */
export interface CommitmentParties {
  buyer: string;
  cooperative: string;
  token: string;
  warehouse_operator: string;
}


/**
 * One member's entitlement, computed live from the commitment's state by
 * `get_member_entitlement` (#385).
 * 
 * Every figure is this member's share of what the cooperative's side is
 * paid, by the same arithmetic the contract pays members with
 * (`docs/transparency-ladder.md` §7): `member_share` of the members' part
 * of each payment. At Rung 1 nothing is paid on chain, so the figures are
 * what the cooperative owes the member off chain and `claimed` stays 0.
 */
export interface MemberEntitlement {
  /**
 * The member's share of the advance tranches the cooperative has
 * claimed so far.
 */
advance_received: i128;
  /**
 * What the contract has already paid this member: their claims and
 * pushes (Rungs 2 and 3). Always 0 at Rung 1.
 */
claimed: i128;
  /**
 * How the commitment pays members (#378).
 */
payout_rung: PayoutRung;
  /**
 * The most, or `None` while an unresolved FX rate decides it (the
 * same cases where `get_receivable_view` has no `max`).
 */
projected_settlement_max: Option<i128>;
  /**
 * The least the member is still projected to be owed on top of
 * `advance_received`: their share of the settlement, plus any advance
 * not yet claimed. Exact once delivery is attested and every tranche is
 * resolved, and after the commitment ends.
 */
projected_settlement_min: i128;
  /**
 * The member's share, as recorded by `set_allocation`.
 */
share_bps: u32;
}


/**
 * A payout the escrow owes but could not make because the lending pool
 * could not return the funds in time (#431). Recorded instead of failing the
 * transaction; paid, oldest first, by the next call that moves money or by
 * the permissionless `retry_withdrawal`.
 */
export interface PendingWithdrawal {
  /**
 * Amount still owed, in the settlement token's smallest unit.
 */
amount: i128;
  /**
 * Which side of the deal is owed.
 */
party: PayoutParty;
  /**
 * The `Payout` reason of the call that recorded it (e.g. `coop_pay`).
 */
reason: string;
  /**
 * The address the payout goes to.
 */
to: string;
}












/**
 * The warehouse operator's delivery attestation, consumed by `settle`.
 */
export interface CommitmentDelivery {
  delivered_quantity: u32;
  grade_index: u32;
  settlement_bps: u32;
}


export interface CommitmentTranches {
  advance1: TrancheView;
  advance2: TrancheView;
  /**
 * Additional consented tranches, in the order they were added by
 * `add_tranche` (tranche numbers 3, 4, ...).
 */
extra: Array<ExtraTrancheView>;
}















/**
 * The cooperative's commitment to its member wallet list (Rung 2, #388 §5).
 * 
 * Set once in `Draft` and immutable after: a root the buyer did not agree to
 * is a root the cooperative could repoint to its own wallets.
 */
export interface AllocationCommitment {
  /**
 * How many leaves the tree has. Recorded so an auditor can tell a
 * complete list from a truncated one.
 */
member_count: u32;
  /**
 * Merkle root over the sorted member leaves.
 */
root: Buffer;
  /**
 * Sum of the allocation's `share_bps`, copied from the recorded
 * allocation so `settle` need not re-read the member list.
 */
total_share_bps: u32;
}


/**
 * The cooperative's settlement payout, assigned to a lender (#432) —
 * receivable financing. At every terminal payout to the cooperative the
 * lender is paid first, up to `amount_cap` in total; the rest goes to the
 * cooperative.
 */
export interface ReceivableAssignment {
  /**
 * The most the lender can receive, in total, in the settlement token's
 * smallest unit (`1..=MAX_TOTAL_AMOUNT`).
 */
amount_cap: i128;
  /**
 * The lender the cooperative's payout is assigned to.
 */
lender: string;
  /**
 * How much of `amount_cap` has been allocated to the lender so far
 * (paid, or queued as a pending withdrawal).
 */
paid: i128;
}





export interface Client {
  /**
   * Construct and simulate a lock transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Draft -> Locked. Pulls the buyer's **deposit** into the contract —
   * `advance1_bps + advance2_bps` of `total_amount`, not the full
   * amount. See module docs for why this changed from earlier versions
   * of this contract, which escrowed everything here.
   * 
   * Requires buyer auth.
   * 
   * **Refused once `delivery_deadline` has strictly passed (#277)**: the
   * delivery window counts from `initialize`, not from this call (see
   * `Commitment::delivery_deadline` for why), so locking after it would
   * buy the buyer a same-second `reclaim_on_nondelivery` and a free
   * `Forfeited` against a cooperative that never had time to deliver.
   * The deadline second itself is still in time — `now > delivery_deadline`
   * is the only rejection (`RemainderWindowPassed`/`ClaimWindowPassed`
   * use the same inclusive cut-off), so
   * `lock_exactly_at_the_delivery_deadline_still_succeeds` pins the
   * boundary from both sides. Rejecting here is the guard half of the
   * fix; the alternative considered and not taken was re-anchoring
   * `delivery_deadline` to `max(delivery_deadline, loc
   */
  lock: (options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a cancel transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Mutual cancellation — PRD §7: "Defined unwind: advance settled per
   * agreed schedule, remaining escrow returned, no penalty, logged."
   * Allowed from any pre-delivery state (`Draft` through
   * `ReadyForDelivery`). Not from `Delivered` onward — at that point
   * `settle` is the correct path, an unwind doesn't apply anymore.
   * 
   * Requires **both** the buyer's and the cooperative's auth in the same
   * call, since this is mutual, not unilateral — unlike `reclaim_*`,
   * which is the buyer's unilateral right once a claim window lapses on
   * its own.
   * 
   * "Advance settled per agreed schedule, no penalty": whatever's
   * already been claimed stays with the cooperative — this doesn't claw
   * anything back. "Remaining escrow returned": whatever's still in the
   * contract (zero, if nothing was ever locked) goes back to the buyer,
   * via the same balance-based transfer `settle` uses, so it's correct
   * regardless of claim/reclaim history or how much of the deposit vs.
   * remainder had been funded. "Logged": the state transition and the
   * transfer both land on t
   */
  cancel: (options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a settle transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Delivered -> Settled. Splits the contract's remaining token balance
   * (the funded remainder — advances already left the contract via
   * `claim_tranche`/`reclaim_tranche` by this point) between the
   * cooperative and a shortfall refund to the buyer, per
   * `confirm_delivery`'s `settlement_bps`.
   * 
   * "Advance not clawed back" (PRD §7, partial delivery): whatever the
   * cooperative already claimed via `claim_advance_1`/`claim_advance_2`
   * stays theirs regardless of the final `settlement_bps` — this only
   * adjusts the *remainder* payment. `adjusted_total = total_amount *
   * settlement_bps / 10_000` is the full contract value the delivery
   * actually earned; subtracting what the cooperative already claimed
   * gives what's still owed to them from the remainder (floored at
   * zero, since claimed advances are never clawed back even if a severe
   * shortfall means they technically over-earned already). Whatever of
   * the remainder balance isn't owed goes back to the buyer as a
   * shortfall refund.
   * 
   * **Requires both advance tranches already resolved** (each 
   */
  settle: (options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a check_peg transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Reads the settlement token's price and opens or closes the peg hold
   * (#417). Permissionless — no auth required: it records an oracle fact
   * and moves nothing, the same reasoning as `refresh_fx_quote_status`.
   * 
   * - No hold yet, token off its peg — or the oracle cannot be read at
   * all — opens the hold until `now + max_hold_secs` (`PegHoldEntered`).
   * An unreadable oracle opens one too, so a dead feed delays
   * settlement by at most the hold rather than forever.
   * - Hold open, fresh quote back inside the band: closes it
   * (`PegHoldRecovered`) — the oracle-driven exit.
   * - Hold open, still off its peg: records the latest price for the
   * loss-allocation rule. The expiry never moves.
   * - Anything else changes nothing. A commitment gets one hold only, so
   * the total delay a depeg can add to settlement is `max_hold_secs`.
   * 
   * The hold is a record beside the status, not a `Status` variant, for
   * the reason `refresh_fx_quote_status` gives: it gates one step of
   * settlement, and the commitment is still `Delivered` throughout.
   */
  check_peg: (options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a get_cover transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * No auth required — read-only view: the attached parametric cover, if any.
   */
  get_cover: (options?: MethodOptions) => Promise<AssembledTransaction<Option<string>>>

  /**
   * Construct and simulate a set_cover transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Attaches a parametric cover to this commitment, replaces it, or
   * detaches it with `None` (#435).
   * 
   * **Auth**: buyer and cooperative, deduplicated.
   * **Precondition**: commitment must be in `Draft`.
   * **State changes**: records the address. Emits [`CoverSet`]. No funds move.
   * 
   * # Errors
   * 
   * - [`Error::NotInitialized`] — `initialize` has not run yet.
   * - [`Error::InvalidState`] — commitment is not in `Draft`.
   */
  set_cover: ({cover}: {cover: Option<string>}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a get_status transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * No auth required — read-only view, callable by anyone.
   */
  get_status: (options?: MethodOptions) => Promise<AssembledTransaction<Result<Status>>>

  /**
   * Construct and simulate a initialize transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Creates the commitment in `Draft`. No funds move yet.
   * 
   * Requires the buyer's auth because they're the one committing to a
   * future deposit — the cooperative and warehouse operator don't need
   * to co-sign contract creation itself, only the state transitions
   * that matter to them (`mark_checkpoint`, `confirm_delivery`).
   * 
   * The three party addresses are *not* required to be distinct, on
   * purpose. Role separation is enforced where it matters — at each
   * state transition, by that role's own `require_auth()` — rather than
   * by a distinctness check here. Collapsing buyer, cooperative and
   * warehouse onto one principal is a legitimate deployment choice (a
   * cooperative that also runs the warehouse, or a minimal single-signer
   * validation deployment); `initialize` records the parties it is handed
   * and does not second-guess them. The consequence is accepted, not
   * hidden: with one principal in all three roles every multi-party
   * consent gate reduces to that single signer. See the tests
   * `initialize_allows_buyer_cooperative_and_warehouse_t
   */
  initialize: ({buyer, cooperative, warehouse_operator, token, terms, meta, oracle_config, price_index_config}: {buyer: string, cooperative: string, warehouse_operator: string, token: string, terms: CommitmentTerms, meta: CommitmentMeta, oracle_config: Option<OracleConfig>, price_index_config: Option<PriceIndexConfig>}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a add_tranche transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Adds a consented mid-season advance tranche and funds it in the same
   * call (#440). The buyer and the cooperative must both authorize the
   * addition; the buyer's tokens move into escrow immediately and the new
   * tranche's claim window opens for `claim_window_secs` starting now.
   * 
   * **Auth**: `require_once_each` of buyer + cooperative — both parties
   * must consent to the extra advance and the buyer pays for it.
   * **Precondition**: commitment is active with funds at stake and not yet
   * delivered (`Locked` through `ReadyForDelivery`), and fewer than
   * [`MAX_TRANCHES`] tranches exist.
   * **State changes**: appends a tranche at index `3, 4, ...`, records
   * its deadline as `now + claim_window_secs`, transfers
   * `bps * total_amount / 10_000` from the buyer to the contract, and
   * leaves `status` unchanged. Returns the new 1-based tranche index.
   * 
   * # Errors
   * 
   * - [`Error::NotInitialized`] — `initialize` has not run yet.
   * - [`Error::InvalidState`] — status is not `Locked` through `ReadyForDelivery`.
   * - [`Error::TrancheCapReached`] — the commit
   */
  add_tranche: ({bps, claim_window_secs}: {bps: u32, claim_window_secs: u64}, options?: MethodOptions) => Promise<AssembledTransaction<Result<u32>>>

  /**
   * Construct and simulate a claim_share transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Claim one member's share of the member pool (Rung 2).
   * 
   * `proof` is the bottom-up sibling path for this member's leaf. The
   * contract rebuilds the leaf from the arguments, recomputes the root and
   * refuses anything that does not match the committed one — so the claim
   * is checkable by anyone against the cooperative's published list, and a
   * member cannot claim more than the share the buyer agreed to.
   * 
   * The pool is funded by every advance the cooperative claims as well as
   * by `settle` (#384). Before the commitment ends a member may claim
   * their share of the advances funded so far, and claim again later for
   * what has been added since; each claim pays the member's share of
   * everything funded, less what they have already been paid. Once the
   * commitment has ended (normally `Settled`), the next claim is the
   * member's last: it pays the rest and marks them claimed.
   * 
   * Auth: `wallet`, the address in the leaf. A correct proof signed by
   * anyone else is refused: the wallet is part of what the root commits to.
   * 
   * Returns the amount transferr
   */
  claim_share: ({member_hash, share_bps, wallet, proof}: {member_hash: Buffer, share_bps: u32, wallet: string, proof: Array<Buffer>}, options?: MethodOptions) => Promise<AssembledTransaction<Result<i128>>>

  /**
   * Construct and simulate a has_claimed transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Whether this member has already claimed.
   * 
   * No auth required — read-only view.
   */
  has_claimed: ({member_hash}: {member_hash: Buffer}, options?: MethodOptions) => Promise<AssembledTransaction<boolean>>

  /**
   * Construct and simulate a oracle_rate transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Reads the current rate for this commitment's configured oracle
   * asset, enforcing the staleness bound. A pure read against
   * Reflector's own stored history, not a state transition — callable
   * in any status, including after `Settled`.
   * 
   * No auth required — permissionless read.
   */
  oracle_rate: (options?: MethodOptions) => Promise<AssembledTransaction<Result<OracleRate>>>

  /**
   * Construct and simulate a push_shares transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Permissionless — Rung 3's push crank (#378, `docs/transparency-ladder.md`
   * §3): pays a page of members their shares without them having to claim.
   * 
   * Each entry is a leaf of the allocation root with its proof — the same
   * values `claim_share` takes — so the caller chooses who is paid next
   * but never where to or how much: the destination and the share are the
   * ones the root commits to. An entry is paid when its proof checks, the
   * member has not been paid yet, and either
   * - its wallet is the one the member bound with `bind_member_wallet`
   * (`SharePushed`), or
   * - its wallet is the cooperative's own address — the cooperative
   * committed itself as the wallet of a member who has none, so the share
   * falls back to it (`ShareToCooperative`).
   * 
   * Any other entry is skipped, not failed, and stays claimable with
   * `claim_share`: a push that cannot reach one member must not block the
   * page, and a transfer that fails (a missing trustline) is skipped the
   * same way. `Settled`, Rung 3 and an open claim window only; at most
   * `MAX_PUSH_SHARES
   */
  push_shares: ({entries}: {entries: Array<MemberShare>}, options?: MethodOptions) => Promise<AssembledTransaction<Result<u32>>>

  /**
   * Construct and simulate a quote_share transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * What this member's share of the funded pool comes to, without claiming
   * it (`docs/transparency-ladder.md` §7).
   * 
   * Returns 0 when no pool is funded. Note this is the share of everything
   * funded so far (advances and settlement, #384), so it does not change
   * as others claim; it does not subtract what this member has already
   * been paid. `get_member_entitlement` does.
   * 
   * No auth required — read-only view.
   */
  quote_share: ({share_bps}: {share_bps: u32}, options?: MethodOptions) => Promise<AssembledTransaction<Result<i128>>>

  /**
   * Construct and simulate a tally_panel transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Counts the revealed votes and applies the panel's ruling (#442).
   * 
   * Callable after `reveal_deadline`, or as soon as the commit window is
   * over and every committed vote is revealed. An outcome wins with at
   * least `threshold` matching votes and strictly more than any other.
   * Without a winner nothing changes: the timeout
   * ([`Self::expire_dispute_window`]) ends the dispute as if there were no
   * panel. With one, the timeout is refused until this call has run.
   * 
   * **Auth**: permissionless — no auth required: the result is fixed by the
   * revealed votes, whoever submits it.
   * 
   * # Errors
   * 
   * - [`Error::NotInitialized`] — `initialize` has not run yet.
   * - [`Error::InvalidState`] — commitment is not in `Disputed`.
   * - [`Error::ArbiterNotConfigured`] — no panel is configured.
   * - [`Error::PanelVotingOpen`] — a vote can still be cast or revealed.
   * - [`Error::PanelNoRuling`] — no outcome won, or the winning
   * `SettleAsAttested` cannot be applied because `settle` would be refused.
   */
  tally_panel: (options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a add_evidence transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Anchors an additional 32-byte evidence digest on chain while the
   * commitment is in `Status::Disputed` (#445).
   * 
   * Only the 32-byte hash (e.g. SHA-256 of an off-chain evidence bundle) is
   * recorded on chain; raw documents stay off-chain so PII remains erasable
   * under NDPA. Total anchored digests across the commitment are capped at
   * `MAX_DISPUTE_EVIDENCE`.
   * 
   * **Auth**: any one named party (`caller.require_auth()`; `caller` must
   * equal `buyer`, `cooperative`, or `warehouse_operator`).
   * **Precondition**: commitment must be in `Disputed`, `caller` must be a
   * named party, and fewer than `MAX_DISPUTE_EVIDENCE` digests anchored.
   * 
   * # Errors
   * 
   * - [`Error::NotInitialized`] — `initialize` has not run yet.
   * - [`Error::InvalidState`] — commitment is not in `Disputed`.
   * - [`Error::NotAParty`] — `caller` is not the buyer, cooperative, or warehouse operator.
   * - [`Error::EvidenceCapReached`] — `MAX_DISPUTE_EVIDENCE` digests have already been anchored.
   */
  add_evidence: ({caller, evidence_hash}: {caller: string, evidence_hash: Buffer}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a arbiter_rule transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Issues a binding arbiter ruling on an active dispute once the
   * negotiation window has strictly passed (`now > escalation_deadline`)
   * (#444, #449).
   * 
   * Enforces the per-reason allowed outcome matrix
   * ([`DisputeReason::allows_outcome`]) and conserves escrowed funds strictly
   * within the named parties (`buyer` and `cooperative`):
   * - `Resume`: restores `dispute_pre_status`, transfers 0 tokens.
   * - `CancelAndRefund`: transitions to `Cancelled`, refunds full escrow
   * balance to `buyer`.
   * - `ForfeitToBuyer`: transitions to `Forfeited`, refunds full escrow
   * balance to `buyer`.
   * - `DefaultToCooperative`: transitions to `Defaulted`, sweeps full escrow
   * balance to `cooperative`.
   * - `SplitFunds`: transitions to `Settled`, transfers `coop_bps / 10_000`
   * of the current escrow balance to `cooperative` and the remainder to
   * `buyer` (`coop_amount + buyer_amount == balance`).
   * - `SettleAsAttested`: transitions to `Settled`, paying exactly what
   * `settle` would pay on the operator's attestation (#441).
   * 
   * The escrow balance is the deal's principal only
   */
  arbiter_rule: ({outcome, coop_bps}: {outcome: RulingOutcome, coop_bps: u32}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a expire_draft transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Draft -> Cancelled. Permissionless expiry path that closes an unlocked
   * `Draft` commitment strictly after `draft_deadline` (#454).
   * 
   * No auth required — permissionless: no funds were ever escrowed in
   * `Draft`, and the outcome depends solely on whether `draft_deadline` has
   * strictly passed (`now > draft_deadline`). At `now == draft_deadline`,
   * this refuses with `DraftNotExpired` while `lock` remains legal.
   * 
   * If the cooperative previously recorded a pre-lock allocation ledger via
   * `set_allocation`, this removes `DataKey::Allocation` from persistent
   * storage so no abandoned allocation reservation lingers on-chain.
   * Emits `StatusChanged` (`Draft -> Cancelled`) and `DraftExpired`.
   * 
   * # Errors
   * 
   * - [`Error::NotInitialized`] — `initialize` has not run yet.
   * - [`Error::InvalidState`] — commitment is not in `Draft`.
   * - [`Error::DraftExpiryNotSet`] — initialized with `draft_expiry_secs == 0`.
   * - [`Error::DraftNotExpired`] — `now <= draft_deadline`.
   */
  expire_draft: (options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a flag_dispute transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Dispute flagging (PRD's must-have "dispute flagging with defined
   * escalation"). Any **one** of the three named parties — `flagger`
   * must equal `buyer`, `cooperative`, or `warehouse_operator` — can
   * freeze the commitment by moving it to `Status::Disputed`, which
   * blocks every other state-changing call by construction: every one
   * of them matches a specific required status (or set of statuses)
   * and `Disputed` is never among them.
   * 
   * This contract still doesn't arbitrate *what* the dispute is about
   * — see the module doc's explanation of why that's a deliberate
   * non-goal, not an oversight. What this buys is the "flagging" half
   * only: a unilateral pause, so a contested situation doesn't let
   * some other deadline-triggered function (e.g. `settle`,
   * `expire_remainder_window`) run to a conclusion while it's being
   * sorted out off-chain. Reachable from any state with funds already
   * at stake or a claim outstanding (`Locked` through `Delivered`) —
   * not `Draft` (nothing escrowed yet to freeze) and not any terminal
   * status or `Disput
   */
  flag_dispute: ({flagger, reason_code, evidence_hash}: {flagger: string, reason_code: Option<u32>, evidence_hash: Option<Buffer>}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a get_metadata transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * The commitment's immutable metadata (crop, region, season, agreement
   * hash), set at `initialize` (#456).
   * 
   * No auth required — read-only view, callable by anyone.
   */
  get_metadata: (options?: MethodOptions) => Promise<AssembledTransaction<Result<CommitmentMeta>>>

  /**
   * Construct and simulate a get_peg_hold transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * The commitment's peg hold, if `check_peg` ever opened one. No auth
   * required — read-only view.
   */
  get_peg_hold: (options?: MethodOptions) => Promise<AssembledTransaction<Result<Option<PegHold>>>>

  /**
   * Construct and simulate a claim_advance transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Cooperative claims any advance tranche by its 1-based index: 1 and 2
   * are the fixed tranches, 3+ are consented tranches added by
   * `add_tranche`. Requires cooperative auth. The deadline boundary is
   * inclusive for every tranche.
   * 
   * # Errors
   * 
   * - [`Error::NotInitialized`] — `initialize` has not run yet.
   * - [`Error::InvalidTranche`] — no tranche exists at `tranche`.
   * - [`Error::NotYetOpened`] — a fixed tranche has not been released yet.
   * - [`Error::AlreadyClaimed`] — this tranche was already claimed.
   * - [`Error::AlreadyExpired`] — this tranche was already reclaimed.
   * - [`Error::ClaimWindowPassed`] — `now > deadline`.
   */
  claim_advance: ({tranche}: {tranche: u32}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a get_fx_health transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Read-only FX health view (#424): reports the live oracle rate's
   * freshness, divergence from the delivery-attested peg, and whether the
   * rate sits inside the collar. Zero side effects — no storage writes,
   * no events, no panics on missing or faulting oracle data.
   * 
   * No auth required — permissionless read.
   */
  get_fx_health: (options?: MethodOptions) => Promise<AssembledTransaction<Result<FxHealth>>>

  /**
   * Construct and simulate a fund_remainder transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Buyer escrows `total_amount - deposit` — the second half of
   * two-phase funding. Must happen within the window
   * `ready_for_delivery` opened, or it's a default (see
   * `expire_remainder_window`). Requires buyer auth — this is new
   * money the buyer specifically owes.
   * 
   * The window's end is **inclusive of `remainder_deadline` itself**:
   * `now > remainder_deadline` is the only rejection, so a payment
   * landing in the deadline second still counts.
   * `expire_remainder_window` needs strictly more than the deadline,
   * which is what keeps the boundary from being ambiguous — the two
   * calls are never both legal at the same timestamp.
   * 
   * **A zero remainder is already funded (#275)**: when
   * `advance1_bps + advance2_bps == 10_000`, `lock` has escrowed the
   * whole `total_amount`, `ready_for_delivery` marked the remainder
   * funded on the buyer's behalf, and this call refuses with
   * `RemainderAlreadyFunded` instead of transferring zero tokens. The
   * deal can go straight to `confirm_delivery` — no no-op call is
   * required, and none can be held agains
   */
  fund_remainder: (options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a get_allocation transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * The recorded allocation ledger, if `set_allocation` has run.
   * 
   * No auth required — read-only view, callable by anyone.
   */
  get_allocation: (options?: MethodOptions) => Promise<AssembledTransaction<Result<Array<AllocationMember>>>>

  /**
   * Construct and simulate a get_commitment transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * No auth required — read-only view, returns the full commitment state.
   * 
   * Kept for backward compatibility: existing clients read this storage
   * struct directly, and it remains the canonical on-chain record. New
   * clients should prefer [`Self::get_commitment_view`], whose shape is
   * versioned independently of the storage layout.
   */
  get_commitment: (options?: MethodOptions) => Promise<AssembledTransaction<Result<Commitment>>>

  /**
   * Construct and simulate a get_receivable transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * The receivable assignment on record, if any (#432). No auth required
   * — read-only view.
   */
  get_receivable: (options?: MethodOptions) => Promise<AssembledTransaction<Result<Option<ReceivableAssignment>>>>

  /**
   * Construct and simulate a reassign_buyer transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Buyer-position assignability (PRD §4.8): transfers `buyer` to
   * `new_buyer`. Deliberately **not** a market — there's no order book,
   * no listing, no on-chain price discovery here, just a novation of
   * who holds the position. No funds move; this only ever rewrites who
   * `buyer` refers to for every future `reclaim_*`/`cancel`/
   * `fund_remainder` auth check.
   * 
   * Requires **three** signatures in the same call, not two: the
   * current buyer's (they're giving up the position), the
   * cooperative's (PRD's explicit "with cooperative consent"), and the
   * new buyer's. That third one isn't named in the PRD line this
   * implements, but leaving it out would let the current buyer and
   * cooperative saddle a third party with a position — including its
   * obligations — without that party ever agreeing to take it on. Two
   * consents where the PRD asked for two would be the smaller change;
   * three is the safer one, and safety wins here.
   * 
   * Reachable from the same states as `cancel` (`Draft` through
   * `ReadyForDelivery`) and for the same reason: past `Deliver
   */
  reassign_buyer: ({new_buyer}: {new_buyer: string}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a set_allocation transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Cooperative-authored record of member farmers' entitlement shares
   * — PRD's "member allocation ledger capture at lock-in." **Record-
   * only in v1**: `settle` still pays the cooperative wallet a lump
   * sum; this doesn't pro-rate an on-chain payout across members. That
   * matches PRD §4.9's own stated v1 default (Transparency Ladder
   * Rung 1 — "Payment settles to the cooperative wallet. Each
   * member's entitlement is on chain and readable; members receive an
   * SMS stating their share") — not an open question this contract
   * deferred, but the documented default. Pro-rated on-chain payout
   * (Rung 2+) would need real design work (N token transfers instead
   * of one, rounding-remainder handling) and isn't built.
   * 
   * One-time and immutable once set — no amend function exists.
   * `members` must be non-empty, may hold at most
   * `MAX_ALLOCATION_MEMBERS` entries, and the shares must sum to at
   * most 10_000 bps.
   * Deliberately **not** required before `lock`: a solo-farmer
   * commitment with no cooperative pooling shouldn't be forced through
   * a ledge
   */
  set_allocation: ({members}: {members: Array<AllocationMember>}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a transfer_buyer transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Transfers the buyer position to an address the cooperative approved
   * beforehand (#434). Same effect, statuses and [`BuyerReassigned`] event
   * as `reassign_buyer`; the only difference is that the recorded approval
   * stands in for the cooperative's live signature. This is the call the
   * position token in `contracts/position` makes on every transfer.
   * 
   * **Auth**: current buyer and `new_buyer`, deduplicated.
   * **Precondition**: `Draft` through `ReadyForDelivery`.
   * **State changes**: rewrites `Commitment::buyer`. No funds move.
   * 
   * # Errors
   * 
   * - [`Error::NotInitialized`] — `initialize` has not run yet.
   * - [`Error::InvalidState`] — the position can no longer move.
   * - [`Error::BuyerNotApproved`] — the cooperative has not approved `new_buyer`.
   * - [`Error::InvalidArbiterConfig`] — `new_buyer` is an arbiter of this commitment.
   */
  transfer_buyer: ({new_buyer}: {new_buyer: string}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a claim_advance_1 transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Cooperative claims tranche 1, if within the window. Requires
   * cooperative auth.
   * 
   * Boundary (#111): "within" is inclusive of the deadline instant —
   * `claim_tranche` rejects only when `timestamp > advance1_deadline`, so
   * `advance1_deadline` itself is still claimable, and it is the last
   * instant that is. Pinned by `tests/deadline_boundary.rs`.
   * 
   * **What it changes**: sets `Commitment::advance1_claimed = true`,
   * transfers `advance1_bps * total_amount / 10_000` from escrow to
   * the cooperative. Status does not change.
   * 
   * # Errors
   * 
   * - `NotInitialized` — `initialize` has not run yet.
   * - `NotYetOpened` — `release_advance_1` has not been called; the
   * window has never opened (`advance1_deadline == 0`).
   * - `AlreadyClaimed` — tranche 1 has already been claimed.
   * - `AlreadyExpired` — tranche 1 has already been reclaimed by the buyer.
   * - `ClaimWindowPassed` — `now > advance1_deadline`; the window has closed.
   */
  claim_advance_1: (options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a claim_advance_2 transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Cooperative claims tranche 2, if within the window. Requires
   * cooperative auth — same mechanics as `claim_advance_1`, including its
   * inclusive `advance2_deadline` boundary (#111).
   * 
   * **What it changes**: sets `Commitment::advance2_claimed = true`,
   * transfers `advance2_bps * total_amount / 10_000` from escrow to the
   * cooperative. Status does not change.
   * 
   * # Errors
   * 
   * - `NotInitialized` — `initialize` has not run yet.
   * - `NotYetOpened` — `release_advance_2` has not been called.
   * - `AlreadyClaimed` — tranche 2 has already been claimed.
   * - `AlreadyExpired` — tranche 2 has already been reclaimed by the buyer.
   * - `ClaimWindowPassed` — `now > advance2_deadline`; the window has closed.
   */
  claim_advance_2: (options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a configure_yield transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Fixes the optional yield strategy for the idle deposit (#429), the
   * yield distribution policy (#430) and the pool-insolvency loss-bearer
   * rule (#431). Requires both the buyer's and the cooperative's auth
   * (two-party consent), in `Draft` only, once.
   */
  configure_yield: ({config}: {config: YieldConfig}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a get_member_pool transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * The claimable member pool, if settlement has funded one.
   * 
   * No auth required — read-only view.
   */
  get_member_pool: (options?: MethodOptions) => Promise<AssembledTransaction<Result<Option<MemberPool>>>>

  /**
   * Construct and simulate a get_panel_state transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Returns the active dispute's panel windows and ballots, or `None` when
   * not `Disputed` or no panel is configured (#442).
   * 
   * No auth required — read-only view, callable by anyone.
   */
  get_panel_state: (options?: MethodOptions) => Promise<AssembledTransaction<Result<Option<PanelState>>>>

  /**
   * Construct and simulate a get_yield_state transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * The yield accounting: principal in the pool, undistributed yield, the
   * pending-withdrawal queue, and running totals (#429, #431). No auth
   * required — read-only view.
   */
  get_yield_state: (options?: MethodOptions) => Promise<AssembledTransaction<Result<YieldState>>>

  /**
   * Construct and simulate a mark_checkpoint transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Advance1Released -> CheckpointPassed. Requires the warehouse
   * operator's attestation — this is a judgment call, not a mechanical
   * state advance, so unlike opening an advance tranche it *is*
   * auth-gated. Independent of whether tranche 1 has actually been
   * claimed yet — crop progress doesn't wait on paperwork.
   * 
   * **Auth**: warehouse operator (`warehouse_operator.require_auth()`).
   * **Precondition**: commitment must be in `Advance1Released`.
   * **State changes**: transitions to `CheckpointPassed`.
   * 
   * # Errors
   * 
   * - [`Error::NotInitialized`] — `initialize` has not run yet.
   * - [`Error::InvalidState`] — commitment is not in `Advance1Released`.
   */
  mark_checkpoint: (options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a reclaim_advance transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Buyer reclaims any advance tranche by its 1-based index after its
   * claim window has passed unclaimed. Requires buyer auth. The boundary
   * is exclusive: reclaim starts strictly after the deadline.
   * 
   * # Errors
   * 
   * - [`Error::NotInitialized`] — `initialize` has not run yet.
   * - [`Error::InvalidTranche`] — no tranche exists at `tranche`.
   * - [`Error::NotYetOpened`] — a fixed tranche has not been released yet.
   * - [`Error::AlreadyClaimed`] — this tranche was already claimed.
   * - [`Error::AlreadyExpired`] — this tranche was already reclaimed.
   * - [`Error::ClaimWindowNotPassed`] — `now <= deadline`.
   */
  reclaim_advance: ({tranche}: {tranche: u32}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a release_members transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Release a page of this commitment's members from the registry once the
   * commitment has reached a terminal status (#391).
   * 
   * Permissionless: a finished commitment has no interest left to protect,
   * and the entries are pure storage rent once it can never count a member
   * again. Paged because an allocation may hold up to
   * `MAX_ALLOCATION_MEMBERS` members and each release is a ledger write —
   * releasing all of them inside `settle` would put settlement one
   * allocation-size change away from exceeding the per-transaction write
   * limit, for bookkeeping that does not affect settlement at all.
   * 
   * Returns how many entries this page actually removed. Re-running a page
   * is harmless and returns 0, so a crank needs no cursor of its own.
   * 
   * Note that a missed release is not a stuck member: the registry treats a
   * slot held by a terminal commitment as free and lets the next
   * commitment take it over. This reclaims storage; it does not guard
   * correctness.
   */
  release_members: ({offset, limit}: {offset: u32, limit: u32}, options?: MethodOptions) => Promise<AssembledTransaction<Result<u32>>>

  /**
   * Construct and simulate a resolve_dispute transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Resolves a dispute by unanimous consent — **all three** named
   * parties' auth, not a majority or any single one, since resuming
   * is the mirror of `flag_dispute`'s unilateral freeze and shouldn't
   * itself be unilateral. Restores `status` to exactly whatever it
   * was the moment `flag_dispute` ran. If arbitration was initiated or
   * accepted before this early settlement, escrowed arbitration fees are
   * refunded to the parties who paid them and any posted arbiter bond is
   * returned to the arbiter (#446).
   * 
   * **Deadline-free on purpose**: unlike `expire_dispute_window`, this
   * carries no `dispute_deadline` check at all, so it stays callable in
   * the deadline second itself and after it. Unanimous consent is the
   * only gate — the timeout exists to break a deadlock, never to take
   * the decision away from three parties who have already agreed.
   * 
   * **Auth**: all three named parties (`buyer`, `cooperative`, `warehouse_operator`),
   * deduplicated — a single address holding multiple roles only signs once.
   * **Precondition**: commitment must be in `
   */
  resolve_dispute: (options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a confirm_delivery transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * ReadyForDelivery -> Delivered. Warehouse-operator-attested, same
   * reasoning as `mark_checkpoint`. Requires the remainder to already
   * be funded — delivery shouldn't be confirmable while the buyer
   * still owes money on the deal.
   * 
   * Applies the PRD §7 shortfall/grade adjustment schedule: `delivered_quantity`
   * is compared against `contracted_quantity` (proportional, capped at
   * 100% — over-delivery isn't paid extra in v1, matching "excess
   * otherwise released to cooperative" off-chain), `grade_index` selects
   * an entry from the pre-agreed `grade_price_bps` table, and the two
   * multiply together into `settlement_bps`, which `settle` pays out
   * against. The warehouse operator's attestation is authoritative here
   * — a grade or quantity dispute is the operator's own appeals
   * process, not a HarvestLock dispute (PRD's edge-case table).
   * 
   * **Storage access pattern**:
   * Reads the `Commitment` struct exactly once from instance storage upon
   * entry via `Self::load`. All validation checks, shortfall scaling, and
   * `settlement_bps` multiplier ca
   */
  confirm_delivery: ({delivered_quantity, grade_index}: {delivered_quantity: u32, grade_index: u32}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a escalate_dispute transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Marks an active dispute as escalated to the configured arbiter once the
   * negotiation window has strictly passed (`now > escalation_deadline`)
   * and emits [`DisputeEscalated`] (#444).
   * 
   * Boundary rule: at `now == escalation_deadline` the negotiation window
   * is still open and this call refuses with
   * [`Error::NegotiationWindowNotPassed`]; escalation opens strictly after
   * it (`escalation_deadline + 1`). Unanimous party resolution via
   * [`Self::resolve_dispute`] remains allowed even after escalation.
   * 
   * **Auth**: permissionless — no auth required: escalation is a mechanical
   * clock transition that moves no funds and changes no party rights beyond
   * recording that the negotiation window lapsed.
   * 
   * # Errors
   * 
   * - [`Error::NotInitialized`] — `initialize` has not run yet.
   * - [`Error::InvalidState`] — commitment is not in `Disputed`.
   * - [`Error::ArbiterNotConfigured`] — no arbiter escalation config is set.
   * - [`Error::NegotiationWindowNotPassed`] — `now <= escalation_deadline`.
   * - [`Error::DisputeAlreadyEscalated`] — escalation was
   */
  escalate_dispute: (options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a fund_arbiter_fee transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Funds `payer`'s agreed share of the arbiter fee while `Disputed` (#446).
   * 
   * Buyer's share is `floor(fee_amount * buyer_fee_bps / 10_000)` and
   * cooperative's share is `fee_amount - buyer_share`, so the two shares
   * sum to `fee_amount` with zero rounding dust. If one party's share is 0,
   * funding the non-zero share satisfies the full fee immediately; if both
   * shares are 0, either party calling this opens the case for arbiter
   * acceptance. Once both shares are funded, `phase` transitions to
   * `ArbitrationPhase::FeeFunded`.
   * 
   * **Auth**: `payer.require_auth()` (`payer` must be `buyer` or `cooperative`).
   * **Precondition**: commitment must be in `Disputed`, `ArbiterConfig` set,
   * `payer` is `buyer` or `cooperative`, and `payer`'s share is not already funded.
   * 
   * # Errors
   * 
   * - [`Error::NotInitialized`] — `initialize` has not run yet.
   * - [`Error::InvalidState`] — commitment is not in `Disputed`.
   * - [`Error::ArbiterNotConfigured`] — no `ArbiterConfig` was set.
   * - [`Error::NotAParty`] — `payer` is neither `buyer` nor `cooperative`.
   * - [`
   */
  fund_arbiter_fee: ({payer}: {payer: string}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a fund_floor_topup transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Buyer funds the floor-price top-up owed before `settle` can run (#451).
   * 
   * Requires buyer auth (`c.buyer.require_auth()`). Deadline-inclusive
   * (`now <= floor_topup_deadline`), matching `fund_remainder` and
   * `fund_fx_shortfall`.
   * 
   * # Errors
   * 
   * - [`Error::NotInitialized`] — `initialize` has not run yet.
   * - [`Error::InvalidState`] — commitment is not in `Delivered`.
   * - [`Error::NoFloorTopup`] — no floor top-up is owed.
   * - [`Error::FloorTopupAlreadyFunded`] — floor top-up was already funded.
   * - [`Error::FloorTopupWindowPassed`] — `now > floor_topup_deadline`.
   */
  fund_floor_topup: (options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a get_depeg_config transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * The depeg circuit breaker, if `configure_depeg_breaker` set one. No
   * auth required — read-only view.
   */
  get_depeg_config: (options?: MethodOptions) => Promise<AssembledTransaction<Result<Option<DepegConfig>>>>

  /**
   * Construct and simulate a get_panel_config transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Returns the configured arbiter panel, if any (#442).
   * 
   * No auth required — read-only view, callable by anyone.
   */
  get_panel_config: (options?: MethodOptions) => Promise<AssembledTransaction<Result<Option<PanelConfig>>>>

  /**
   * Construct and simulate a get_unwind_terms transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Returns the unwind schedule recorded by `cancel_with_unwind`, if any
   * (#452).
   * 
   * No auth required — read-only view, callable by anyone.
   */
  get_unwind_terms: (options?: MethodOptions) => Promise<AssembledTransaction<Result<Option<UnwindTerms>>>>

  /**
   * Construct and simulate a get_yield_config transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * The yield strategy, if `configure_yield` set one. No auth required —
   * read-only view.
   */
  get_yield_config: (options?: MethodOptions) => Promise<AssembledTransaction<Result<Option<YieldConfig>>>>

  /**
   * Construct and simulate a retry_withdrawal transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Retries every payout queued because the lending pool could not return
   * funds in time (#431). Permissionless — no auth required: it only ever
   * pays parties what was already recorded as owed to them, so anyone (a
   * keeper, the API, the payee) may push it through. No status gate:
   * pending payouts stay collectable in every status, terminal included.
   */
  retry_withdrawal: (options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a assign_receivable transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Assigns the cooperative's terminal payout to `lender` (#432) —
   * receivable financing, mirroring `reassign_buyer`'s consent shape.
   * Requires both the cooperative's and the lender's auth; the buyer is not
   * a signer but gets on-chain notice through the `ReceivableAssigned`
   * event (the buyer's own payouts are untouched).
   */
  assign_receivable: ({lender, amount_cap}: {lender: string, amount_cap: i128}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a available_actions transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * No auth required — read-only view, callable by anyone.
   * 
   * Returns every *state-changing* call the current commitment permits,
   * each with the auth it needs and the timestamp that bounds it (if
   * any). This is the contract's answer to the hand-written "who can
   * call what, when" table in `docs/griefing-and-inaction.md` §1: a
   * client can render exactly the legal buttons instead of rebuilding
   * the state machine.
   * 
   * Every entry is produced by the same private predicate the real
   * guard calls (`can_lock`, `can_claim_tranche`, `can_settle`, ...), so
   * the view cannot drift from the checks that actually authorize the
   * call. A predicate is `Ok` only when every state-derived guard would
   * pass; argument-specific validation (a valid `grade_index`, a
   * non-empty allocation list, a `new_buyer` address, a `flagger` that
   * is one of the named parties) remains at the call site because it
   * isn't knowable from the commitment.
   * 
   * Two deliberate exclusions: `initialize` (there is no commitment to
   * derive actions from before it runs — the view return
   */
  available_actions: (options?: MethodOptions) => Promise<AssembledTransaction<Array<Action>>>

  /**
   * Construct and simulate a commit_panel_vote transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Commits one arbiter's hidden vote for the active dispute (#442). A
   * commitment is final: it cannot be replaced.
   * 
   * `commitment` must be [`panel_commitment`] of the vote, or it can never
   * be revealed.
   * 
   * **Auth**: `arbiter`, which must be on the panel.
   * 
   * # Errors
   * 
   * - [`Error::NotInitialized`] — `initialize` has not run yet.
   * - [`Error::InvalidState`] — commitment is not in `Disputed`.
   * - [`Error::ArbiterNotConfigured`] — no panel is configured.
   * - [`Error::NegotiationWindowNotPassed`] — `now <= commit_opens`.
   * - [`Error::PanelCommitClosed`] — `now > commit_deadline`.
   * - [`Error::PanelVoteAlreadyCast`] — this arbiter (or the whole panel) has already committed.
   * - [`Error::NotAPanelArbiter`] — `arbiter` is not on the panel.
   */
  commit_panel_vote: ({arbiter, commitment}: {arbiter: string, commitment: Buffer}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a configure_arbiter transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Configures an optional arbiter and negotiation window for this
   * commitment (#444).
   * 
   * One-time and immutable once set, callable from any active pre-dispute
   * state (`Draft` through `Delivered`). Once configured, flagging a dispute
   * starts a negotiation window of `config.negotiation_window_secs`; arbiter
   * calls (`escalate_dispute` / `arbiter_rule`) are rejected while
   * `now <= escalation_deadline` and open strictly after it
   * (`now > escalation_deadline`).
   * 
   * **Auth**: requires both `buyer` and `cooperative` consent
   * (`require_once_each(&[&c.buyer, &c.cooperative])`).
   * 
   * # Errors
   * 
   * - [`Error::NotInitialized`] — `initialize` has not run yet.
   * - [`Error::InvalidState`] — commitment is `Disputed` or in a terminal state.
   * - [`Error::ArbiterAlreadyConfigured`] — an arbiter or arbiter panel was already configured.
   * - [`Error::InvalidWindow`] — `config.negotiation_window_secs == 0`.
   * - [`Error::InvalidArbiterConfig`] — `config.arbiter` is the buyer or the cooperative.
   */
  configure_arbiter: ({config}: {config: EscalationConfig}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a fund_fx_shortfall transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Buyer pays in the shortfall `resolve_fx_shortfall` computed.
   * Buyer-gated, matching `fund_remainder`'s own reasoning: this is
   * new money the buyer specifically owes, not a mechanical step
   * anyone could trigger.
   * 
   * Deadline-**inclusive**, exactly like `fund_remainder`:
   * `now > fx_shortfall_deadline` is the only rejection, so the
   * deadline second itself is still the buyer's to pay in.
   */
  fund_fx_shortfall: (options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a get_member_wallet transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * The wallet a member bound for Rung 3 pushes (#379), if any.
   * 
   * No auth required — read-only view.
   */
  get_member_wallet: ({member_hash}: {member_hash: Buffer}, options?: MethodOptions) => Promise<AssembledTransaction<Option<MemberWallet>>>

  /**
   * Construct and simulate a get_oracle_config transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * The configured oracle, if `initialize` set one.
   * 
   * No auth required — read-only view, callable by anyone.
   */
  get_oracle_config: (options?: MethodOptions) => Promise<AssembledTransaction<Result<Option<OracleConfig>>>>

  /**
   * Construct and simulate a is_buyer_approved transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * No auth required — read-only view, callable by anyone.
   * 
   * Whether the cooperative currently approves `candidate` as a buyer for
   * `transfer_buyer`. The current buyer is not listed unless it was
   * approved, and an address `reassign_buyer` installs never is.
   */
  is_buyer_approved: ({candidate}: {candidate: string}, options?: MethodOptions) => Promise<AssembledTransaction<boolean>>

  /**
   * Construct and simulate a reassign_operator transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Transfers the `warehouse_operator` position to `new_operator`. The
   * current operator relinquishes all future `confirm_delivery` rights;
   * `new_operator` acquires them. No funds move.
   * 
   * auth: current buyer + cooperative + incoming operator (three-party
   * consent, `BuyerCooperativeAndNewOperator`). Requiring all three
   * prevents: the current buyer + cooperative from silently saddling an
   * unwilling third party with the attestation obligation (#203), and the
   * current operator from jumping ship without the buyer's knowledge.
   * 
   * Reachable from `Draft` through `ReadyForDelivery` (the same window as
   * `reassign_buyer`): past `Delivered`, `warehouse_operator` gates no
   * remaining action, so a novation there would be a no-op. A member of the
   * arbiter panel is refused with [`Error::InvalidArbiterConfig`] (#442).
   */
  reassign_operator: ({new_operator}: {new_operator: string}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a reclaim_advance_1 transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Buyer reclaims tranche 1, if the window has passed unclaimed.
   * Requires buyer auth.
   * 
   * Boundary (#111): the exact complement of `claim_advance_1` —
   * `reclaim_tranche` rejects while `timestamp <= advance1_deadline`, so
   * the deadline instant belongs to the cooperative's claim and the buyer's
   * reclaim first becomes possible at `advance1_deadline + 1`. No timestamp
   * ever admits both, and none admits neither.
   * 
   * **What it changes**: sets `Commitment::advance1_expired = true`,
   * transfers `advance1_bps * total_amount / 10_000` from escrow back to
   * the buyer. Status does not change.
   * 
   * # Errors
   * 
   * - `NotInitialized` — `initialize` has not run yet.
   * - `NotYetOpened` — `release_advance_1` has not been called.
   * - `AlreadyClaimed` — tranche 1 has already been claimed by the cooperative.
   * - `AlreadyExpired` — `reclaim_advance_1` has already been called.
   * - `ClaimWindowNotPassed` — `now <= advance1_deadline`; the cooperative's
   * claim window is still open.
   */
  reclaim_advance_1: (options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a reclaim_advance_2 transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Buyer reclaims tranche 2, if the window has passed unclaimed.
   * Requires buyer auth — same mechanics as `reclaim_advance_1`, including
   * the exclusive `advance2_deadline` boundary (#111).
   * 
   * **What it changes**: sets `Commitment::advance2_expired = true`,
   * transfers `advance2_bps * total_amount / 10_000` from escrow back to
   * the buyer. Status does not change.
   * 
   * # Errors
   * 
   * - `NotInitialized` — `initialize` has not run yet.
   * - `NotYetOpened` — `release_advance_2` has not been called.
   * - `AlreadyClaimed` — tranche 2 has already been claimed by the cooperative.
   * - `AlreadyExpired` — `reclaim_advance_2` has already been called.
   * - `ClaimWindowNotPassed` — `now <= advance2_deadline`; the cooperative's
   * claim window is still open.
   */
  reclaim_advance_2: (options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a release_advance_1 transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Locked -> Advance1Released. Opens tranche 1's claim window — does
   * **not** move funds. The cooperative claims via `claim_advance_1`,
   * or the buyer reclaims via `reclaim_advance_1` after the window
   * passes unclaimed.
   * 
   * Deliberately not auth-gated: it starts a clock, it doesn't move
   * money or grant anyone anything they weren't already entitled to
   * under the agreed terms.
   * 
   * Security-reviewed on the record (#2): that reasoning holds under
   * adversarial timing — a third party can pick the instant the window
   * opens but gains nothing by it (no funds move, the deadline is
   * written exactly once so the clock can never be restarted or
   * extended, the lapse beneficiary stays the buyer, and the
   * cooperative always gets the full `claim_window_secs` from whenever
   * the window opened). The full reader audit and the pinned scenarios
   * live in `docs/permissionless-release-review.md` and
   * `contracts/escrow/tests/permissionless_release_review.rs`.
   * Auth-gating would add a timing veto the non-custodial design
   * deliberately gives nobody (PRD §4.5
   */
  release_advance_1: (options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a release_advance_2 transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * CheckpointPassed -> Advance2Released. Same mechanics as
   * `release_advance_1`, for tranche 2. Permissionless like
   * `release_advance_1` — deliberately not auth-gated, it only starts
   * a clock. The #2 security review covers both calls together (they
   * share `open_tranche`); see `release_advance_1`'s doc comment and
   * `docs/permissionless-release-review.md`. Note that tranche 2's
   * clock additionally cannot be pulled early at all: reaching
   * `CheckpointPassed` requires the warehouse operator's auth-gated
   * `mark_checkpoint` first.
   * 
   * **What it changes**: advances status to `Advance2Released`, sets
   * `Commitment::advance2_deadline` to `now + claim_window_secs`. No
   * token transfers.
   * 
   * # Errors
   * 
   * - `NotInitialized` — `initialize` has not run yet.
   * - `InvalidState` — status is not `CheckpointPassed`.
   */
  release_advance_2: (options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a reveal_panel_vote transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Opens one arbiter's committed vote (#442). The vote must be one the
   * dispute's reason allows; an invalid vote cannot be revealed and so
   * never counts.
   * 
   * **Auth**: `arbiter`, which must be on the panel.
   * 
   * # Errors
   * 
   * - [`Error::NotInitialized`] — `initialize` has not run yet.
   * - [`Error::InvalidState`] — commitment is not in `Disputed`.
   * - [`Error::ArbiterNotConfigured`] — no panel is configured.
   * - [`Error::PanelRevealNotOpen`] — `now <= commit_deadline`.
   * - [`Error::PanelRevealClosed`] — `now > reveal_deadline`.
   * - [`Error::NotAPanelArbiter`] — `arbiter` is not on the panel.
   * - [`Error::PanelVoteNotCommitted`] — `arbiter` never committed.
   * - [`Error::PanelVoteAlreadyCast`] — this vote (or every vote) is already revealed.
   * - [`Error::PanelCommitmentMismatch`] — vote and salt do not match the commitment.
   * - [`Error::DisallowedDisputeOutcome`], [`Error::InvalidBps`],
   * [`Error::DeliveryNotAttested`] — the vote is not a valid ruling here;
   * see [`Self::arbiter_rule`].
   */
  reveal_panel_vote: ({arbiter, vote, salt}: {arbiter: string, vote: PanelVote, salt: Buffer}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a revoke_receivable transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Releases the receivable assignment (#432). Requires both the
   * cooperative's and the lender's auth — revocation only with the
   * lender's consent, so a cooperative cannot strip a lender's security
   * after drawing on the financing. Legal from `Draft` through `Delivered`.
   */
  revoke_receivable: (options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a sweep_member_pool transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Pay whatever members never claimed to the cooperative, once the claim
   * window has closed (`docs/transparency-ladder.md` §8).
   * 
   * Permissionless: the recipient is fixed and anyone may finish the
   * commitment's accounting. The cooperative then owes those members off
   * chain — Rung 1, correctly, for the members the ladder could not reach.
   * 
   * Also emits `AllocationRemainder` (#377) with the part of the sweep that
   * is rounding remainder rather than unclaimed shares.
   * 
   * Allowed once the commitment has ended in any way, not only `Settled`:
   * a commitment cancelled or defaulted after an advance was claimed
   * still holds that advance's members' part (#384), and the window for
   * it runs from the end.
   * 
   * Returns the amount swept.
   */
  sweep_member_pool: (options?: MethodOptions) => Promise<AssembledTransaction<Result<i128>>>

  /**
   * Construct and simulate a accept_arbitration transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Configured arbiter accepts a fee-funded dispute and posts the no-show
   * bond, opening `ruling_deadline = now + ruling_window_secs` (#446).
   * 
   * Also extends `Commitment::dispute_deadline` to at least `ruling_deadline`
   * so the dispute freeze cannot expire before the arbiter's ruling window
   * closes.
   * 
   * **Auth**: configured arbiter (`config.arbiter.require_auth()`).
   * **Precondition**: commitment must be in `Disputed`, `ArbiterConfig` set,
   * and `phase == ArbitrationPhase::FeeFunded`.
   * 
   * # Errors
   * 
   * - [`Error::NotInitialized`] — `initialize` has not run yet.
   * - [`Error::InvalidState`] — commitment is not in `Disputed`.
   * - [`Error::ArbiterNotConfigured`] — no `ArbiterConfig` was set.
   * - [`Error::ArbiterFeeNotFunded`] — full arbiter fee has not yet been funded.
   * - [`Error::ArbitrationAlreadyAccepted`] — arbiter has already accepted.
   */
  accept_arbitration: (options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a arbiter_rule_split transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Configured arbiter issues a binding partial-split ruling within
   * `ruling_deadline`, receiving the escrowed fee plus their returned
   * no-show bond and dividing the remaining escrow balance between the
   * cooperative and buyer (#443, #446).
   * 
   * Deadline-**inclusive**: `now <= ruling_deadline` is accepted; strictly
   * after `ruling_deadline` returns `Error::RulingWindowPassed` (the exact
   * complement of `forfeit_arbiter_bond`).
   * 
   * **Auth**: configured arbiter (`config.arbiter.require_auth()`).
   * **Precondition**: commitment must be in `Disputed`, arbitration
   * accepted (`ArbitrationPhase::Accepted`), `now <= ruling_deadline`, and
   * `cooperative_bps <= 10_000`.
   * **State changes**: transitions to terminal `Status::SettledBySplit`;
   * clears dispute and arbitration state; pays arbiter (`fee + bond`) and
   * splits remaining escrow balance.
   * 
   * # Errors
   * 
   * - [`Error::NotInitialized`] — `initialize` has not run yet.
   * - [`Error::InvalidState`] — commitment is not in `Disputed`.
   * - [`Error::ArbiterNotConfigured`] — no `ArbiterConfig` was set.
   * - [`Er
   */
  arbiter_rule_split: ({cooperative_bps}: {cooperative_bps: u32}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a bind_member_wallet transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Opts a member's wallet in to Rung 3 pushes (#379). Requires both
   * `wallet`'s auth — whoever controls it proves it is live and agrees to
   * receive — and the cooperative's, which vouches that `member_hash` is
   * its member. Neither alone can bind, and a stranger who learns a
   * member hash can do nothing with it.
   * 
   * Binding routes no money: `push_shares` pays a leaf only when the
   * leaf's own wallet is the bound one, and the leaf is fixed by the root
   * the buyer agreed to (`docs/transparency-ladder.md` §6). Re-binding
   * takes the same two signatures and `wallet_rebind_cooldown_secs` since
   * the last binding. `wallet` may be an account or a contract wallet, but
   * not this contract or the cooperative. Only the salted hash, the
   * wallet and the binding time are stored. Rung 3 only, from `Draft`
   * through `Settled`.
   * 
   * # Errors
   * 
   * - [`Error::InvalidState`] — outside `Draft` through `Settled`.
   * - [`Error::PayoutRungMismatch`] — the commitment is not Rung 3.
   * - [`Error::InvalidMemberWallet`] — `wallet` is this contract or the cooperativ
   */
  bind_member_wallet: ({member_hash, wallet}: {member_hash: Buffer, wallet: string}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a cancel_with_unwind transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Mutual cancellation with the PRD §7 defined unwind schedule (#452).
   * 
   * Requires **both** the buyer's and the cooperative's auth in the same
   * call (deduplicated via `require_once_each`). Reachable from the same
   * pre-delivery states as `cancel` (`Draft` through `ReadyForDelivery`).
   * 
   * Records `unwind` (how already-claimed advances are treated:
   * [`UnwindTerms::Forgiven`], [`UnwindTerms::OffsetAgainstSuccessor`], or
   * [`UnwindTerms::RepaidByDate`]) in instance storage, transitions the
   * commitment to `Status::Cancelled`, returns all remaining escrowed funds
   * to the buyer (same balance conservation as `cancel`), and emits
   * `StatusChanged`, `Payout` (when balance > 0), and `CancelledWithUnwind`.
   * Off-chain reputation reporting treats this outcome as **no penalty** to
   * either party (`docs/terminal-outcomes.md` & `docs/events.md`).
   * 
   * # Errors
   * 
   * - [`Error::NotInitialized`] — `initialize` has not run yet.
   * - [`Error::InvalidState`] — commitment is not in `Draft`..=`ReadyForDelivery`.
   * - [`Error::InvalidUnwindTerms`] — `RepaidByDat
   */
  cancel_with_unwind: ({unwind}: {unwind: UnwindTerms}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a get_arbiter_config transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Returns the configured [`ArbiterConfig`], if `configure_arbitration` has run (#446).
   * 
   * No auth required — read-only view, callable by anyone.
   */
  get_arbiter_config: (options?: MethodOptions) => Promise<AssembledTransaction<Result<Option<ArbiterConfig>>>>

  /**
   * Construct and simulate a ready_for_delivery transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Advance2Released -> ReadyForDelivery. The cooperative signaling
   * "setting out for delivery" — opens the remainder-payment window
   * (`remainder_window_secs` from now). Auth-gated, unlike
   * `release_advance_*`: this one has real stakes for the buyer (it
   * starts the clock that can end in `Defaulted`), so it shouldn't be
   * triggerable by just anyone.
   * 
   * **A zero remainder is funded here, not by a token transfer (#275).**
   * `lock` escrows `advance1_bps + advance2_bps` of `total_amount` and
   * `fund_remainder` escrows the rest; when an advance split sums to
   * exactly 10 000 bps the deposit *is* `total_amount`, so there is no
   * remainder to send. Requiring `fund_remainder` anyway would let a
   * fully-prepaid buyer be marked `Defaulted` — and lose the whole
   * deposit to the cooperative — by not making a call that moves zero
   * tokens before `remainder_deadline`. So when the remainder is zero,
   * this call sets `remainder_funded` itself, which keeps
   * `expire_remainder_window`'s buyer-default (`RemainderAlreadyFunded`)
   * and `confirm_delivery`'s
   */
  ready_for_delivery: (options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a set_buyer_approval transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Adds `candidate` to the list of addresses `transfer_buyer` may move
   * the buyer position to, or removes it (#434).
   * 
   * **Auth**: cooperative (`cooperative.require_auth()`).
   * **Precondition**: `Draft` through `ReadyForDelivery`, or `Disputed`.
   * **State changes**: none to the commitment. Emits [`BuyerApprovalSet`].
   * 
   * # Errors
   * 
   * - [`Error::NotInitialized`] — `initialize` has not run yet.
   * - [`Error::InvalidState`] — the position can no longer move.
   */
  set_buyer_approval: ({candidate, approved}: {candidate: string, approved: boolean}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a agree_fallback_rate transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Agrees a one-time manual fallback FX rate with all three named
   * parties (#422). Usable only from `Status::Delivered`, only after the
   * fallback grace period has strictly passed with no fresh quote, and
   * only when no fallback rate has been agreed yet. Requires buyer,
   * cooperative, **and** warehouse operator to co-sign (deduplicated via
   * `require_once_each`) — this is unanimous three-party consent. Records the rate and the off-chain reference
   * hash (e.g. a CBN published-rate hash), then emits `FallbackRateAgreed`.
   * 
   * The agreed rate is one-time: `settle` may consume it exactly once,
   * and only when a live oracle quote is unavailable (`!peg_ok` from
   * `get_fx_health`). It can never override a fresh oracle rate.
   * 
   * # Errors
   * 
   * - [`Error::InvalidState`] — commitment is not in `Delivered`.
   * - [`Error::FallbackGraceNotPassed`] — the grace period since the last
   * failed oracle probe has not strictly passed.
   * - [`Error::FreshOracleAvailable`] — `get_fx_health` reports `peg_ok`,
   * so a live quote is still usable and the fallback is n
   */
  agree_fallback_rate: ({rate, source_ref_hash}: {rate: i128, source_ref_hash: Buffer}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a get_allocation_root transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * The committed member wallet list, if `set_allocation_root` has run.
   * 
   * A client building a claim reads this and checks it against the member
   * list the API serves, so a wrong or compromised list is detected before
   * anything is signed (`docs/transparency-ladder.md` §12).
   * 
   * No auth required — read-only view.
   */
  get_allocation_root: (options?: MethodOptions) => Promise<AssembledTransaction<Result<Option<AllocationCommitment>>>>

  /**
   * Construct and simulate a get_commitment_view transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * No auth required — the versioned read model (#256).
   * 
   * Same state as `get_commitment`, reshaped into [`CommitmentView`] with
   * an explicit `schema_version` and semantic sub-structs, so a field added
   * to `Commitment` for storage reasons does not change the client-facing
   * ABI. `fx.configured` is read from the same instance-storage entry that
   * gates settlement's FX path, so a caller can distinguish "no oracle"
   * from "oracle resolved with zeros" without a second call.
   */
  get_commitment_view: (options?: MethodOptions) => Promise<AssembledTransaction<Result<CommitmentView>>>

  /**
   * Construct and simulate a get_dispute_context transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Returns the active dispute's metadata (`reason`, `escalation_deadline`,
   * `escalated`), or `None` when the commitment is not currently `Disputed`
   * (#444, #449).
   * 
   * No auth required — read-only view, callable by anyone.
   */
  get_dispute_context: (options?: MethodOptions) => Promise<AssembledTransaction<Result<Option<DisputeContext>>>>

  /**
   * Construct and simulate a get_member_registry transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * The configured member-uniqueness registry, if any (#391).
   * 
   * No auth required — read-only view.
   */
  get_member_registry: (options?: MethodOptions) => Promise<AssembledTransaction<Result<Option<string>>>>

  /**
   * Construct and simulate a get_previous_escrow transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Returns the settled predecessor escrow address recorded by
   * `initialize_rollover`, or `None` for a first-season / standalone
   * commitment (#450).
   * 
   * No auth required — read-only view, callable by anyone.
   */
  get_previous_escrow: (options?: MethodOptions) => Promise<AssembledTransaction<Result<Option<string>>>>

  /**
   * Construct and simulate a get_receivable_view transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * No auth required — read-only view, callable by anyone.
   * 
   * What the cooperative has been paid and can still be paid, as a range
   * (#433). See [`Receivable`] for what the bounds promise. Reads only
   * this contract's storage and the ledger clock; it never calls the
   * oracle or the token.
   * 
   * # Errors
   * 
   * - [`Error::NotInitialized`] — `initialize` has not run yet.
   */
  get_receivable_view: (options?: MethodOptions) => Promise<AssembledTransaction<Result<Receivable>>>

  /**
   * Construct and simulate a initialize_rollover transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Creates a new season's commitment in `Draft` linked to a settled
   * predecessor escrow (#450). No funds move yet.
   * 
   * Verifies on-chain that `previous_escrow` is an initialized commitment
   * in terminal `Status::Settled` whose `buyer` and `cooperative` match the
   * rollover parties, records `Commitment::previous_escrow = Some(previous_escrow)`,
   * and emits [`EscrowRolledOver`] linking the new instance to its predecessor.
   * 
   * **Auth**: requires both `buyer` and `cooperative` consent
   * (`require_once_each(&[&buyer, &cooperative])`).
   * 
   * # Errors
   * 
   * - [`Error::AlreadyInitialized`] — called on an already-initialized instance.
   * - [`Error::PredecessorNotSettled`] — `previous_escrow` is self-referential,
   * uninitialized, unreachable, or not in `Status::Settled`.
   * - [`Error::RolloverPartyMismatch`] — `buyer` or `cooperative` does not match
   * the settled predecessor commitment.
   * - All term and oracle validation errors documented on [`Self::initialize`].
   */
  initialize_rollover: ({previous_escrow, buyer, cooperative, warehouse_operator, token, terms, oracle_config}: {previous_escrow: string, buyer: string, cooperative: string, warehouse_operator: string, token: string, terms: CommitmentTerms, oracle_config: Option<OracleConfig>}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a set_allocation_root transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Commit to the member wallet list so members can claim their own shares
   * (Transparency Ladder Rung 2; `docs/transparency-ladder.md` §5).
   * 
   * `root` is the Merkle root over the sorted member leaves, each
   * `sha256(0x00 || member_hash || be32(share_bps) || wallet_xdr)` — see
   * [`allocation_leaf`]. With a root set, `settle` holds back
   * `total_share_bps` of the cooperative payment as a claimable pool and
   * each member pulls their share with [`Self::claim_share`]. Without one,
   * settlement is unchanged: one lump sum to the cooperative, Rung 1.
   * 
   * Requires `set_allocation` to have run — the root commits to the same
   * members, and `total_share_bps` is copied from the recorded allocation
   * so `settle` never has to re-read the member list.
   * 
   * `Draft` only, cooperative-gated (it commits the cooperative's own
   * membership data, like `set_allocation`), and immutable once set.
   * 
   * Only on a commitment that agreed `PayoutRung::MemberClaims` or
   * `DirectByDefault` at `initialize` (#378); `PayoutRungMismatch`
   * otherwise. Those rungs cannot `lock` wi
   */
  set_allocation_root: ({root}: {root: Buffer}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a set_member_registry transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Agree the member-uniqueness registry this commitment reports to
   * (#391, PRD §16.3).
   * 
   * With a registry configured, `set_allocation` registers every member
   * against it and is refused if any of them is already counted by another
   * live commitment — the cross-contract uniqueness check PRD §16.3 asks
   * for. Without one, nothing changes: the allocation is recorded exactly
   * as before, which is the Rung 1 behaviour every existing commitment has.
   * 
   * `Draft` only, buyer + cooperative consent, and immutable once set:
   * repointing it mid-commitment would strand every member already
   * registered under the old registry.
   */
  set_member_registry: ({registry}: {registry: string}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a settle_with_options transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Settles the commitment with optional multi-asset swap (#423).
   * 
   * When `payout_asset` is `Some`, the cooperative's share is routed
   * through the configured swap router into that asset, subject to
   * `max_slippage_bps`. If the swap would breach slippage or the router
   * cannot answer, `settle_with_options` falls back to paying the
   * cooperative in the escrow token and emits `SwapFellBackToToken`.
   * When `payout_asset` is `None` (the default), behaviour is unchanged:
   * both legs pay in the escrow token.
   * 
   * `max_slippage_bps` is in basis points of the expected swap output
   * (0 = exact match required, 10_000 = no effective bound). Defaults to
   * 0 when not supplied.
   * 
   * Permissionless — no auth required: the swap uses only already-recorded
   * settlement state and router configuration.
   * 
   * # Errors
   * 
   * - All [`can_settle`] errors.
   * - [`Error::InvalidSlippageBps`] — `max_slippage_bps > 10_000`.
   * - [`Error::SwapNotConfigured`] — `payout_asset` is `Some` but no
   * `RouterConfig` is recorded.
   */
  settle_with_options: ({payout_asset, max_slippage_bps}: {payout_asset: Option<string>, max_slippage_bps: Option<u32>}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a forfeit_arbiter_bond transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Forfeits an absent arbiter's no-show bond once `ruling_deadline` has
   * strictly passed (`now > ruling_deadline`) (#446).
   * 
   * Refunds each party's paid arbitration fee in full and splits the
   * arbiter's bond 50/50 between the buyer and cooperative
   * (`cooperative_bond = bond_held / 2`, `buyer_bond = bond_held - cooperative_bond`,
   * so every bond stroop is strictly conserved). Clears arbitration state
   * while leaving the commitment in `Status::Disputed` so the parties can
   * settle via `resolve_dispute_split`, unanimously resume via
   * `resolve_dispute`, or let `expire_dispute_window` restore the
   * pre-dispute status.
   * 
   * **Auth**: none — permissionless.
   * **Precondition**: commitment must be in `Disputed`, arbitration
   * accepted (`ArbitrationPhase::Accepted`), and `now > ruling_deadline`.
   * 
   * # Errors
   * 
   * - [`Error::NotInitialized`] — `initialize` has not run yet.
   * - [`Error::InvalidState`] — commitment is not in `Disputed`.
   * - [`Error::ArbiterNotConfigured`] — no `ArbiterConfig` was set.
   * - [`Error::ArbitrationNotAccepted`] — arbiter h
   */
  forfeit_arbiter_bond: (options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a get_dispute_evidence transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Returns all dispute evidence digests anchored on chain for this
   * commitment (#445). Returns an empty vector if none have been added yet.
   * 
   * No auth required — read-only view, callable by anyone.
   */
  get_dispute_evidence: (options?: MethodOptions) => Promise<AssembledTransaction<Result<Array<DisputeEvidence>>>>

  /**
   * Construct and simulate a get_price_index_base transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * The index value snapshotted at `lock`, if any (#455). `None` when no
   * price index is configured or the feed was stale/missing at lock time —
   * in which case `settle` falls back to the fixed price.
   * 
   * No auth required — read-only view, callable by anyone.
   */
  get_price_index_base: (options?: MethodOptions) => Promise<AssembledTransaction<Result<Option<i128>>>>

  /**
   * Construct and simulate a resolve_fx_shortfall transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * PRD §4.2 option (b), the actual conversion step: reads a fresh
   * oracle rate, reprices `oracle_config.denominated_amount` (adjusted
   * by `settlement_bps`, same shortfall/grade math `settle` itself
   * uses) into the settlement token, and compares that against what's
   * actually escrowed. Whatever gap remains — the buyer's FX risk,
   * made concrete — becomes `fx_shortfall_amount` for `fund_fx_shortfall`
   * to collect.
   * 
   * Worked example, using this session's live-tested numbers: a deal
   * worth 1,000,000 NGN (`denominated_amount = 10_000_000_000_000` at
   * the 7-decimal convention), fully delivered at full grade
   * (`settlement_bps = 10_000`), Reflector quoting `price =
   * 66_700_000_000` at `decimals = 14` (≈1 NGN = 0.000667 USD, i.e.
   * ≈1,500 NGN/USD): `ngn_owed = 10_000_000_000_000` (unchanged, full
   * bps), `fx_adjusted_total = 10_000_000_000_000 * 66_700_000_000 /
   * 10^14 = 6_670_000_000` — 667 USDC, matching ₦1,000,000 at
   * ≈1,500 NGN/USD by hand. If `total_amount` had been funded
   * assuming a slightly better rate, escrow might hol
   */
  resolve_fx_shortfall: (options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a configure_arbitration transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Configures optional on-chain arbitration parameters (`arbiter`, fee,
   * buyer/cooperative fee split, no-show bond, and ruling window) once in
   * `Status::Draft` before funds are locked (#446).
   * 
   * One-time and immutable once recorded. Commitments that do not call
   * this operate without an arbiter and pay zero arbitration storage cost.
   * 
   * **Auth**: buyer and cooperative (`require_once_each(&[&c.buyer, &c.cooperative])`).
   * **Precondition**: commitment must be in `Draft`, arbitration not yet
   * configured, and all `ArbiterConfig` bounds valid.
   * 
   * # Errors
   * 
   * - [`Error::NotInitialized`] — `initialize` has not run yet.
   * - [`Error::InvalidState`] — commitment is not in `Draft`.
   * - [`Error::ArbiterAlreadyConfigured`] — arbitration was already configured.
   * - [`Error::InvalidArbiterConfig`] — invalid fee/bond amount, `buyer_fee_bps > 10_000`, `ruling_window_secs == 0`, or `arbiter` equals `buyer` or `cooperative`.
   */
  configure_arbitration: ({config}: {config: ArbiterConfig}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a expire_dispute_window transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * The dispute-side escape hatch, same shape as
   * `expire_remainder_window`/`expire_fx_shortfall_window`:
   * permissionless, deadline-gated. If the three parties can't reach
   * the unanimous consent `resolve_dispute` requires before
   * `dispute_deadline`, this restores the pre-dispute status so the freeze
   * can't become permanent. If arbitration fees were partially or fully
   * funded without an arbiter accepting before expiry, those fees are
   * refunded to the parties who paid them (#446). While an arbiter has
   * accepted and holds an active bond (`ArbitrationPhase::Accepted`), this
   * call refuses with `Error::ArbitrationActive` until the arbiter rules,
   * the parties settle, or `forfeit_arbiter_bond` runs after
   * `ruling_deadline`.
   * 
   * Deadline-**exclusive**: `now > dispute_deadline` is required, so in
   * the deadline second itself this still refuses with
   * `DisputeWindowNotPassed` while `resolve_dispute` remains available.
   * 
   * **Auth**: none — permissionless.
   * **Precondition**: commitment must be in `Disputed`, no accepted
   * arbitration active, and `
   */
  expire_dispute_window: (options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a get_arbitration_state transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Returns the current [`ArbitrationState`] for this commitment (#446).
   * Returns an inactive state (`ArbitrationPhase::None`, zeroed amounts)
   * when no arbitration is active.
   * 
   * No auth required — read-only view, callable by anyone.
   */
  get_arbitration_state: (options?: MethodOptions) => Promise<AssembledTransaction<Result<ArbitrationState>>>

  /**
   * Construct and simulate a get_escalation_config transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Returns the configured arbiter and negotiation window, if
   * `configure_arbiter` has run (#444).
   * 
   * No auth required — read-only view, callable by anyone.
   */
  get_escalation_config: (options?: MethodOptions) => Promise<AssembledTransaction<Result<Option<EscalationConfig>>>>

  /**
   * Construct and simulate a replace_oracle_config transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Replaces a broken oracle configuration with a new one, with two-party
   * consent (issue #215). Addresses F1 (unreachable oracle) by letting the
   * buyer and cooperative substitute a working `oracle_config` before
   * `fx_resolved` is set.
   * 
   * Only legal in `Status::Delivered` while `fx_resolved` is false.
   * The new config is validated the same way `initialize` does
   * (one asset, positive age and bounded denomination). Requires buyer
   * and cooperative to co-sign. Switching provider, asset, second source or
   * TWAP discards the previous delivery quote so it cannot be priced in the
   * new units.
   */
  replace_oracle_config: ({new_config}: {new_config: OracleConfig}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a resolve_dispute_split transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Terminates a disputed commitment by dividing the remaining escrow
   * balance between the cooperative and the buyer according to an agreed
   * basis-point split (`cooperative_bps` out of `10_000`) (#443).
   * 
   * Rounding rule: the cooperative receives
   * `floor(escrow_balance * cooperative_bps / 10_000)` and the buyer
   * receives `escrow_balance - cooperative_amount`, so every remaining
   * escrow stroop is strictly conserved and any 1-stroop floor remainder
   * goes to the buyer (matching `settle`). Already-claimed advances are
   * never clawed back.
   * 
   * If arbitration fees or an arbiter no-show bond were escrowed before
   * the parties agreed to this split (#446), the fees are refunded to the
   * parties who paid them and the bond is returned to the arbiter — those
   * arbitration funds are segregated from `escrow_balance` and are never
   * folded into the split.
   * 
   * **Auth**: buyer and cooperative (`require_once_each(&[&c.buyer, &c.cooperative])`).
   * **Precondition**: commitment must be in `Disputed` and `cooperative_bps <= 10_000`.
   * **State changes**: transit
   */
  resolve_dispute_split: ({cooperative_bps}: {cooperative_bps: u32}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a expire_delivery_window transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Permissionless fallback that forfeits the escrowed funds to the buyer
   * when the cooperative never called `reclaim_on_nondelivery` and the
   * buyer's key is lost or inaccessible. Callable by anyone after
   * `delivery_deadline + remainder_window_secs` (the grace period).
   * Without this hatch, a lost buyer key would lock funds forever.
   */
  expire_delivery_window: (options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a get_member_entitlement transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * One member's entitlement, computed live from the commitment's current
   * state (#385): their share, what they have received from advances, the
   * range they are still projected to be owed, and what the contract has
   * already paid them. See [`MemberEntitlement`].
   * 
   * The figures use the contract's own payout arithmetic, so they match
   * what it pays after grade, quantity and FX adjustments rather than a
   * client's recomputation from the terms. Before delivery the projection
   * is a range bounded by the grade schedule; once delivery is attested
   * and every advance is resolved it is exact, and once the commitment has
   * ended `min == max`. The range comes from the same bounds as
   * `get_receivable_view`, widened by one unit per advance still
   * claimable for the separate floor each payment rounds with.
   * 
   * No auth required — read-only view. Never fails on account of the
   * commitment's status.
   * 
   * # Errors
   * 
   * - [`Error::NotInitialized`] — `initialize` has not run yet.
   * - [`Error::AllocationNotSet`] — no allocation has been recorded.
   * - [`Error::Mem
   */
  get_member_entitlement: ({member_hash}: {member_hash: Buffer}, options?: MethodOptions) => Promise<AssembledTransaction<Result<MemberEntitlement>>>

  /**
   * Construct and simulate a get_price_index_config transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * The configured index-linked price adjustment, if `initialize` set one
   * (#455).
   * 
   * No auth required — read-only view, callable by anyone.
   */
  get_price_index_config: (options?: MethodOptions) => Promise<AssembledTransaction<Result<Option<PriceIndexConfig>>>>

  /**
   * Construct and simulate a reclaim_on_nondelivery transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * The seller-non-delivery path: `delivery_deadline` has *strictly*
   * passed (`now > delivery_deadline`; the deadline second itself still
   * refuses with `DeliveryDeadlineNotPassed`) without `confirm_delivery`
   * ever having run. Returns whatever's currently escrowed to the buyer
   * and sets `Forfeited`.
   * 
   * Buyer-gated, not permissionless — unlike `expire_remainder_window`,
   * the beneficiary here is a specific party (the buyer) reclaiming
   * what's rightfully theirs, the same reasoning `reclaim_tranche` uses.
   * 
   * Not reachable from `Draft`: nothing's ever been escrowed at that
   * point, so there's nothing to reclaim and no real event has
   * occurred worth recording as a forfeiture. Since `lock` refuses once
   * `delivery_deadline` has passed (#277), there is also no way to reach
   * `Locked` with the delivery window already closed, so this sweep can
   * only ever fire against a window the cooperative actually had.
   */
  reclaim_on_nondelivery: (options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a claim_all_open_tranches transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Claims every currently open, unclaimed tranche in one call (#457).
   * Requires cooperative auth — once, for the whole batch.
   * 
   * Reuses `claim_tranche`'s own guards for each tranche: a tranche that
   * was never opened is skipped, an already claimed/expired tranche is
   * skipped, and a tranche whose claim window has passed fails the whole
   * call (`ClaimWindowPassed`) — atomic by Soroban transaction revert.
   * Returns `NotYetOpened` if neither tranche was ever opened, and
   * `AlreadyClaimed` if every opened tranche was already resolved.
   * 
   * # Errors
   * 
   * - `NotInitialized` — `initialize` has not run yet.
   * - `InvalidState` — the commitment is Cancelled, Forfeited or Defaulted.
   * - `NotYetOpened` — neither tranche window has ever opened.
   * - `AlreadyClaimed` — every opened tranche is already claimed or expired.
   * - `AlreadyExpired`, `ClaimWindowPassed` — per-tranche guard from
   * `claim_advance_1`/`claim_advance_2`, aborting the whole batch.
   */
  claim_all_open_tranches: (options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a configure_arbiter_panel transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Configures an optional k-of-n arbiter panel with commit-reveal voting
   * (#442). One-time, immutable, and only in `Draft`.
   * 
   * Flagging a dispute then opens three windows in a row: negotiation,
   * commit, reveal. `dispute_deadline` is pushed out to at least the end of
   * the reveal window, so the timeout cannot overtake the vote.
   * 
   * **Auth**: requires both `buyer` and `cooperative` consent.
   * 
   * # Errors
   * 
   * - [`Error::NotInitialized`] — `initialize` has not run yet.
   * - [`Error::InvalidState`] — commitment is not in `Draft`.
   * - [`Error::ArbiterAlreadyConfigured`] — a panel or a single arbiter was already configured.
   * - [`Error::InvalidArbiterConfig`] — the panel is empty, larger than
   * `MAX_PANEL_ARBITERS`, holds a duplicate or a named party, or
   * `threshold` is outside `1..=arbiters.len()`.
   * - [`Error::InvalidWindow`] — a window is `0` or above `MAX_PANEL_WINDOW_SECS`.
   */
  configure_arbiter_panel: ({config}: {config: PanelConfig}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a configure_depeg_breaker transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Agrees the optional depeg circuit breaker (#417, PRD §16.3): the
   * oracle feed for the settlement token, its peg, the deviation that
   * counts as a depeg, the longest settlement may wait in a peg hold,
   * and the loss-allocation rule applied if the hold runs out. Requires
   * both the buyer's and the cooperative's auth (two-party consent), in
   * `Draft` only, once — the rule is agreed up front, before any money
   * is escrowed, and has no setter or admin override afterwards.
   */
  configure_depeg_breaker: ({config}: {config: DepegConfig}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a expire_remainder_window transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * The buyer-default path: `remainder_deadline` has *strictly* passed
   * (`now > remainder_deadline`) with the remainder never funded — in
   * the deadline second itself this refuses with
   * `RemainderWindowNotPassed`, so the buyer's own funding window is
   * never cut short by a second. Sweeps whatever's currently escrowed
   * (the deposit, or whatever of it the cooperative hasn't already
   * claimed) to the cooperative and sets `Defaulted` — uncontested by
   * construction, so unlike `cancel`/`reassign_buyer` this needs no
   * consent from anyone.
   * 
   * Permissionless, deliberately: the outcome (sweep to cooperative)
   * doesn't depend on who calls it, only on whether the deadline has
   * passed, the same reasoning `reclaim_tranche` would use if it
   * weren't already scoped to benefit the buyer specifically. Anyone —
   * including an off-chain watcher — can trigger it once the fact of
   * the matter (deadline passed, unfunded) is true.
   * 
   * **Unreachable for a fully-prepaid commitment (#275)**: when the
   * advance bps sum to 10 000 there is no remainder, `ready_
   */
  expire_remainder_window: (options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a refresh_fx_quote_status transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Records whether settlement's FX resolution is currently blocked
   * on a stale oracle quote (#1) — the "waiting on a fresh quote"
   * signal, made readable instead of inferable only from a failed
   * `resolve_fx_shortfall` call.
   * 
   * Why this exists as its own call: Soroban rolls back every state
   * write an invocation makes when it returns `Err`, so
   * `resolve_fx_shortfall`'s `OracleStale` refusal cannot persist any
   * marker of its own — by the time a caller sees that error, nothing
   * was recorded. This probe is the write that refusal can't be: it
   * runs the same staleness check and records the answer in
   * `Commitment::fx_quote_stale`, which `get_commitment` surfaces to
   * the API/indexers/UI.
   * 
   * Sets the flag when the quote is stale (or two sources diverge, or a
   * TWAP window is too thinly covered); clears it when a fresh
   * quote is read — so the flag self-corrects the moment Reflector
   * publishes a fresh one, with no reverse transition to learn. A
   * missing quote (`OraclePriceUnavailable`) propagates as an error
   * instead of setting anything: 
   */
  refresh_fx_quote_status: (options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a consent_multi_commitment transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Consent, on this commitment's behalf, to one member being counted by
   * both this commitment and `other` at once (#391).
   * 
   * This is half of the two-party override for legitimate multi-crop
   * membership — a farmer in a maize cooperative and a separate cassava
   * cooperative is not double-counting anything. The member is only
   * admitted to the second commitment once `other` has granted the matching
   * half, so neither cooperative can unilaterally admit a member the other
   * is already counting.
   * 
   * Cooperative-gated: the membership data is the cooperative's own, the
   * same party `set_allocation` is gated on.
   */
  consent_multi_commitment: ({member_hash, other}: {member_hash: Buffer, other: string}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a extend_delivery_deadline transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Extends the delivery window by mutual consent while the commitment is
   * still pre-delivery and the original deadline has not passed. The
   * deadline is monotonic: a consent call can only add time, never revoke
   * time that was already promised to the cooperative.
   */
  extend_delivery_deadline: ({new_deadline}: {new_deadline: u64}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a flag_dispute_with_reason transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Flags a dispute with an explicit [`DisputeReason`] code (#449).
   * 
   * Same freeze semantics as [`Self::flag_dispute`], additionally recording
   * `reason` in [`DisputeContext`] so `arbiter_rule` enforces the exact
   * per-reason allowed [`RulingOutcome`] set. Passing [`DisputeReason::Grade`]
   * is rejected immediately with [`Error::GradeDisputeUseOperatorAppeals`]
   * to direct callers to the warehouse operator's grading appeals process
   * (`docs/dispute-scope.md`).
   * 
   * **Auth**: any one named party (`flagger.require_auth()`; `flagger` must
   * equal `buyer`, `cooperative`, or `warehouse_operator`).
   * 
   * # Errors
   * 
   * - [`Error::NotInitialized`] — `initialize` has not run yet.
   * - [`Error::InvalidState`] — commitment is not in a disputable status.
   * - [`Error::NotAParty`] — `flagger` is not a named party.
   * - [`Error::DisputeCapReached`] — `MAX_DISPUTE_FLAGS` lapsed disputes reached.
   * - [`Error::GradeDisputeUseOperatorAppeals`] — `reason` is `DisputeReason::Grade`.
   */
  flag_dispute_with_reason: ({flagger, reason}: {flagger: string, reason: DisputeReason}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a expire_floor_topup_window transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Permissionless buyer-default expiry when a floor-price top-up goes
   * unfunded past `floor_topup_deadline` (#451, #453).
   * 
   * Permissionless — no auth required. Strictly deadline-exclusive
   * (`now > floor_topup_deadline`). Sweeps the contract's current balance
   * to the cooperative (paying optional `caller_bounty_bps` to `caller` if
   * `Some`) and transitions `Delivered -> Defaulted`.
   * 
   * # Errors
   * 
   * - [`Error::NotInitialized`] — `initialize` has not run yet.
   * - [`Error::InvalidState`] — commitment is not in `Delivered`.
   * - [`Error::NoFloorTopup`] — no floor top-up is owed.
   * - [`Error::FloorTopupAlreadyFunded`] — floor top-up was already funded.
   * - [`Error::FloorTopupWindowNotPassed`] — `now <= floor_topup_deadline`.
   * - [`Error::InvalidBountyRecipient`] — `caller` is this escrow contract itself.
   */
  expire_floor_topup_window: ({caller}: {caller: Option<string>}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a expire_fx_shortfall_window transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * The FX-shortfall buyer-default path: `fx_shortfall_deadline` has
   * *strictly* passed (`now > fx_shortfall_deadline`; the deadline
   * second itself still refuses with `FxShortfallWindowNotPassed`) with
   * the top-up never funded. Sweeps whatever's currently
   * escrowed to the cooperative and sets `Status::Defaulted` — the
   * *same* status `expire_remainder_window`'s buyer-default already
   * uses, by explicit product decision (see module doc), which means
   * the API's existing reputation consequence (immediate permanent
   * bar) applies here with no changes needed there at all.
   * 
   * Permissionless, same reasoning as `expire_remainder_window`: the
   * outcome doesn't depend on who calls it, only on whether the
   * deadline has passed.
   */
  expire_fx_shortfall_window: (options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a expire_delivery_with_bounty transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Permissionless forfeiture fallback with optional caller bounty (#453).
   * 
   * Same guard (`now > delivery_deadline + remainder_window_secs`) and
   * terminal transition (`Forfeited`) as [`Self::expire_delivery_window`],
   * plus pays `caller_bounty_bps` of the swept balance to `caller` when
   * configured. Because the grace window gives the buyer a full
   * `remainder_window_secs` to call `reclaim_on_nondelivery` without paying
   * a bounty, keepers cannot front-run an active buyer.
   * 
   * Permissionless — no auth required.
   * 
   * # Errors
   * 
   * - [`Error::NotInitialized`] — `initialize` has not run yet.
   * - [`Error::InvalidState`] — commitment is not in `Locked`..=`ReadyForDelivery`.
   * - [`Error::DeliveryGraceWindowNotPassed`] — `now <= delivery_deadline + remainder_window_secs`.
   * - [`Error::InvalidBountyRecipient`] — `caller` is this escrow contract itself.
   */
  expire_delivery_with_bounty: ({caller}: {caller: string}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a expire_remainder_with_bounty transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Permissionless buyer-default expiry with optional caller bounty (#453).
   * 
   * Same guard and terminal transition (`ReadyForDelivery -> Defaulted`) as
   * [`Self::expire_remainder_window`], plus pays `caller_bounty_bps` of the
   * swept escrow balance to `caller` when `caller_bounty_bps > 0` (capped at
   * `MAX_CALLER_BOUNTY_BPS`). When `caller_bounty_bps == 0`, zero bounty is
   * paid and 100% of the balance goes to the cooperative — identical to
   * `expire_remainder_window`.
   * 
   * Permissionless — no auth required. The exact-boundary guard
   * (`now > remainder_deadline`) ensures a keeper can never trigger a sweep
   * before the buyer's inclusive funding window closes.
   * 
   * # Errors
   * 
   * - [`Error::NotInitialized`] — `initialize` has not run yet.
   * - [`Error::InvalidState`] — commitment is not in `ReadyForDelivery`.
   * - [`Error::RemainderAlreadyFunded`] — remainder was already funded.
   * - [`Error::RemainderWindowNotPassed`] — `now <= remainder_deadline`.
   * - [`Error::InvalidBountyRecipient`] — `caller` is this escrow contract itself.
   */
  expire_remainder_with_bounty: ({caller}: {caller: string}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

  /**
   * Construct and simulate a expire_fx_shortfall_with_bounty transaction. Returns an `AssembledTransaction` object which will have a `result` field containing the result of the simulation. If this transaction changes contract state, you will need to call `signAndSend()` on the returned object.
   * Permissionless FX-shortfall buyer-default expiry with optional caller
   * bounty (#453).
   * 
   * Same guard (`now > fx_shortfall_deadline`) and terminal transition
   * (`Delivered -> Defaulted`) as [`Self::expire_fx_shortfall_window`], plus
   * pays `caller_bounty_bps` of the swept balance to `caller` when
   * `caller_bounty_bps > 0`. Zero-bounty behavior is identical to
   * `expire_fx_shortfall_window`.
   * 
   * Permissionless — no auth required.
   * 
   * # Errors
   * 
   * - [`Error::NotInitialized`] — `initialize` has not run yet.
   * - [`Error::InvalidState`] — commitment is not in `Delivered`.
   * - [`Error::FxNotResolved`] — `resolve_fx_shortfall` has not run.
   * - [`Error::NoFxShortfall`] — resolved shortfall was zero.
   * - [`Error::FxShortfallAlreadyFunded`] — shortfall was already funded.
   * - [`Error::FxShortfallWindowNotPassed`] — `now <= fx_shortfall_deadline`.
   * - [`Error::InvalidBountyRecipient`] — `caller` is this escrow contract itself.
   */
  expire_fx_shortfall_with_bounty: ({caller}: {caller: string}, options?: MethodOptions) => Promise<AssembledTransaction<Result<void>>>

}
export class Client extends ContractClient {
  static async deploy<T = Client>(
    /** Options for initializing a Client as well as for calling a method, with extras specific to deploying. */
    options: MethodOptions &
      Omit<ContractClientOptions, "contractId"> & {
        /** The hash of the Wasm blob, which must already be installed on-chain. */
        wasmHash: Buffer | string;
        /** Salt used to generate the contract's ID. Passed through to {@link Operation.createCustomContract}. Default: random. */
        salt?: Buffer | Uint8Array;
        /** The format used to decode `wasmHash`, if it's provided as a string. */
        format?: "hex" | "base64";
      }
  ): Promise<AssembledTransaction<T>> {
    return ContractClient.deploy(null, options)
  }
  constructor(public readonly options: ContractClientOptions) {
    super(
      new ContractSpec([ "AAAABAAAAOtFcnJvcnMgcmV0dXJuZWQgYnkgY29udHJhY3QgZW50cnkgcG9pbnRzLiBFYWNoIHZhcmlhbnQgaXMgZW5jb2RlZCBhcyBhCmZpeGVkIGB1MzJgIGRpc2NyaW1pbmFudCAoYCNbY29udHJhY3RlcnJvcl1gKSBzbyB0aGUgZ2VuZXJhdGVkIGhvc3QgdmFsdWUKaXMgc3RhYmxlIGFjcm9zcyBidWlsZHMgYW5kIGNhbiBiZSBtYXRjaGVkIGJ5IG9mZi1jaGFpbiBjbGllbnRzIHdpdGhvdXQKaW5zcGVjdGluZyBzb3VyY2UuAAAAAAAAAAAFRXJyb3IAAAAAAACFAAAAAAAAABJBbHJlYWR5SW5pdGlhbGl6ZWQAAAAAAAEAAAAAAAAADk5vdEluaXRpYWxpemVkAAAAAAACAAAAAAAAAAxJbnZhbGlkU3RhdGUAAAADAAAAAAAAAApJbnZhbGlkQnBzAAAAAAAEAAAAAAAAAApaZXJvQW1vdW50AAAAAAAFAAAAAAAAAA1JbnZhbGlkV2luZG93AAAAAAAABgAAAAAAAAAMTm90WWV0T3BlbmVkAAAABwAAAAAAAAAOQWxyZWFkeUNsYWltZWQAAAAAAAgAAAAAAAAADkFscmVhZHlFeHBpcmVkAAAAAAAJAAAAAAAAABFDbGFpbVdpbmRvd1Bhc3NlZAAAAAAAAAoAAAAAAAAAFENsYWltV2luZG93Tm90UGFzc2VkAAAACwAAAJBBIHRyYW5jaGUgaXMgbmVpdGhlciBjbGFpbWVkIG5vciBleHBpcmVkIHlldCDigJQgYHNldHRsZWAgcmVmdXNlcyB0bwpydW4gdW50aWwgc29tZW9uZSByZXNvbHZlcyBpdCB2aWEgYGNsYWltX2FkdmFuY2VfKmAgb3IKYHJlY2xhaW1fYWR2YW5jZV8qYC4AAAARVHJhbmNoZVVucmVzb2x2ZWQAAAAAAAAMAAAAAAAAABZSZW1haW5kZXJBbHJlYWR5RnVuZGVkAAAAAAANAAAAeWBmdW5kX3JlbWFpbmRlcmAgY2FsbGVkIGFmdGVyIGByZW1haW5kZXJfZGVhZGxpbmVgIGhhcyAqc3RyaWN0bHkqCnBhc3NlZCDigJQgdGhlIGRlYWRsaW5lIHNlY29uZCBpdHNlbGYgaXMgc3RpbGwgaW4gdGltZS4AAAAAAAAVUmVtYWluZGVyV2luZG93UGFzc2VkAAAAAAAADgAAANhgZXhwaXJlX3JlbWFpbmRlcl93aW5kb3dgIGNhbGxlZCBhdCBvciBiZWZvcmUKYHJlbWFpbmRlcl9kZWFkbGluZWAg4oCUIHRoZSBkZWFkbGluZSBzZWNvbmQgaXRzZWxmIHN0aWxsIGJlbG9uZ3MgdG8KdGhlIGJ1eWVyJ3MgZnVuZGluZyB3aW5kb3csIHNvIGV4cGlyeSBuZWVkcyBzdHJpY3RseSBtb3JlIHRoYW4gdGhlCmRlYWRsaW5lLCBub3QgbWVyZWx5IHRoZSBkZWFkbGluZS4AAAAYUmVtYWluZGVyV2luZG93Tm90UGFzc2VkAAAADwAAAGFgY29uZmlybV9kZWxpdmVyeWAgY2FsbGVkIHdoaWxlIGBSZWFkeUZvckRlbGl2ZXJ5YCBidXQgdGhlIGJ1eWVyCmhhc24ndCBmdW5kZWQgdGhlIHJlbWFpbmRlciB5ZXQuAAAAAAAAElJlbWFpbmRlck5vdEZ1bmRlZAAAAAAAEAAAAIFgcmVjbGFpbV9vbl9ub25kZWxpdmVyeWAgY2FsbGVkIGF0IG9yIGJlZm9yZSBgZGVsaXZlcnlfZGVhZGxpbmVgIOKAlAp0aGUgZGVhZGxpbmUgc2Vjb25kIGl0c2VsZiBzdGlsbCBiZWxvbmdzIHRvIHRoZSBjb29wZXJhdGl2ZS4AAAAAAAAZRGVsaXZlcnlEZWFkbGluZU5vdFBhc3NlZAAAAAAAABEAAAAvYGNvbnRyYWN0ZWRfcXVhbnRpdHlgIHdhcyB6ZXJvIGF0IGBpbml0aWFsaXplYC4AAAAAD0ludmFsaWRRdWFudGl0eQAAAAASAAAAiGBncmFkZV9wcmljZV9icHNgIHdhcyBlbXB0eSwgb3IgY29udGFpbmVkIGFuIGVudHJ5IG92ZXIgMTBfMDAwCihhIGdyYWRlIHdvcnRoIG1vcmUgdGhhbiB0aGUgcHJlLWFncmVlZCBmdWxsIHVuaXQgcHJpY2UpIGF0CmBpbml0aWFsaXplYC4AAAAUSW52YWxpZEdyYWRlU2NoZWR1bGUAAAATAAAASGBjb25maXJtX2RlbGl2ZXJ5YCdzIGBncmFkZV9pbmRleGAgZGlkbid0IGxhbmQgaW5zaWRlCmBncmFkZV9wcmljZV9icHNgLgAAABFJbnZhbGlkR3JhZGVJbmRleAAAAAAAABQAAABoYHNldF9hbGxvY2F0aW9uYCBjYWxsZWQgYSBzZWNvbmQgdGltZSDigJQgdGhlIGFsbG9jYXRpb24gbGVkZ2VyIGlzCm9uZS10aW1lIGFuZCBpbW11dGFibGUgb25jZSByZWNvcmRlZC4AAAAUQWxsb2NhdGlvbkFscmVhZHlTZXQAAAAVAAAAYGBzZXRfYWxsb2NhdGlvbmAncyBgbWVtYmVyc2Agd2FzIGVtcHR5LCBvciB0aGUgc3VtIG9mIGV2ZXJ5CmVudHJ5J3MgYHNoYXJlX2Jwc2AgZXhjZWVkZWQgMTBfMDAwLgAAABFJbnZhbGlkQWxsb2NhdGlvbgAAAAAAABYAAAA5YGdldF9hbGxvY2F0aW9uYCBjYWxsZWQgYmVmb3JlIGBzZXRfYWxsb2NhdGlvbmAgZXZlciByYW4uAAAAAAAAEEFsbG9jYXRpb25Ob3RTZXQAAAAXAAACE1RoZSBzdXBwbGllZCBvcmFjbGUgY29uZmlnIGhhcyBvbmUgb2YgdGhlc2UgcHJvYmxlbXM6Ci0gYm90aCBhc3NldCBmaWVsZHMgYXJlIHByZXNlbnQgb3IgYm90aCBhcmUgbWlzc2luZzsKLSBgbWF4X2FnZV9zZWNzID09IDBgOiBhIHplcm8gc3RhbGVuZXNzIGJvdW5kIHdvdWxkIHJlamVjdCBldmVyeQpyZWFsIHF1b3RlLCB3aGljaCBpcyBuZXZlciB3aGF0IGEgY2FsbGVyIGFjdHVhbGx5IHdhbnRzICh0aGF0J3MKd2hhdCBsZWF2aW5nIGBvcmFjbGVfY29uZmlnYCBhcyBgTm9uZWAgaXMgZm9yKTsgb3IKLSBgZGVub21pbmF0ZWRfYW1vdW50IDw9IDBgIG9yIGA+IE1BWF9ERU5PTUlOQVRFRF9BTU9VTlRgICgjMjQ3KToKYSBub24tcG9zaXRpdmUgdmFsdWUgd291bGQgbWFrZSBgcmVzb2x2ZV9meF9zaG9ydGZhbGxgIG93ZSB0aGUKY29vcGVyYXRpdmUgbm90aGluZyBhZnRlciBhIGZ1bGwgZGVsaXZlcnksIGFuZCBhbiBvdmVyc2l6ZWQgb25lCndvdWxkIG92ZXJmbG93IGBicHNfYW1vdW50YCBhbmQgdHJhcCBhdCBzZXR0bGVtZW50LgAAAAATSW52YWxpZE9yYWNsZUNvbmZpZwAAAAAYAAAAr2BvcmFjbGVfcmF0ZWAgb3IgYHJlc29sdmVfZnhfc2hvcnRmYWxsYCBjYWxsZWQgYnV0IGBpbml0aWFsaXplYApuZXZlciBzZXQgYW4gYG9yYWNsZV9jb25maWdgIGZvciB0aGlzIGNvbW1pdG1lbnQg4oCUIHRoZSBvbmx5IHR3bwpmdW5jdGlvbnMgdGhhdCByZWFkIHRoZSBvcmFjbGUgYXQgYWxsICgjMTI0KS4AAAAAE09yYWNsZU5vdENvbmZpZ3VyZWQAAAAAGQAAAK9UaGUgY29uZmlndXJlZCBSZWZsZWN0b3Igb3JhY2xlIHJldHVybmVkIGBOb25lYCBmb3IKdGhlIGNvbmZpZ3VyZWQgYXNzZXQg4oCUIGl0IGRvZXNuJ3QgcXVvdGUgdGhhdCBhc3NldCBhdCBhbGwKKGNhbGwgdGhlIG9yYWNsZSdzIG93biBgYXNzZXRzKClgIHRvIGNoZWNrIHdoYXQgaXQgZG9lcyBxdW90ZSkuAAAAABZPcmFjbGVQcmljZVVuYXZhaWxhYmxlAAAAAAAaAAAA3VRoZSBtb3N0IHJlY2VudCBxdW90ZSBpcyBvbGRlciB0aGFuIGBvcmFjbGVfY29uZmlnLm1heF9hZ2Vfc2Vjc2AKYWxsb3dzIChQUkQgwqcxNi4zJ3Mgc3RhbGVuZXNzIGJvdW5kKSDigJQgcmVmdXNlZCByYXRoZXIgdGhhbgpyZXR1cm5lZCwgc2luY2UgYSBjYWxsZXIgc2lsZW50bHkgZ2V0dGluZyBhIHRvby1vbGQgcmF0ZSBpcyB3b3JzZQp0aGFuIGdldHRpbmcgbm8gcmF0ZSBhdCBhbGwuAAAAAAAAC09yYWNsZVN0YWxlAAAAABsAAADaYHJlc29sdmVfZnhfc2hvcnRmYWxsYCBjYWxsZWQgYSBzZWNvbmQgdGltZSDigJQgb25lLXRpbWUgYW5kCmltbXV0YWJsZSwgc2FtZSByZWFzb25pbmcgYXMgYHNldF9hbGxvY2F0aW9uYDogcmUtcmVzb2x2aW5nIGxhdGVyCmFnYWluc3QgYSBkaWZmZXJlbnQgcmF0ZSB3b3VsZCBsZXQgZWl0aGVyIHNpZGUgZ2FtZSB0aGUgbnVtYmVyCmJ5IGNob29zaW5nIHdoZW4gdG8gY2FsbCBpdC4AAAAAABFGeEFscmVhZHlSZXNvbHZlZAAAAAAAABwAAACLYGZ1bmRfZnhfc2hvcnRmYWxsYC9gZXhwaXJlX2Z4X3Nob3J0ZmFsbF93aW5kb3dgL2BzZXR0bGVgIGNhbGxlZApiZWZvcmUgYHJlc29sdmVfZnhfc2hvcnRmYWxsYCBoYXMgcnVuIGZvciBhbiBvcmFjbGUtY29uZmlndXJlZApjb21taXRtZW50LgAAAAANRnhOb3RSZXNvbHZlZAAAAAAAAB0AAABAYHNldHRsZWAgY2FsbGVkIHdoaWxlIGEgcmVzb2x2ZWQgRlggc2hvcnRmYWxsIGlzIHN0aWxsIHVuZnVuZGVkLgAAABNGeFNob3J0ZmFsbFVuZnVuZGVkAAAAAB4AAADdYGZ1bmRfZnhfc2hvcnRmYWxsYC9gZXhwaXJlX2Z4X3Nob3J0ZmFsbF93aW5kb3dgIGNhbGxlZCBidXQKYHJlc29sdmVfZnhfc2hvcnRmYWxsYCBmb3VuZCBubyBzaG9ydGZhbGwgYXQgYWxsICh0aGUgZXNjcm93ZWQKYW1vdW50IGFscmVhZHkgY292ZXJlZCB0aGUgZnJlc2gtcmF0ZS1jb252ZXJ0ZWQgb2JsaWdhdGlvbikg4oCUCnRoZXJlJ3Mgbm90aGluZyB0byBmdW5kIG9yIGV4cGlyZS4AAAAAAAANTm9GeFNob3J0ZmFsbAAAAAAAAB8AAAApYGZ1bmRfZnhfc2hvcnRmYWxsYCBjYWxsZWQgYSBzZWNvbmQgdGltZS4AAAAAAAAYRnhTaG9ydGZhbGxBbHJlYWR5RnVuZGVkAAAAIAAAAJhgZnVuZF9meF9zaG9ydGZhbGxgIGNhbGxlZCBhZnRlciBgZnhfc2hvcnRmYWxsX2RlYWRsaW5lYCBoYXMKKnN0cmljdGx5KiBwYXNzZWQg4oCUIHRvbyBsYXRlIHRvIGN1cmUsIHRob3VnaCB0aGUgZGVhZGxpbmUgc2Vjb25kCml0c2VsZiBpcyBzdGlsbCBpbiB0aW1lLgAAABdGeFNob3J0ZmFsbFdpbmRvd1Bhc3NlZAAAAAAhAAAA3WBleHBpcmVfZnhfc2hvcnRmYWxsX3dpbmRvd2AgY2FsbGVkIGF0IG9yIGJlZm9yZQpgZnhfc2hvcnRmYWxsX2RlYWRsaW5lYCDigJQgdGhlIGRlYWRsaW5lIHNlY29uZCBpdHNlbGYgc3RpbGwgYmVsb25ncwp0byB0aGUgYnV5ZXIncyBmdW5kaW5nIHdpbmRvdywgbWF0Y2hpbmcgYGZ1bmRfZnhfc2hvcnRmYWxsYCdzIG93bgppbmNsdXNpdmUgY3V0LW9mZiAoYG5vdyA+IGRlYWRsaW5lYCkuAAAAAAAAGkZ4U2hvcnRmYWxsV2luZG93Tm90UGFzc2VkAAAAAAAiAAAAqWBmbGFnX2Rpc3B1dGVgJ3MgYGZsYWdnZXJgIGFyZ3VtZW50IHdhc24ndCB0aGUgYnV5ZXIsIGNvb3BlcmF0aXZlLApvciB3YXJlaG91c2Ugb3BlcmF0b3Ig4oCUIG9ubHkgYSBuYW1lZCBwYXJ0eSB0byB0aGUgZGVhbCBjYW4gZmxhZwpvbmUsIG5vdCBhbiBhcmJpdHJhcnkgdGhpcmQgYWRkcmVzcy4AAAAAAAAJTm90QVBhcnR5AAAAAAAAIwAAAHlgZXhwaXJlX2Rpc3B1dGVfd2luZG93YCBjYWxsZWQgYXQgb3IgYmVmb3JlIGBkaXNwdXRlX2RlYWRsaW5lYCDigJQgdGhlCmRlYWRsaW5lIHNlY29uZCBpdHNlbGYgaXMgc3RpbGwgaW5zaWRlIHRoZSBmcmVlemUuAAAAAAAAFkRpc3B1dGVXaW5kb3dOb3RQYXNzZWQAAAAAACQAAACuYGluaXRpYWxpemVgJ3MgYGdyYWRlX3ByaWNlX2Jwc2AgaGVsZCBtb3JlIHRoYW4KYE1BWF9HUkFERV9FTlRSSUVTYCBlbnRyaWVzIOKAlCBsb25nZXIgdGhhbiBhbnkgcmVhbCBncmFkaW5nCnNjaGVkdWxlIG5lZWRzLCBhbmQgdW5ib3VuZGVkIHdvcmsgdGhlIGNvbnRyYWN0IHNob3VsZG4ndCBhY2NlcHQuAAAAAAAUR3JhZGVTY2hlZHVsZVRvb0xvbmcAAAAlAAAAs2BzZXRfYWxsb2NhdGlvbmAncyBgbWVtYmVyc2AgaGVsZCBtb3JlIHRoYW4KYE1BWF9BTExPQ0FUSU9OX01FTUJFUlNgIGVudHJpZXMg4oCUIGJleW9uZCB0aGUgUFJEJ3Mgc3BlY2lmaWVkCmNvb3BlcmF0aXZlIHNjYWxlLCBhbmQgdW5ib3VuZGVkIHN0b3JhZ2UgdGhlIGNvbnRyYWN0IHNob3VsZG4ndAphY2NlcHQuAAAAABJBbGxvY2F0aW9uVG9vTGFyZ2UAAAAAACYAAADIYGluaXRpYWxpemVgJ3MgYHRvdGFsX2Ftb3VudGAgZXhjZWVkZWQgYE1BWF9UT1RBTF9BTU9VTlRgCihgaTEyODo6TUFYIC8gMTBfMDAwYCkg4oCUIGEgY29tbWl0bWVudCB3aG9zZSBgYnBzX2Ftb3VudGAgYXJpdGhtZXRpYwp3b3VsZCBvdmVyZmxvdywgYW5kIHRoZXJlZm9yZSBvbmUgdGhhdCBjb3VsZCBuZXZlciBiZSBsb2NrZWQgb3IKc2V0dGxlZC4AAAAOQW1vdW50VG9vTGFyZ2UAAAAAACcAAACIVGhlIGNvbmZpZ3VyZWQgUmVmbGVjdG9yIG9yYWNsZSByZXR1cm5lZCBhIHplcm8gb3IgbmVnYXRpdmUgcHJpY2U7Cm5vbi1wb3NpdGl2ZSBleGNoYW5nZSByYXRlcyBjYW5ub3QgcHJvZHVjZSBhIHZhbGlkIHNldHRsZW1lbnQgYW1vdW50LgAAABJPcmFjbGVQcmljZUludmFsaWQAAAAAACgAAABnYGV4cGlyZV9kZWxpdmVyeV93aW5kb3dgIGNhbGxlZCBiZWZvcmUgYGRlbGl2ZXJ5X2RlYWRsaW5lICsKcmVtYWluZGVyX3dpbmRvd19zZWNzYCBoYXMgc3RyaWN0bHkgcGFzc2VkLgAAAAAcRGVsaXZlcnlHcmFjZVdpbmRvd05vdFBhc3NlZAAAACkAAABYYGZsYWdfZGlzcHV0ZWAgY2FsbGVkIGFmdGVyIHRoZSBwZXItY29tbWl0bWVudCBgTUFYX0RJU1BVVEVfRkxBR1NgCmNhcCBoYXMgYmVlbiByZWFjaGVkLgAAABFEaXNwdXRlQ2FwUmVhY2hlZAAAAAAAACoAAABmYGNvbmZpcm1fZGVsaXZlcnlgIGNhbGxlZCBhZnRlciBgZGVsaXZlcnlfZGVhZGxpbmVgIGhhcyAqc3RyaWN0bHkqCnBhc3NlZCAoYG5vdyA+IGRlbGl2ZXJ5X2RlYWRsaW5lYCkuAAAAAAAWRGVsaXZlcnlEZWFkbGluZVBhc3NlZAAAAAAAKwAAAIxUaGUgb3JhY2xlIGNvbnZlcnNpb24ncyBudW1lcmF0b3Igb3IgZGVjaW1hbCBkaXZpc29yIGNhbm5vdCBiZQpyZXByZXNlbnRlZCBhcyBhbiBgaTEyOGA7IHNldHRsZW1lbnQgbXVzdCBub3QgdHJhcCBvbiB1bnVzYWJsZSBvcmFjbGUKdmFsdWVzLgAAABpPcmFjbGVDb252ZXJzaW9uT3V0T2ZSYW5nZQAAAAAALAAAAItUaGUgY29uZmlndXJlZCBSZWZsZWN0b3Igb3JhY2xlIHJldHVybmVkIGEgcXVvdGUgdGltZXN0YW1wIGxhdGVyIHRoYW4KdGhlIGN1cnJlbnQgbGVkZ2VyIHRpbWVzdGFtcDsgZnV0dXJlIHF1b3RlcyBjYW5ub3Qgc2F0aXNmeSBmcmVzaG5lc3MuAAAAABdPcmFjbGVUaW1lc3RhbXBJbkZ1dHVyZQAAAAAtAAAAp1RoZSBjb25maWd1cmVkIG9yYWNsZSBjb250cmFjdCBjb3VsZCBub3QgYW5zd2VyIGF0IGFsbCAoIzI0NSk6IHRoZQpjcm9zcy1jb250cmFjdCBgbGFzdHByaWNlYCBvciBgZGVjaW1hbHNgIGNhbGwgZmFpbGVkIGluIGEgd2F5IHRoZQpob3N0IGxldHMgdGhlIGNhbGxlciByZWNvdmVyIGZyb20uAAAAABFPcmFjbGVVbmF2YWlsYWJsZQAAAAAAAC4AAACuYGxvY2tgIGNhbGxlZCBhZnRlciBgZGVsaXZlcnlfZGVhZGxpbmVgIGhhcyAqc3RyaWN0bHkqIHBhc3NlZCAoYG5vdwo+IGRlbGl2ZXJ5X2RlYWRsaW5lYCkg4oCUIHRoZSBkZWFkbGluZSBzZWNvbmQgaXRzZWxmIGlzIHN0aWxsIGluIHRpbWUsCm1hdGNoaW5nIGV2ZXJ5IG90aGVyIGRlYWRsaW5lIGhlcmUuAAAAAAAZTG9ja0FmdGVyRGVsaXZlcnlEZWFkbGluZQAAAAAAAC8AAABaYGV4dGVuZF9kZWxpdmVyeV9kZWFkbGluZWAgd2FzIGFza2VkIHRvIG1vdmUgdGhlIGRlYWRsaW5lIGJhY2t3YXJkcwpvciBsZWF2ZSBpdCB1bmNoYW5nZWQuAAAAAAAbRGVsaXZlcnlEZWFkbGluZU5vdEV4dGVuZGVkAAAAADAAAACKYGZsYWdfZGlzcHV0ZWAgKHdpdGggYW4gYGV2aWRlbmNlX2hhc2hgKSBvciBgYWRkX2V2aWRlbmNlYCB3b3VsZCBleGNlZWQKYE1BWF9ESVNQVVRFX0VWSURFTkNFYCBhbmNob3JlZCBoYXNoZXMgZm9yIHRoaXMgY29tbWl0bWVudCAoIzQ0NSkuAAAAAAASRXZpZGVuY2VDYXBSZWFjaGVkAAAAAAAxAAAAgWBjb25maWd1cmVfYXJiaXRyYXRpb25gIG9yIGBjb25maWd1cmVfYXJiaXRlcmAgY2FsbGVkIGEgc2Vjb25kIHRpbWUg4oCUCnRlcm1zIGFyZSBvbmUtdGltZSBhbmQgaW1tdXRhYmxlIG9uY2UgZml4ZWQgKCM0NDQsICM0NDYpLgAAAAAAABhBcmJpdGVyQWxyZWFkeUNvbmZpZ3VyZWQAAAAyAAAAV0FuIGFyYml0cmF0aW9uIG9yIGVzY2FsYXRpb24gbWV0aG9kIHdhcyBjYWxsZWQgd2l0aCBubyBhcmJpdGVyCmNvbmZpZ3VyZWQgKCM0NDQsICM0NDYpLgAAAAAUQXJiaXRlck5vdENvbmZpZ3VyZWQAAAAzAAACDmBjb25maWd1cmVfYXJiaXRyYXRpb25gIHJlY2VpdmVkIGludmFsaWQgcGFyYW1ldGVyczogbmVnYXRpdmUgb3IKb3ZlcnNpemVkIGBmZWVfYW1vdW50YCAvIGBib25kX2Ftb3VudGAgKGA+IE1BWF9UT1RBTF9BTU9VTlRgKSwKYGJ1eWVyX2ZlZV9icHMgPiAxMF8wMDBgLCBgcnVsaW5nX3dpbmRvd19zZWNzID09IDBgLCBvciBgYXJiaXRlcmAKZXF1YWwgdG8gYGJ1eWVyYCBvciBgY29vcGVyYXRpdmVgICgjNDQ2KS4gQWxzbyByZXR1cm5lZCBieQpgY29uZmlndXJlX2FyYml0ZXJgIC8gYGNvbmZpZ3VyZV9hcmJpdGVyX3BhbmVsYCBmb3IgYW4gYXJiaXRlciB3aG8gaXMgYQpwYXJ0eSwgYSBwYW5lbCB0aGF0IGlzIGVtcHR5LCB0b28gbGFyZ2Ugb3IgaGFzIGR1cGxpY2F0ZXMsIG9yIGEKdGhyZXNob2xkIG91dHNpZGUgYDEuLj1hcmJpdGVycy5sZW4oKWA7IGFuZCBieSBgcmVhc3NpZ25fYnV5ZXJgIC8KYHJlYXNzaWduX29wZXJhdG9yYCB3aGVuIHRoZSBpbmNvbWluZyBwYXJ0eSBpcyBhbiBhcmJpdGVyICgjNDQxLCAjNDQyKS4AAAAAABRJbnZhbGlkQXJiaXRlckNvbmZpZwAAADQAAACHYGZ1bmRfYXJiaXRlcl9mZWVgIGNhbGxlZCBieSBhIHBhcnR5IHdob3NlIHNoYXJlIGlzIGFscmVhZHkgZnVuZGVkLCBvcgphZnRlciB0aGUgZnVsbCBhcmJpdHJhdGlvbiBmZWUgaGFzIGFscmVhZHkgYmVlbiBlc2Nyb3dlZCAoIzQ0NikuAAAAABdBcmJpdGVyRmVlQWxyZWFkeUZ1bmRlZAAAAAA1AAAAY2BhY2NlcHRfYXJiaXRyYXRpb25gIGNhbGxlZCBiZWZvcmUgYm90aCBwYXJ0aWVzJyBzaGFyZXMgb2YgdGhlIGFyYml0ZXIKZmVlIGhhdmUgYmVlbiBmdW5kZWQgKCM0NDYpLgAAAAATQXJiaXRlckZlZU5vdEZ1bmRlZAAAAAA2AAAAZWBhY2NlcHRfYXJiaXRyYXRpb25gIGNhbGxlZCB3aGVuIHRoZSBhcmJpdGVyIGhhcyBhbHJlYWR5IGFjY2VwdGVkIGFuZApwb3N0ZWQgdGhlIG5vLXNob3cgYm9uZCAoIzQ0NikuAAAAAAAAGkFyYml0cmF0aW9uQWxyZWFkeUFjY2VwdGVkAAAAAAA3AAAAZmBhcmJpdGVyX3J1bGVfc3BsaXRgIG9yIGBmb3JmZWl0X2FyYml0ZXJfYm9uZGAgY2FsbGVkIHdoZW4gbm8gYXJiaXRlcgpoYXMgYWNjZXB0ZWQgdGhlIGRpc3B1dGUgKCM0NDYpLgAAAAAAFkFyYml0cmF0aW9uTm90QWNjZXB0ZWQAAAAAADgAAAChYGFyYml0ZXJfcnVsZV9zcGxpdGAgY2FsbGVkIHN0cmljdGx5IGFmdGVyIGBydWxpbmdfZGVhZGxpbmVgIOKAlCB0aGUKYXJiaXRlcidzIHJ1bGluZyB3aW5kb3cgaGFzIGNsb3NlZCBhbmQgdGhlIGJvbmQgaXMgc3ViamVjdCB0bwpgZm9yZmVpdF9hcmJpdGVyX2JvbmRgICgjNDQ2KS4AAAAAAAASUnVsaW5nV2luZG93UGFzc2VkAAAAAAA5AAAAkGBmb3JmZWl0X2FyYml0ZXJfYm9uZGAgY2FsbGVkIGF0IG9yIGJlZm9yZSBgcnVsaW5nX2RlYWRsaW5lYCDigJQgdGhlCmRlYWRsaW5lIHNlY29uZCBpdHNlbGYgc3RpbGwgYmVsb25ncyB0byB0aGUgYXJiaXRlcidzIHJ1bGluZyB3aW5kb3cgKCM0NDYpLgAAABVSdWxpbmdXaW5kb3dOb3RQYXNzZWQAAAAAAAA6AAAA/WBleHBpcmVfZGlzcHV0ZV93aW5kb3dgIGNhbGxlZCB3aGlsZSBhbiBhY2NlcHRlZCBhcmJpdHJhdGlvbiBob2xkcyBhbgphY3RpdmUgYXJiaXRlciBib25kIOKAlCB0aGUgYXJiaXRyYXRpb24gbXVzdCBjb25jbHVkZSB2aWEKYGFyYml0ZXJfcnVsZV9zcGxpdGAsIHBhcnR5IHNldHRsZW1lbnQgKGByZXNvbHZlX2Rpc3B1dGVgIC8KYHJlc29sdmVfZGlzcHV0ZV9zcGxpdGApLCBvciBgZm9yZmVpdF9hcmJpdGVyX2JvbmRgIGZpcnN0ICgjNDQ2KS4AAAAAAAARQXJiaXRyYXRpb25BY3RpdmUAAAAAAAA7AAAAtWBjb25maWd1cmVfeWllbGRgIGNhbGxlZCBhIHNlY29uZCB0aW1lIOKAlCB0aGUgeWllbGQgc3RyYXRlZ3ksIGl0cwpkaXN0cmlidXRpb24gcG9saWN5IGFuZCBpdHMgbG9zcy1iZWFyZXIgcnVsZSBhcmUgb25lLXRpbWUgYW5kIGltbXV0YWJsZQpvbmNlIGFncmVlZCBpbiBgRHJhZnRgICgjNDI5LCAjNDMwLCAjNDMxKS4AAAAAAAAWWWllbGRBbHJlYWR5Q29uZmlndXJlZAAAAAAAPAAAAGFBIHlpZWxkLW9ubHkgbWV0aG9kIChgcmV0cnlfd2l0aGRyYXdhbGApIHdhcyBjYWxsZWQgb24gYSBjb21taXRtZW50CndpdGggbm8gYFlpZWxkQ29uZmlnYCAoIzQzMSkuAAAAAAAAEllpZWxkTm90Q29uZmlndXJlZAAAAAAAPQAAANFgY29uZmlndXJlX3lpZWxkYCByZWNlaXZlZCBpbnZhbGlkIHBhcmFtZXRlcnM6IGBtYXhfdXRpbGlzYXRpb25fYnBzYApvdXRzaWRlIGAxLi49MTBfMDAwYCwgYSBgWWllbGRSZWNpcGllbnQ6OlNwbGl0YCBzaGFyZSBvdmVyIDEwXzAwMCBicHMsCm9yIGEgYHBvb2xgIGVxdWFsIHRvIHRoZSBzZXR0bGVtZW50IHRva2VuIG9yIHRvIHRoaXMgY29udHJhY3QgKCM0MjkpLgAAAAAAABJJbnZhbGlkWWllbGRDb25maWcAAAAAAD4AAACNYHJldHJ5X3dpdGhkcmF3YWxgIGNhbGxlZCB3aXRoIG5vdGhpbmcgdG8gcmV0cnk6IG5vIHBlbmRpbmcgcGF5b3V0IGlzCnF1ZXVlZCBhbmQgbm8gZnVuZHMgb2YgYSB0ZXJtaW5hbCBjb21taXRtZW50IHJlbWFpbiBpbiB0aGUgcG9vbCAoIzQzMSkuAAAAAAAAE05vUGVuZGluZ1dpdGhkcmF3YWwAAAAAPwAAAIxgYXNzaWduX3JlY2VpdmFibGVgIGNhbGxlZCB3aGlsZSBhbiBhc3NpZ25tZW50IGlzIGFscmVhZHkgb24gcmVjb3JkIOKAlApyZXZva2UgaXQgKHdpdGggdGhlIGxlbmRlcidzIGNvbnNlbnQpIGJlZm9yZSBhc3NpZ25pbmcgYWdhaW4gKCM0MzIpLgAAABlSZWNlaXZhYmxlQWxyZWFkeUFzc2lnbmVkAAAAAAAAQAAAAEpgcmV2b2tlX3JlY2VpdmFibGVgIGNhbGxlZCB3aXRoIG5vIHJlY2VpdmFibGUgYXNzaWdubWVudCBvbiByZWNvcmQgKCM0MzIpLgAAAAAAFVJlY2VpdmFibGVOb3RBc3NpZ25lZAAAAAAAAEEAAAB7YGFzc2lnbl9yZWNlaXZhYmxlYCByZWNlaXZlZCBhbiBgYW1vdW50X2NhcGAgb3V0c2lkZQpgMS4uPU1BWF9UT1RBTF9BTU9VTlRgLCBvciBhIGBsZW5kZXJgIGVxdWFsIHRvIHRoZSBjb29wZXJhdGl2ZSAoIzQzMikuAAAAABFJbnZhbGlkUmVjZWl2YWJsZQAAAAAAAEIAAAB4YGluaXRpYWxpemVgJ3MgYHByaWNlX2luZGV4X2NvbmZpZ2Agd2FzIGBTb21lYCB3aXRoCmBtYXhfYWdlX3NlY3MgPT0gMGAgb3IgYSBgcGFydGljaXBhdGlvbl9icHNgL2BiYW5kX2Jwc2Agb3ZlcgoxMF8wMDAuAAAAF0ludmFsaWRQcmljZUluZGV4Q29uZmlnAAAAAEMAAADJYGVzY2FsYXRlX2Rpc3B1dGVgIG9yIGBhcmJpdGVyX3J1bGVgIGNhbGxlZCBhdCBvciBiZWZvcmUKYGVzY2FsYXRpb25fZGVhZGxpbmVgIChgbm93IDw9IGVzY2FsYXRpb25fZGVhZGxpbmVgKTogdGhlIG5lZ290aWF0aW9uCndpbmRvdyBpcyBzdGlsbCBvcGVuIGFuZCBhcmJpdGVyIGF1dGhvcml0eSBvcGVucyBzdHJpY3RseSBhZnRlciBpdAooIzQ0NCkuAAAAAAAAGk5lZ290aWF0aW9uV2luZG93Tm90UGFzc2VkAAAAAABEAAAAY2Blc2NhbGF0ZV9kaXNwdXRlYCBjYWxsZWQgd2hlbiB0aGUgYWN0aXZlIGRpc3B1dGUgaGFzIGFscmVhZHkgYmVlbgplc2NhbGF0ZWQgdG8gdGhlIGFyYml0ZXIgKCM0NDQpLgAAAAAXRGlzcHV0ZUFscmVhZHlFc2NhbGF0ZWQAAAAARQAAAOhgZmxhZ19kaXNwdXRlX3dpdGhfcmVhc29uYCBjYWxsZWQgd2l0aCBgRGlzcHV0ZVJlYXNvbjo6R3JhZGVgOiBwZXIKYGRvY3MvZGlzcHV0ZS1zY29wZS5tZGAsIGdyYWRlIGRpc3B1dGVzIGFyZSBhZGp1ZGljYXRlZCBleGNsdXNpdmVseQp0aHJvdWdoIHRoZSB3YXJlaG91c2Ugb3BlcmF0b3IncyBncmFkaW5nIGFwcGVhbHMgcHJvY2Vzcywgbm90IG9uLWNoYWluCmVzY3JvdyBhcmJpdHJhdGlvbiAoIzQ0OSkuAAAAHkdyYWRlRGlzcHV0ZVVzZU9wZXJhdG9yQXBwZWFscwAAAAAARgAAAHFgYXJiaXRlcl9ydWxlYCByZXF1ZXN0ZWQgYSBgUnVsaW5nT3V0Y29tZWAgdGhhdCBpcyBub3QgcGVybWl0dGVkIGZvcgp0aGUgYWN0aXZlIGRpc3B1dGUncyBgRGlzcHV0ZVJlYXNvbmAgKCM0NDkpLgAAAAAAABhEaXNhbGxvd2VkRGlzcHV0ZU91dGNvbWUAAABHAAAAmGBpbml0aWFsaXplX3JvbGxvdmVyYCBjYWxsZWQgd2l0aCBhIGBwcmV2aW91c19lc2Nyb3dgIHRoYXQgaXMKc2VsZi1yZWZlcmVudGlhbCwgdW5pbml0aWFsaXplZCwgdW5yZWFjaGFibGUsIG9yIG5vdCBpbiB0ZXJtaW5hbApgU3RhdHVzOjpTZXR0bGVkYCAoIzQ1MCkuAAAAFVByZWRlY2Vzc29yTm90U2V0dGxlZAAAAAAAAEgAAACFYGluaXRpYWxpemVfcm9sbG92ZXJgIGNhbGxlZCB3aXRoIGEgYGJ1eWVyYCBvciBgY29vcGVyYXRpdmVgIHRoYXQgZG9lcwpub3QgbWF0Y2ggdGhlIHNldHRsZWQgcHJlZGVjZXNzb3IgY29tbWl0bWVudCdzIHBhcnRpZXMgKCM0NTApLgAAAAAAABVSb2xsb3ZlclBhcnR5TWlzbWF0Y2gAAAAAAABJAAAAVWBpbml0aWFsaXplYCdzIGBmbG9vcl9wcmljZV9wZXJfdW5pdGAgd2FzIG5lZ2F0aXZlIG9yIGV4Y2VlZGVkCmB0b3RhbF9hbW91bnRgICgjNDUxKS4AAAAAAAARSW52YWxpZEZsb29yUHJpY2UAAAAAAABKAAAAXGBzZXR0bGVgIGNhbGxlZCB3aGlsZSBhIGNvbXB1dGVkIGZsb29yLXByaWNlIHRvcC11cCBoYXMgbm90IGJlZW4KZnVuZGVkIGJ5IHRoZSBidXllciAoIzQ1MSkuAAAAEkZsb29yVG9wdXBVbmZ1bmRlZAAAAAAASwAAAINgZnVuZF9mbG9vcl90b3B1cGAgb3IgYGV4cGlyZV9mbG9vcl90b3B1cF93aW5kb3dgIGNhbGxlZCB3aGVuIG5vCmZsb29yLXByaWNlIHRvcC11cCBpcyByZXF1aXJlZCAoYGZsb29yX3RvcHVwX2Ftb3VudCA9PSAwYCkgKCM0NTEpLgAAAAAMTm9GbG9vclRvcHVwAAAATAAAAHVgZnVuZF9mbG9vcl90b3B1cGAgb3IgYGV4cGlyZV9mbG9vcl90b3B1cF93aW5kb3dgIGNhbGxlZCBhZnRlciB0aGUKZmxvb3ItcHJpY2UgdG9wLXVwIGhhcyBhbHJlYWR5IGJlZW4gZnVuZGVkICgjNDUxKS4AAAAAAAAXRmxvb3JUb3B1cEFscmVhZHlGdW5kZWQAAAAATQAAAGZgZnVuZF9mbG9vcl90b3B1cGAgY2FsbGVkIHN0cmljdGx5IGFmdGVyIGBmbG9vcl90b3B1cF9kZWFkbGluZWAKKGBub3cgPiBmbG9vcl90b3B1cF9kZWFkbGluZWApICgjNDUxKS4AAAAAABZGbG9vclRvcHVwV2luZG93UGFzc2VkAAAAAABOAAAAbmBleHBpcmVfZmxvb3JfdG9wdXBfd2luZG93YCBjYWxsZWQgYXQgb3IgYmVmb3JlIGBmbG9vcl90b3B1cF9kZWFkbGluZWAKKGBub3cgPD0gZmxvb3JfdG9wdXBfZGVhZGxpbmVgKSAoIzQ1MSkuAAAAAAAZRmxvb3JUb3B1cFdpbmRvd05vdFBhc3NlZAAAAAAAAE8AAADCYGNhbmNlbF93aXRoX3Vud2luZGAgcmVjZWl2ZWQgaW52YWxpZCB1bndpbmQgdGVybXMg4oCUIGUuZy4KYFJlcGFpZEJ5RGF0ZWAgbm90IHN0cmljdGx5IGluIHRoZSBmdXR1cmUgKGBkYXRlIDw9IG5vd2ApLCBvcgpgT2Zmc2V0QWdhaW5zdFN1Y2Nlc3NvcmAgcG9pbnRpbmcgYXQgdGhpcyBlc2Nyb3cgY29udHJhY3QgaXRzZWxmICgjNDUyKS4AAAAAABJJbnZhbGlkVW53aW5kVGVybXMAAAAAAFAAAABLYGluaXRpYWxpemVgJ3MgYGNhbGxlcl9ib3VudHlfYnBzYCBleGNlZWRlZCBgTUFYX0NBTExFUl9CT1VOVFlfQlBTYAooIzQ1MykuAAAAABNJbnZhbGlkQ2FsbGVyQm91bnR5AAAAAFEAAABqQSBib3VudHktZW5hYmxlZCBleHBpcnkgY2FsbCB3YXMgcGFzc2VkIHRoaXMgZXNjcm93IGNvbnRyYWN0J3Mgb3duCmFkZHJlc3MgYXMgdGhlIGJvdW50eSByZWNpcGllbnQgKCM0NTMpLgAAAAAAFkludmFsaWRCb3VudHlSZWNpcGllbnQAAAAAAFIAAABrYGV4cGlyZV9kcmFmdGAgY2FsbGVkIG9uIGEgY29tbWl0bWVudCBpbml0aWFsaXplZCB3aXRob3V0IGEgZHJhZnQKZXhwaXJ5IChgZHJhZnRfZXhwaXJ5X3NlY3MgPT0gMGApICgjNDU0KS4AAAAAEURyYWZ0RXhwaXJ5Tm90U2V0AAAAAAAAUwAAAFVgZXhwaXJlX2RyYWZ0YCBjYWxsZWQgYXQgb3IgYmVmb3JlIGBkcmFmdF9kZWFkbGluZWAKKGBub3cgPD0gZHJhZnRfZGVhZGxpbmVgKSAoIzQ1NCkuAAAAAAAAD0RyYWZ0Tm90RXhwaXJlZAAAAABUAAAAcGBsb2NrYCBjYWxsZWQgc3RyaWN0bHkgYWZ0ZXIgYGRyYWZ0X2RlYWRsaW5lYCAoYG5vdyA+IGRyYWZ0X2RlYWRsaW5lYAp3aGVuIGEgZHJhZnQgZXhwaXJ5IGlzIGNvbmZpZ3VyZWQpICgjNDU0KS4AAAAMRHJhZnRFeHBpcmVkAAAAVQAAAJtgdHJhbnNmZXJfYnV5ZXJgIHdhcyBhc2tlZCB0byBtb3ZlIHRoZSBwb3NpdGlvbiB0byBhbiBhZGRyZXNzIHRoZQpjb29wZXJhdGl2ZSBoYXMgbm90IGFwcHJvdmVkIHdpdGggYHNldF9idXllcl9hcHByb3ZhbGAsIG9yIHdob3NlCmFwcHJvdmFsIGl0IGhhcyByZXZva2VkLgAAAAAQQnV5ZXJOb3RBcHByb3ZlZAAAAFYAAACFYGxvY2tgIGNvdWxkIG5vdCBwdXQgdGhlIGF0dGFjaGVkIGNvdmVyIGluIGZvcmNlOiBpdHMgcHJvdmlkZXIgaGFzIG5vdApmdW5kZWQgaXQsIGl0cyBzZWFzb24gaXMgb3Zlciwgb3IgdGhlIHByZW1pdW0gdHJhbnNmZXIgZmFpbGVkLgAAAAAAABFDb3Zlck5vdEFjdGl2YXRlZAAAAAAAAFcAAACDYGFkZF90cmFuY2hlYCBjYWxsZWQgd2hlbiB0aGUgY29tbWl0bWVudCBhbHJlYWR5IGhhcyBbYE1BWF9UUkFOQ0hFU2BdCnRyYW5jaGVzICh0aGUgdHdvIGZpeGVkIHRyYW5jaGVzIHBsdXMgdGhlIGV4dHJhIG9uZXMpICgjNDQwKS4AAAAAEVRyYW5jaGVDYXBSZWFjaGVkAAAAAAAAWAAAAHtBIHRyYW5jaGUgaW5kZXggcGFzc2VkIHRvIGBhZGRfdHJhbmNoZWAncyBkb3duc3RyZWFtIGNhbGxlcnMgb3IgdG8KYGNsYWltX2FkdmFuY2VgL2ByZWNsYWltX2FkdmFuY2VgIGRvZXMgbm90IGV4aXN0ICgjNDQwKS4AAAAADkludmFsaWRUcmFuY2hlAAAAAABZAAAAgmBjb25maWd1cmVfZGVwZWdfYnJlYWtlcmAgY2FsbGVkIGEgc2Vjb25kIHRpbWUg4oCUIHRoZSBkZXBlZyBjaXJjdWl0CmJyZWFrZXIgaXMgYWdyZWVkIG9uY2UsIGluIGBEcmFmdGAsIGFuZCBuZXZlciBjaGFuZ2VkICgjNDE3KS4AAAAAABZEZXBlZ0FscmVhZHlDb25maWd1cmVkAAAAAABaAAABR2Bjb25maWd1cmVfZGVwZWdfYnJlYWtlcmAgcmVjZWl2ZWQgaW52YWxpZCBwYXJhbWV0ZXJzOiBub3QgZXhhY3RseQpvbmUgYXNzZXQgc2VsZWN0b3IsIGBtYXhfYWdlX3NlY3MgPT0gMGAsIGBwZWdfcHJpY2UgPD0gMGAsCmBkZXBlZ190aHJlc2hvbGRfYnBzYCBvdXRzaWRlIGAxLi49MTBfMDAwYCwgYG1heF9ob2xkX3NlY3NgIG91dHNpZGUKYDEuLj1NQVhfUEVHX0hPTERfU0VDU2AsIG9yIGBidXllcl9sb3NzX3NoYXJlX2JwcyA+IDEwXzAwMGAsIG9yIGFuCm9yYWNsZSBhZGRyZXNzIHRoYXQgaXMgdGhlIHNldHRsZW1lbnQgdG9rZW4gb3IgdGhpcyBlc2Nyb3cgKCM0MTcpLgAAAAASSW52YWxpZERlcGVnQ29uZmlnAAAAAABbAAAAU2BjaGVja19wZWdgIGNhbGxlZCBvbiBhIGNvbW1pdG1lbnQgd2l0aCBubyBkZXBlZyBjaXJjdWl0IGJyZWFrZXIKY29uZmlndXJlZCAoIzQxNykuAAAAABJEZXBlZ05vdENvbmZpZ3VyZWQAAAAAAFwAAADZYHNldHRsZWAgY2FsbGVkIHdoaWxlIGEgcGVnIGhvbGQgaXMgb3BlbiAoYG5vdyA8PSBleHBpcmVzX2F0YCk6IHRoZQpzZXR0bGVtZW50IHRva2VuIGlzIG9mZiBpdHMgcGVnIGFuZCB0aGUgYWdyZWVkIGhvbGQgaGFzIG5vdCB5ZXQgcnVuCm91dC4gV2FpdCBmb3IgYGNoZWNrX3BlZ2AgdG8gcmVjb3JkIGEgcmVjb3ZlcnksIG9yIGZvciB0aGUgaG9sZCB0bwpleHBpcmUgKCM0MTcpLgAAAAAAAA1QZWdIb2xkQWN0aXZlAAAAAAAAXQAAAN9gc2V0dGxlYCByZWFkIHRoZSBzZXR0bGVtZW50IHRva2VuJ3MgcHJpY2Ugb3V0c2lkZSB0aGUgYWdyZWVkIGRlcGVnCmJhbmQgYW5kIG5vIHBlZyBob2xkIGhhcyBiZWVuIG9wZW5lZCB5ZXQuIENhbGwgYGNoZWNrX3BlZ2AgdG8gb3Blbgp0aGUgaG9sZDsgdGhpcyBlcnJvciBjYW5ub3QgcmVjb3JkIGl0IGl0c2VsZiwgc2luY2UgYSBmYWlsZWQgY2FsbAp3cml0ZXMgbm90aGluZyAoIzQxNykuAAAAAA1EZXBlZ0RldGVjdGVkAAAAAAAAXgAAAIhBIGBSdWxpbmdPdXRjb21lOjpTZXR0bGVBc0F0dGVzdGVkYCB3YXMgcmVxdWVzdGVkIGZvciBhIGRpc3B1dGUgZmxhZ2dlZApiZWZvcmUgYERlbGl2ZXJlZGA6IHRoZXJlIGlzIG5vIGF0dGVzdGF0aW9uIHRvIHNldHRsZSBvbiAoIzQ0MSkuAAAAE0RlbGl2ZXJ5Tm90QXR0ZXN0ZWQAAAAAXwAAAGtgY29tbWl0X3BhbmVsX3ZvdGVgIG9yIGByZXZlYWxfcGFuZWxfdm90ZWAgY2FsbGVkIGJ5IGFuIGFkZHJlc3MgdGhhdCBpcwpub3Qgb24gdGhlIGNvbmZpZ3VyZWQgcGFuZWwgKCM0NDIpLgAAAAAQTm90QVBhbmVsQXJiaXRlcgAAAGAAAAA6YGNvbW1pdF9wYW5lbF92b3RlYCBjYWxsZWQgYWZ0ZXIgYGNvbW1pdF9kZWFkbGluZWAgKCM0NDIpLgAAAAAAEVBhbmVsQ29tbWl0Q2xvc2VkAAAAAAAAYQAAAFlUaGUgYXJiaXRlciBoYXMgYWxyZWFkeSBjb21taXR0ZWQgKG9yIGFscmVhZHkgcmV2ZWFsZWQpIGl0cyB2b3RlIGZvcgp0aGlzIGRpc3B1dGUgKCM0NDIpLgAAAAAAABRQYW5lbFZvdGVBbHJlYWR5Q2FzdAAAAGIAAABBYHJldmVhbF9wYW5lbF92b3RlYCBjYWxsZWQgYXQgb3IgYmVmb3JlIGBjb21taXRfZGVhZGxpbmVgICgjNDQyKS4AAAAAAAASUGFuZWxSZXZlYWxOb3RPcGVuAAAAAABjAAAAOmByZXZlYWxfcGFuZWxfdm90ZWAgY2FsbGVkIGFmdGVyIGByZXZlYWxfZGVhZGxpbmVgICgjNDQyKS4AAAAAABFQYW5lbFJldmVhbENsb3NlZAAAAAAAAGQAAABFYHJldmVhbF9wYW5lbF92b3RlYCBjYWxsZWQgYnkgYW4gYXJiaXRlciB0aGF0IG5ldmVyIGNvbW1pdHRlZCAoIzQ0MikuAAAAAAAAFVBhbmVsVm90ZU5vdENvbW1pdHRlZAAAAAAAAGUAAABKVGhlIHJldmVhbGVkIHZvdGUgYW5kIHNhbHQgZG8gbm90IGhhc2ggdG8gdGhlIGFyYml0ZXIncyBjb21taXRtZW50CigjNDQyKS4AAAAAABdQYW5lbENvbW1pdG1lbnRNaXNtYXRjaAAAAABmAAAAR2B0YWxseV9wYW5lbGAgY2FsbGVkIHdoaWxlIGEgdm90ZSBjYW4gc3RpbGwgYmUgY2FzdCBvciByZXZlYWxlZCAoIzQ0MikuAAAAAA9QYW5lbFZvdGluZ09wZW4AAAAAZwAAANJgdGFsbHlfcGFuZWxgIGZvdW5kIG5vIHNpbmdsZSBvdXRjb21lIHdpdGggZW5vdWdoIHZvdGVzIChhIHRpZSwgYSBzcGxpdAp2b3RlLCBvciB0b28gZmV3IHJldmVhbHMpLiBUaGUgZGlzcHV0ZSBlbmRzIHRocm91Z2ggYHJlc29sdmVfZGlzcHV0ZWAsCmByZXNvbHZlX2Rpc3B1dGVfc3BsaXRgLCBvciBgZXhwaXJlX2Rpc3B1dGVfd2luZG93YCBpbnN0ZWFkICgjNDQyKS4AAAAAAA1QYW5lbE5vUnVsaW5nAAAAAAAAaAAAAHFgZXhwaXJlX2Rpc3B1dGVfd2luZG93YCByZWZ1c2VkIGJlY2F1c2UgdGhlIHBhbmVsIHJlYWNoZWQgYSBydWxpbmcgdGhhdApgdGFsbHlfcGFuZWxgIGhhcyBub3QgYXBwbGllZCB5ZXQgKCM0NDIpLgAAAAAAABJQYW5lbFJ1bGluZ1BlbmRpbmcAAAAAAGkAAABHVGhlIHR3byBvcmFjbGUgc291cmNlcyBkaWZmZXIgYnkgbW9yZSB0aGFuIGBtYXhfZGl2ZXJnZW5jZV9icHNgICgjNDE5KS4AAAAAFE9yYWNsZVByaWNlc0RpdmVyZ2VkAAAAagAAADpPcmFjbGUgcmVjb3JkcyBjb3ZlciB1bmRlciBoYWxmIG9mIHRoZSBUV0FQIHdpbmRvdyAoIzQyMCkuAAAAAAAUT3JhY2xlSGlzdG9yeVRvb1RoaW4AAABrAAAAx2BzZXRfbWVtYmVyX3JlZ2lzdHJ5YCBjYWxsZWQgd2hlbiBvbmUgaXMgYWxyZWFkeSBjb25maWd1cmVkICgjMzkxKS4KVGhlIHJlZ2lzdHJ5IGlzIGltbXV0YWJsZSBvbmNlIGFncmVlZDogcmVwb2ludGluZyBpdCBtaWQtY29tbWl0bWVudAp3b3VsZCBzdHJhbmQgZXZlcnkgbWVtYmVyIGFscmVhZHkgcmVnaXN0ZXJlZCB1bmRlciB0aGUgb2xkIG9uZS4AAAAAGE1lbWJlclJlZ2lzdHJ5QWxyZWFkeVNldAAAAGwAAABVQSBtZW1iZXItdW5pcXVlbmVzcyBjYWxsIHdhcyBtYWRlIG9uIGEgY29tbWl0bWVudCB3aXRoIG5vIHJlZ2lzdHJ5CmNvbmZpZ3VyZWQgKCMzOTEpLgAAAAAAABRNZW1iZXJSZWdpc3RyeU5vdFNldAAAAG0AAADvYHNldF9hbGxvY2F0aW9uYCB3YXMgcmVmdXNlZCBiZWNhdXNlIHRoZSBjb25maWd1cmVkIHJlZ2lzdHJ5IHJlcG9ydHMgYQptZW1iZXIgYXMgYWxyZWFkeSBjb3VudGVkIGJ5IGFub3RoZXIgbGl2ZSBjb21taXRtZW50ICgjMzkxLCBQUkQKwqcxNi4zKS4gVGhlIGNvb3BlcmF0aXZlcyBjYW4gYWdyZWUgYW4gZXhwbGljaXQgdHdvLXBhcnR5IG92ZXJyaWRlIGZvcgpsZWdpdGltYXRlIG11bHRpLWNyb3AgbWVtYmVyc2hpcC4AAAAAFk1lbWJlckFscmVhZHlDb21taXR0ZWQAAAAAAG4AAAB+YHJlbGVhc2VfbWVtYmVyc2Agd2FzIGNhbGxlZCBiZWZvcmUgdGhlIGNvbW1pdG1lbnQgcmVhY2hlZCBhIHRlcm1pbmFsCnN0YXR1cyAoIzM5MSkuIEEgbGl2ZSBjb21taXRtZW50J3MgbWVtYmVycyBzdGF5IGNvdW50ZWQuAAAAAAAYTWVtYmVyUmVsZWFzZU5vdFRlcm1pbmFsAAAAbwAAAJlgc2V0X2FsbG9jYXRpb25fcm9vdGAgY2FsbGVkIHdoZW4gb25lIGlzIGFscmVhZHkgc2V0ICgjMzg4KS4gVGhlIHJvb3QKaXMgaW1tdXRhYmxlOiBhIHJvb3QgdGhhdCBjYW4gY2hhbmdlIGFmdGVyIGBsb2NrYCBpcyBvbmUgdGhlIGJ1eWVyCm5ldmVyIGFncmVlZCB0by4AAAAAAAAYQWxsb2NhdGlvblJvb3RBbHJlYWR5U2V0AAAAcAAAAEdBIFJ1bmcgMiBjbGFpbSB3YXMgbWFkZSBvbiBhIGNvbW1pdG1lbnQgd2l0aCBubyBhbGxvY2F0aW9uIHJvb3QgKCMzODgpLgAAAAAUQWxsb2NhdGlvblJvb3ROb3RTZXQAAABxAAAARWBjbGFpbV9zaGFyZWAncyBwcm9vZiBkb2VzIG5vdCByZWNvbnN0cnVjdCB0aGUgY29tbWl0dGVkIHJvb3QgKCMzODgpLgAAAAAAAAxJbnZhbGlkUHJvb2YAAAByAAAAM1RoaXMgbWVtYmVyIGhhcyBhbHJlYWR5IGNsYWltZWQgdGhlaXIgc2hhcmUgKCMzODgpLgAAAAAUTWVtYmVyQWxyZWFkeUNsYWltZWQAAABzAAAAR1RoZSBjbGFpbSB3aW5kb3cgaGFzIGNsb3NlZCwgb3IgdGhlIHBvb2wgaGFzIGFscmVhZHkgYmVlbiBzd2VwdCAoIzM4OCkuAAAAABFDbGFpbVdpbmRvd0Nsb3NlZAAAAAAAAHQAAABHYHN3ZWVwX21lbWJlcl9wb29sYCBjYWxsZWQgd2hpbGUgdGhlIGNsYWltIHdpbmRvdyBpcyBzdGlsbCBvcGVuICgjMzg4KS4AAAAAD0NsYWltV2luZG93T3BlbgAAAAB1AAAAXGBjb29wX21hcmdpbl9icHNgIGlzIG92ZXIgMTBfMDAwLCBvciBub24temVybyBpbiBhIHJ1bmcgb3RoZXIgdGhhbgpgRGlyZWN0QnlEZWZhdWx0YCAoIzM3OCkuAAAAEUludmFsaWRDb29wTWFyZ2luAAAAAAAAdgAAALFUaGUgY2FsbCBuZWVkcyBhIGRpZmZlcmVudCBgcGF5b3V0X3J1bmdgIHRoYW4gdGhlIG9uZSBhZ3JlZWQgYXQKYGluaXRpYWxpemVgICgjMzc4LCAjMzc5KTogYW4gYWxsb2NhdGlvbiByb290IG9uIGEgUnVuZyAxIGNvbW1pdG1lbnQsCm9yIGEgcHVzaCBvciB3YWxsZXQgYmluZGluZyBvdXRzaWRlIFJ1bmcgMy4AAAAAAAASUGF5b3V0UnVuZ01pc21hdGNoAAAAAAB3AAAAiGBsb2NrYCBpbiBSdW5nIDIgb3IgMyB3aXRob3V0IGFuIGFsbG9jYXRpb24gcm9vdCAoIzM3OCkuIFRob3NlIHJ1bmdzCnBheSBtZW1iZXJzIGZyb20gdGhlIHJvb3QsIGFuZCBpdCBjYW5ub3QgYmUgY29tbWl0dGVkIGFmdGVyIGBsb2NrYC4AAAAWQWxsb2NhdGlvblJvb3RSZXF1aXJlZAAAAAAAeAAAAFFUaGUgbWVtYmVyJ3Mgd2FsbGV0IHdhcyBib3VuZCBsZXNzIHRoYW4KYHdhbGxldF9yZWJpbmRfY29vbGRvd25fc2Vjc2AgYWdvICgjMzc5KS4AAAAAAAATV2FsbGV0UmViaW5kVG9vU29vbgAAAAB5AAAARVRoZSB3YWxsZXQgdG8gYmluZCBpcyB0aGlzIGNvbnRyYWN0IG9yIHRoZSBjb29wZXJhdGl2ZSBpdHNlbGYgKCMzNzkpLgAAAAAAABNJbnZhbGlkTWVtYmVyV2FsbGV0AAAAAHoAAABDYHB1c2hfc2hhcmVzYCB3YXMgZ2l2ZW4gbW9yZSB0aGFuIGBNQVhfUFVTSF9TSEFSRVNgIGVudHJpZXMgKCMzNzgpLgAAAAARUHVzaEJhdGNoVG9vTGFyZ2UAAAAAAAB7AAAAfGBhZ3JlZV9mYWxsYmFja19yYXRlYCBjYWxsZWQgYmVmb3JlIHRoZSBmYWxsYmFjayBncmFjZSBwZXJpb2QgaGFzCnN0cmljdGx5IHBhc3NlZCBzaW5jZSB0aGUgbGFzdCBmYWlsZWQgb3JhY2xlIHByb2JlICgjNDIyKS4AAAAWRmFsbGJhY2tHcmFjZU5vdFBhc3NlZAAAAAAAfAAAAHhgYWdyZWVfZmFsbGJhY2tfcmF0ZWAgb3IgYHNldHRsZWAgYXR0ZW1wdGVkIHRvIHVzZSBhIGZhbGxiYWNrIHJhdGUKd2hpbGUgYSBmcmVzaCBvcmFjbGUgcXVvdGUgaXMgc3RpbGwgYXZhaWxhYmxlICgjNDIyKS4AAAAURnJlc2hPcmFjbGVBdmFpbGFibGUAAAB9AAAAjGBhZ3JlZV9mYWxsYmFja19yYXRlYCBjYWxsZWQgd2hlbiBhIGZhbGxiYWNrIHJhdGUgaGFzIGFscmVhZHkgYmVlbgphZ3JlZWQgZm9yIHRoaXMgY29tbWl0bWVudCDigJQgdGhlIHJhdGUgaXMgb25lLXRpbWUgYW5kIGltbXV0YWJsZSAoIzQyMikuAAAAFkZhbGxiYWNrUmF0ZUFscmVhZHlTZXQAAAAAAH4AAABMYHNldHRsZWAgYXNrZWQgdG8gdXNlIHRoZSBmYWxsYmFjayByYXRlIGJ1dCBub25lIGhhcyBiZWVuIGFncmVlZCB5ZXQgKCM0MjIpLgAAABJGYWxsYmFja1JhdGVOb3RTZXQAAAAAAH8AAAA6YHNldHRsZWAgcmVjZWl2ZWQgYSBgbWF4X3NsaXBwYWdlX2Jwc2Agb3ZlciAxMF8wMDAgKCM0MjMpLgAAAAAAEkludmFsaWRTbGlwcGFnZUJwcwAAAAAAgAAAAJ5UaGUgb24tY2hhaW4gc3dhcCByZXR1cm5lZCBsZXNzIHRoYW4gYG1pbl9vdXRgLCBicmVhY2hpbmcgdGhlIHNsaXBwYWdlCmJvdW5kOyBgc2V0dGxlYCBmZWxsIGJhY2sgdG8gcGF5aW5nIHRoZSBjb29wZXJhdGl2ZSBpbiB0aGUgZXNjcm93IHRva2VuCmluc3RlYWQgKCM0MjMpLgAAAAAAFFN3YXBTbGlwcGFnZUJyZWFjaGVkAAAAgQAAAFFgc2V0dGxlYCByZXF1ZXN0ZWQgYSBzd2FwIGJ1dCBubyByb3V0ZXIgaXMgY29uZmlndXJlZCBmb3IgdGhpcwpjb21taXRtZW50ICgjNDIzKS4AAAAAAAARU3dhcE5vdENvbmZpZ3VyZWQAAAAAAACCAAAAYlRoZSByb3V0ZXIgY29udHJhY3QgY291bGQgbm90IGFuc3dlciBhdCBhbGwgKHVucmVhY2hhYmxlLCBwYW5pY2tpbmcsIG9yCnVuZGVjb2RhYmxlIHJlcGx5KSAoIzQyMykuAAAAAAARUm91dGVyVW5hdmFpbGFibGUAAAAAAACDAAAAw2BjbGFpbV9zaGFyZWAgYmVmb3JlIHNldHRsZW1lbnQgZm91bmQgbm90aGluZyBuZXcgdG8gcGF5IHRoaXMgbWVtYmVyOgpldmVyeSBhZHZhbmNlIGZ1bmRlZCBzbyBmYXIgaGFzIGFscmVhZHkgYmVlbiBjbGFpbWVkICgjMzg0KS4gVGhlaXIKc2V0dGxlbWVudCBzaGFyZSBiZWNvbWVzIGNsYWltYWJsZSB3aGVuIGBzZXR0bGVgIGZ1bmRzIGl0LgAAAAAOTm90aGluZ1RvQ2xhaW0AAAAAAIQAAABlYGdldF9tZW1iZXJfZW50aXRsZW1lbnRgIHdhcyBhc2tlZCBhYm91dCBhIG1lbWJlciBoYXNoIHRoYXQgaXMgbm90CmluIHRoZSByZWNvcmRlZCBhbGxvY2F0aW9uICgjMzg1KS4AAAAAAAAVTWVtYmVyTm90SW5BbGxvY2F0aW9uAAAAAAAAhQ==",
        "AAAAAQAAADxPbmUgc3RhdGUtY2hhbmdpbmcgY2FsbCB0aGF0IHRoZSBjdXJyZW50IGNvbW1pdG1lbnQgcGVybWl0cy4AAAAAAAAABkFjdGlvbgAAAAAAAwAAADFXaGljaCBwYXJ0eSAob3IgcGFydGllcykgbXVzdCBhdXRob3JpemUgdGhlIGNhbGwuAAAAAAAABGF1dGgAAAfQAAAACUF1dGhQYXJ0eQAAAAAAADZUaGUgdGltZXN0YW1wIGJvdW5kYXJ5IHRoYXQgZ2F0ZXMgdGhpcyBhY3Rpb24sIGlmIGFueS4AAAAAAAhkZWFkbGluZQAAB9AAAAAOQWN0aW9uRGVhZGxpbmUAAAAAAFNUaGUgcHVibGljIGVudHJ5LXBvaW50IHRvIGludm9rZSwgYXMgYSBTb3JvYmFuIGBTeW1ib2xgIChlLmcuCmAiY2xhaW1fYWR2YW5jZV8xImApLgAAAAAIZnVuY3Rpb24AAAAR",
        "AAAAAgAAAPlUaGUgbGlmZWN5Y2xlIHN0YXRlIG9mIGEgY29tbWl0bWVudC4gQWR2YW5jZXMgbW9ub3RvbmljYWxseSB0aHJvdWdoIHRoZQptYWluIHNlcXVlbmNlOyBgRGlzcHV0ZWRgIGlzIGEgcmUtZW50cmFudCBwYXVzZTsgYFNldHRsZWRgLCBgQ2FuY2VsbGVkYCwKYERlZmF1bHRlZGAsIGFuZCBgRm9yZmVpdGVkYCBhcmUgdGVybWluYWwgc3RhdGVzIGZyb20gd2hpY2ggbm8gZnVydGhlcgpzdGF0ZS1jaGFuZ2luZyBjYWxsIHdpbGwgc3VjY2VlZC4AAAAAAAAAAAAABlN0YXR1cwAAAAAADQAAAAAAAABCSW5pdGlhbCBzdGF0ZSBhZnRlciBgaW5pdGlhbGl6ZWAuIE5vIGZ1bmRzIGhhdmUgYmVlbiBlc2Nyb3dlZCB5ZXQuAAAAAAAFRHJhZnQAAAAAAAAAAAAAUkRlcG9zaXQgKGBhZHZhbmNlMV9icHMgKyBhZHZhbmNlMl9icHNgIG9mIGB0b3RhbF9hbW91bnRgKSBlc2Nyb3dlZC4KU2V0IGJ5IGBsb2NrYC4AAAAAAAZMb2NrZWQAAAAAAAAAAAA4VHJhbmNoZSAxIGNsYWltIHdpbmRvdyBvcGVuLiBTZXQgYnkgYHJlbGVhc2VfYWR2YW5jZV8xYC4AAAAQQWR2YW5jZTFSZWxlYXNlZAAAAAAAAABTTWlkLXNlYXNvbiBjaGVja3BvaW50IGF0dGVzdGVkIGJ5IHRoZSB3YXJlaG91c2Ugb3BlcmF0b3IuIFNldCBieQpgbWFya19jaGVja3BvaW50YC4AAAAAEENoZWNrcG9pbnRQYXNzZWQAAAAAAAAAOFRyYW5jaGUgMiBjbGFpbSB3aW5kb3cgb3Blbi4gU2V0IGJ5IGByZWxlYXNlX2FkdmFuY2VfMmAuAAAAEEFkdmFuY2UyUmVsZWFzZWQAAAAAAAAAZ1RoZSBjb29wZXJhdGl2ZSBoYXMgc2lnbmFsZWQgaW50ZW50IHRvIGRlbGl2ZXIg4oCUIG9wZW5zIHRoZQpyZW1haW5kZXItcGF5bWVudCB3aW5kb3cuIFNlZSBtb2R1bGUgZG9jcy4AAAAAEFJlYWR5Rm9yRGVsaXZlcnkAAAAAAAAAikRlbGl2ZXJ5IGNvbmZpcm1lZCBieSB0aGUgd2FyZWhvdXNlIG9wZXJhdG9yLiBTZXQgYnkKYGNvbmZpcm1fZGVsaXZlcnlgLiBBZHZhbmNlIHRyYW5jaGVzIG11c3Qgc3RpbGwgYmUgcmVzb2x2ZWQgYmVmb3JlCmBzZXR0bGVgIHdpbGwgcnVuLgAAAAAACURlbGl2ZXJlZAAAAAAAAAAAAABDRmluYWwgc2V0dGxlbWVudCBwYWlkIG91dC4gVGVybWluYWwgc3VjY2VzcyBzdGF0ZS4gU2V0IGJ5IGBzZXR0bGVgLgAAAAAHU2V0dGxlZAAAAAAAAAAAa011dHVhbCBjYW5jZWxsYXRpb24gKGJ1eWVyICsgY29vcGVyYXRpdmUgY29uc2VudCkuIFJlbWFpbmluZyBlc2Nyb3cKcmV0dXJuZWQgdG8gdGhlIGJ1eWVyLiBTZXQgYnkgYGNhbmNlbGAuAAAAAAlDYW5jZWxsZWQAAAAAAAAAAAAAgEJ1eWVyIGZhaWxlZCB0byBmdW5kIHRoZSByZW1haW5kZXIgYmVmb3JlIGl0cyBkZWFkbGluZS4gVW5jb250ZXN0ZWQKYnkgY29uc3RydWN0aW9uIOKAlCB0aGUgZGVhZGxpbmUgZWl0aGVyIHBhc3NlZCBvciBpdCBkaWRuJ3QuAAAACURlZmF1bHRlZAAAAAAAAAAAAAFpQ29vcGVyYXRpdmUgbmV2ZXIgcmVhY2hlZCBgRGVsaXZlcmVkYCBiZWZvcmUgdGhlIG92ZXJhbGwgZGVsaXZlcnkKZGVhZGxpbmUuIEFsc28gdW5jb250ZXN0ZWQgYnkgY29uc3RydWN0aW9uLiBEZWxpYmVyYXRlbHkgYQpzZXBhcmF0ZSB2YXJpYW50IGZyb20gYERlZmF1bHRlZGAsIG5vdCBhIHJldXNlIG9mIGl0IOKAlCB0aGUgdHdvCnJlcHJlc2VudCBvcHBvc2l0ZSBwYXJ0aWVzJyBmYWlsdXJlLCBhbmQgY29sbGFwc2luZyB0aGVtIGludG8gb25lCnN0YXR1cyB3b3VsZCBtYWtlIGFuIGFscmVhZHktc2V0dGxlZCBjb21taXRtZW50J3MgaGlzdG9yeQphbWJpZ3VvdXMgYWJvdXQgd2hvIGFjdHVhbGx5IGZhaWxlZCB0byBwZXJmb3JtLgAAAAAAAAlGb3JmZWl0ZWQAAAAAAAAAAAABSUNvbW1pdG1lbnQgZnJvemVuIGJ5IGBmbGFnX2Rpc3B1dGVgLiBCbG9ja3MgZXZlcnkgb3RoZXIKc3RhdGUtY2hhbmdpbmcgY2FsbCBieSBjb25zdHJ1Y3Rpb24gKG5vbmUgb2YgdGhlbSBhY2NlcHQgYERpc3B1dGVkYAphcyBhIHJlcXVpcmVkIHN0YXR1cykuIExpZnRlZCBieSBgcmVzb2x2ZV9kaXNwdXRlYCAodW5hbmltb3VzCnRocmVlLXBhcnR5IGNvbnNlbnQpLCBgZXhwaXJlX2Rpc3B1dGVfd2luZG93YCAodGltZW91dCksIG9yIHRlcm1pbmF0ZWQKYnkgYHJlc29sdmVfZGlzcHV0ZV9zcGxpdGAgLyBgYXJiaXRlcl9ydWxlX3NwbGl0YCBpbnRvIGBTZXR0bGVkQnlTcGxpdGAuAAAAAAAACERpc3B1dGVkAAAAAAAAAQtEaXNwdXRlIHRlcm1pbmF0ZWQgYnkgYW4gYWdyZWVkIG9yIGFyYml0cmF0ZWQgcGFydGlhbCBzcGxpdCBvZiB0aGUKcmVtYWluaW5nIGVzY3JvdyBiYWxhbmNlICgjNDQzKS4gVGVybWluYWwgc3RhdGUg4oCUIG5vIGZ1cnRoZXIKc3RhdGUtY2hhbmdpbmcgY2FsbHMgYXJlIGFjY2VwdGVkLiBTZXQgYnkgYHJlc29sdmVfZGlzcHV0ZV9zcGxpdGAKKGJ1eWVyICsgY29vcGVyYXRpdmUgY29uc2VudCkgb3IgYGFyYml0ZXJfcnVsZV9zcGxpdGAgKGFyYml0ZXIgcnVsaW5nKS4AAAAADlNldHRsZWRCeVNwbGl0AAA=",
        "AAAABQAAAUpFbWl0dGVkIGFmdGVyIGV2ZXJ5IGZ1bmQgdHJhbnNmZXIgaW4gYSB0ZXJtaW5hbCBvciBwYXlvdXQgcGF0aCDigJQKYHNldHRsZWAgKG9uY2UgcGVyIG5vbi16ZXJvIGxlZyksIGBjYW5jZWxgLCBgZXhwaXJlX3JlbWFpbmRlcl93aW5kb3dgLApgcmVjbGFpbV9vbl9ub25kZWxpdmVyeWAsIGFuZCBgZXhwaXJlX2Z4X3Nob3J0ZmFsbF93aW5kb3dgLgpgcmVhc29uYCBpcyBhIHNob3J0IHN5bWJvbCBuYW1pbmcgdGhlIGNhbGwgc28gYW4gaW5kZXhlciBjYW4gcmVjb25zdHJ1Y3QKZWFjaCBwYXJ0eSdzIGZpbmFsIGJhbGFuY2UgZnJvbSBlc2Nyb3cgZXZlbnRzIGFsb25lICgjMjA0KS4AAAAAAAAAAAAGUGF5b3V0AAAAAAABAAAABnBheW91dAAAAAAAAwAAAAAAAAAGcmVhc29uAAAAAAARAAAAAQAAAAAAAAACdG8AAAAAABMAAAAAAAAAAAAAAAZhbW91bnQAAAAAAAsAAAAAAAAAAg==",
        "AAAAAQAAAI1UaGUgY29tbWl0bWVudCdzIHBlZyBob2xkICgjNDE3KS4gQXQgbW9zdCBvbmUgaXMgZXZlciBvcGVuZWQsIHNvIHRoZQp3aG9sZSBkZWxheSBhIGRlcGVnIGNhbiBhZGQgdG8gc2V0dGxlbWVudCBpcyBib3VuZGVkIGJ5IGBtYXhfaG9sZF9zZWNzYC4AAAAAAAAAAAAAB1BlZ0hvbGQAAAAABAAAADdgZmFsc2VgIG9uY2UgYSBmcmVzaCBpbi1iYW5kIHF1b3RlIGhhcyBjbG9zZWQgdGhlIGhvbGQuAAAAAAZhY3RpdmUAAAAAAAEAAABnVGhlIGxhc3Qgc2Vjb25kIG9mIHRoZSBob2xkOiBgc2V0dGxlYCByZWZ1c2VzIHdoaWxlCmBub3cgPD0gZXhwaXJlc19hdGAgYW5kIHRoZSBob2xkIGlzIHN0aWxsIGBhY3RpdmVgLgAAAAAKZXhwaXJlc19hdAAAAAAABgAAALFUaGUgbGFzdCBmcmVzaCBvZmYtcGVnIHByaWNlIGBjaGVja19wZWdgIHJlYWQsIHVzZWQgYnkgdGhlCmxvc3MtYWxsb2NhdGlvbiBydWxlIGlmIHRoZSBob2xkIGV4cGlyZXMuIGAwYCB3aGVuIHRoZSBob2xkIG9wZW5lZCBvbgphbiB1bnJlYWRhYmxlIG9yYWNsZSwgb3Igb25jZSB0aGUgcGVnIHJlY292ZXJlZC4AAAAAAAAOb2JzZXJ2ZWRfcHJpY2UAAAAAAAsAAAAhV2hlbiBgY2hlY2tfcGVnYCBvcGVuZWQgdGhlIGhvbGQuAAAAAAAACnN0YXJ0ZWRfYXQAAAAAAAY=",
        "AAAAAQAAAN1SZWFkLW9ubHkgRlggaGVhbHRoIHZpZXcgKCM0MjQpLiBSZXBvcnRzIHRoZSBsaXZlIG9yYWNsZSByYXRlJ3MgZnJlc2huZXNzLApkaXZlcmdlbmNlIGZyb20gdGhlIGRlbGl2ZXJ5LWF0dGVzdGVkIHBlZywgYW5kIHdoZXRoZXIgdGhlIHJhdGUgc2l0cyBpbnNpZGUKYW4gYWNjZXB0YWJsZSBjb2xsYXIuIFplcm8gc2lkZSBlZmZlY3RzOiBubyBzdG9yYWdlIHdyaXRlcywgbm8gZXZlbnRzLgAAAAAAAAAAAAAIRnhIZWFsdGgAAAAGAAAA3kRpdmVyZ2VuY2Ugb2YgYGxhc3RfcmF0ZWAgZnJvbSB0aGUgZGVsaXZlcnktYXR0ZXN0ZWQgcGVnCihgZnhfcmVjb3JkZWRfcHJpY2VgKSwgaW4gYmFzaXMgcG9pbnRzLiBgMGAgd2hlbiBubyBwZWcgaXMgcmVjb3JkZWQKb3Igbm8gcmF0ZSBjb3VsZCBiZSByZWFkLiBQb3NpdGl2ZSBtZWFucyB0aGUgY3VycmVudCByYXRlIGlzIGFib3ZlIHRoZQpwZWc7IG5lZ2F0aXZlIG1lYW5zIGJlbG93LgAAAAAADmRpdmVyZ2VuY2VfYnBzAAAAAAALAAAAtmB0cnVlYCB3aGVuIGB8ZGl2ZXJnZW5jZV9icHN8YCBpcyB3aXRoaW4gdGhlIGNvbGxhciBib3VuZAooYEZYX0NPTExBUl9CUFNgKSwgb3Igd2hlbiB0aGVyZSBpcyBubyBwZWcgdG8gY29sbGFyZWQgYWdhaW5zdC4KYGZhbHNlYCB3aGVuIHRoZSByYXRlIGhhcyBkcmlmdGVkIG91dHNpZGUgdGhlIGNvbGxhciAoIzQyNCkuAAAAAAAJaW5fY29sbGFyAAAAAAAAAQAAAJBUaGUgbGFzdCBsaXZlIG9yYWNsZSBwcmljZSwgaW4gdGhlIG9yYWNsZSdzIHJhdyBgcHJpY2VgIHVuaXRzLiBgMGAKd2hlbiBubyByYXRlIGNvdWxkIGJlIHJlYWQgKG9yYWNsZSBub3QgY29uZmlndXJlZCwgdW5hdmFpbGFibGUsIG9yCmVycm9yaW5nKS4AAAAJbGFzdF9yYXRlAAAAAAAACwAAAEZUaGUgbGVkZ2VyIHRpbWVzdGFtcCBvZiB0aGUgbGFzdCBxdW90ZSwgb3IgYDBgIHdoZW4gbm8gcXVvdGUgd2FzIHJlYWQuAAAAAAAObGFzdF90aW1lc3RhbXAAAAAAAAYAAADaYHRydWVgIHdoZW4gYSBmcmVzaCwgbm9uLXN0YWxlIHJhdGUgaXMgYXZhaWxhYmxlIGFuZCBpbnNpZGUgdGhlIGNvbGxhcgooYCFzdGFsZSAmJiBpbl9jb2xsYXIgJiYgbGFzdF9yYXRlID4gMGApLiBgZmFsc2VgIG1lYW5zIHNldHRsZW1lbnQKY2Fubm90IHJlbHkgb24gYSBsaXZlIG9yYWNsZSBxdW90ZSBhbmQgbWF5IG5lZWQgdGhlIGZhbGxiYWNrIHBhdGgKKCM0MjIgLyAjNDI0KS4AAAAAAAZwZWdfb2sAAAAAAAEAAACuYHRydWVgIHdoZW4gdGhlIG1vc3QgcmVjZW50IHF1b3RlIGlzIG9sZGVyIHRoYW4KYG9yYWNsZV9jb25maWcubWF4X2FnZV9zZWNzYCwgb3Igd2hlbiBubyBxdW90ZSBjb3VsZCBiZSByZWFkIGF0IGFsbC4KU2FtZSBzdGFsZW5lc3MgYm91bmQgYXMgYHJlZnJlc2hfZnhfcXVvdGVfc3RhdHVzYCAoIzQyNCkuAAAAAAAFc3RhbGUAAAAAAAAB",
        "AAAABQAAAFdFbWl0dGVkIGJ5IGBzZXRfY292ZXJgIHdoZW4gYm90aCBwYXJ0aWVzIGF0dGFjaCBhIHBhcmFtZXRyaWMgY292ZXIgb3IKZGV0YWNoIGl0ICgjNDM1KS4AAAAAAAAAAAhDb3ZlclNldAAAAAEAAAAJY292ZXJfc2V0AAAAAAAAAQAAAAAAAAAFY292ZXIAAAAAAAPoAAAAEwAAAAAAAAAC",
        "AAAAAgAAAFpXaG9zZSBhdXRob3JpemF0aW9uIGEgY2FsbGFibGUgYWN0aW9uIG5lZWRzLCBhcyBhZHZlcnRpc2VkIGJ5CltgU2VsZjo6YXZhaWxhYmxlX2FjdGlvbnNgXS4AAAAAAAAAAAAJQXV0aFBhcnR5AAAAAAAADgAAAAAAAAA6Tm8gYHJlcXVpcmVfYXV0aCgpYCBhdCBhbGwg4oCUIGFueW9uZSBtYXkgc3VibWl0IHRoZSBjYWxsLgAAAAAABkFueW9uZQAAAAAAAAAAACFUaGUgY29tbWl0bWVudCdzIGN1cnJlbnQgYGJ1eWVyYC4AAAAAAAAFQnV5ZXIAAAAAAAAAAAAAH1RoZSBjb21taXRtZW50J3MgYGNvb3BlcmF0aXZlYC4AAAAAC0Nvb3BlcmF0aXZlAAAAAAAAAAAmVGhlIGNvbW1pdG1lbnQncyBgd2FyZWhvdXNlX29wZXJhdG9yYC4AAAAAABFXYXJlaG91c2VPcGVyYXRvcgAAAAAAAAAAAAA9Qm90aCB0aGUgYnV5ZXIgYW5kIHRoZSBjb29wZXJhdGl2ZSAoZGVkdXBsaWNhdGVkIGJ5IGFkZHJlc3MpLgAAAAAAABNCdXllckFuZENvb3BlcmF0aXZlAAAAAAAAAABaQWxsIHRocmVlIG5hbWVkIHBhcnRpZXMgKGJ1eWVyLCBjb29wZXJhdGl2ZSwgd2FyZWhvdXNlIG9wZXJhdG9yKSwKZGVkdXBsaWNhdGVkIGJ5IGFkZHJlc3MuAAAAAAAKQWxsUGFydGllcwAAAAAAAAAAAH1Bbnkgb25lIG9mIHRoZSB0aHJlZSBuYW1lZCBwYXJ0aWVzLCBhdXRoZW50aWNhdGluZyBhcyB0aGUgYGZsYWdnZXJgCml0IHBhc3Nlcy4gU3RyYW5nZXJzIGFyZSByZWZ1c2VkIHdpdGggYEVycm9yOjpOb3RBUGFydHlgLgAAAAAAAA1BbnlOYW1lZFBhcnR5AAAAAAAAAAAAAIJDdXJyZW50IGJ1eWVyLCBjb29wZXJhdGl2ZSwgKiphbmQqKiB0aGUgaW5jb21pbmcgYnV5ZXIgc3VwcGxpZWQgYXMKYG5ld19idXllcmAg4oCUIHRoZSB0aHJlZSBzaWduYXR1cmVzIGByZWFzc2lnbl9idXllcmAgcmVxdWlyZXMuAAAAAAAbQnV5ZXJDb29wZXJhdGl2ZUFuZE5ld0J1eWVyAAAAAAAAAACLQ3VycmVudCBidXllciwgY29vcGVyYXRpdmUsICoqYW5kKiogdGhlIGluY29taW5nIG9wZXJhdG9yIHN1cHBsaWVkIGFzCmBuZXdfb3BlcmF0b3JgIOKAlCB0aGUgdGhyZWUgc2lnbmF0dXJlcyBgcmVhc3NpZ25fb3BlcmF0b3JgIHJlcXVpcmVzLgAAAAAeQnV5ZXJDb29wZXJhdGl2ZUFuZE5ld09wZXJhdG9yAAAAAAAAAAAAsUN1cnJlbnQgYnV5ZXIgKiphbmQqKiB0aGUgaW5jb21pbmcgYnV5ZXIgc3VwcGxpZWQgYXMgYG5ld19idXllcmAg4oCUIHRoZQp0d28gc2lnbmF0dXJlcyBgdHJhbnNmZXJfYnV5ZXJgIHJlcXVpcmVzLiBUaGUgY29vcGVyYXRpdmUncyBjb25zZW50IGlzCnRoZSBhcHByb3ZhbCBpdCByZWNvcmRlZCBlYXJsaWVyLgAAAAAAABBCdXllckFuZE5ld0J1eWVyAAAAAAAAAJJFaXRoZXIgdGhlIGJ1eWVyIG9yIHRoZSBjb29wZXJhdGl2ZSwgYXV0aGVudGljYXRpbmcgYXMgdGhlIGBwYXllcmAgaXQKcGFzc2VzIHRvIGBmdW5kX2FyYml0ZXJfZmVlYC4gU3RyYW5nZXJzIGFyZSByZWZ1c2VkIHdpdGggYEVycm9yOjpOb3RBUGFydHlgLgAAAAAAEkJ1eWVyT3JDb29wZXJhdGl2ZQAAAAAAAAAAAGVUaGUgY29tbWl0bWVudCdzIGNvbmZpZ3VyZWQgYGFyYml0ZXJgIChmcm9tIGBEYXRhS2V5OjpBcmJpdGVyQ29uZmlnYCBvcgpgRGF0YUtleTo6RXNjYWxhdGlvbkNvbmZpZ2ApLgAAAAAAAAdBcmJpdGVyAAAAAAAAAADEVGhlIGNvb3BlcmF0aXZlICoqYW5kKiogdGhlIGxlbmRlciBzdXBwbGllZCBhcyBgbGVuZGVyYCAob3IsIGZvcgpgcmV2b2tlX3JlY2VpdmFibGVgLCB0aGUgbGVuZGVyIGFscmVhZHkgb24gcmVjb3JkKSDigJQgdGhlIHR3bwpzaWduYXR1cmVzIGBhc3NpZ25fcmVjZWl2YWJsZWAgLyBgcmV2b2tlX3JlY2VpdmFibGVgIHJlcXVpcmUgKCM0MzIpLgAAABRDb29wZXJhdGl2ZUFuZExlbmRlcgAAAAAAAACJQW55IG1lbWJlciBvZiB0aGUgY29uZmlndXJlZCBhcmJpdGVyIHBhbmVsLCBhdXRoZW50aWNhdGluZyBhcyB0aGUKYGFyYml0ZXJgIGl0IHBhc3Nlcy4gT3RoZXJzIGFyZSByZWZ1c2VkIHdpdGggYEVycm9yOjpOb3RBUGFuZWxBcmJpdGVyYC4AAAAAAAAMUGFuZWxBcmJpdGVy",
        "AAAAAQAAAEpPbmUgcmV2ZWFsZWQgcGFuZWwgdm90ZSAoIzQ0MikuIFR3byB2b3RlcyBtYXRjaCBvbmx5IGlmIGJvdGggZmllbGRzIG1hdGNoLgAAAAAAAAAAAAlQYW5lbFZvdGUAAAAAAAACAAAARFRoZSBjb29wZXJhdGl2ZSdzIHNoYXJlIGZvciBgU3BsaXRGdW5kc2A7IGAwYCBmb3IgYW55IG90aGVyIG91dGNvbWUuAAAACGNvb3BfYnBzAAAABAAAABZUaGUgb3V0Y29tZSB2b3RlZCBmb3IuAAAAAAAHb3V0Y29tZQAAAAfQAAAADVJ1bGluZ091dGNvbWUAAAA=",
        "AAAAAQAABABPbi1jaGFpbiBzdGF0ZSBmb3IgYSBzaW5nbGUgZXNjcm93IGNvbW1pdG1lbnQgaW5zdGFuY2UuCgoqKkZvb3RwcmludCBBdWRpdCAmIFN0b3JhZ2UgTmVjZXNzaXR5IEZpbmRpbmcqKjoKQSBjb21wcmVoZW5zaXZlIHJldmlldyBvZiBldmVyeSBmaWVsZCBpbiB0aGlzIHN0cnVjdCBjb25maXJtZWQgdGhhdCBhbGwgMzMKZmllbGRzIGFyZSBnZW51aW5lbHkgbmVjZXNzYXJ5IGluIG9uLWNoYWluIGluc3RhbmNlIHN0b3JhZ2UgYW5kIGNhbm5vdCBiZQptb3ZlZCBvZmYtY2hhaW4gb3IgZGVyaXZlZCBmcm9tIGV2ZW50czoKMS4gKipBdXRoICYgVG9rZW4gUm91dGluZyoqIChgYnV5ZXJgLCBgY29vcGVyYXRpdmVgLCBgd2FyZWhvdXNlX29wZXJhdG9yYCwgYHRva2VuYCk6CkVuZm9yY2VzIGByZXF1aXJlX2F1dGgoKWAgYW5kIHJvdXRlcyB0b2tlbiB0cmFuc2ZlcnMgYWNyb3NzIGV2ZXJ5IGxpZmVjeWNsZSBjYWxsLgoyLiAqKkZpbmFuY2lhbCBUZXJtcyAmIFNjaGVkdWxlcyoqIChgdG90YWxfYW1vdW50YCwgYGFkdmFuY2UxX2Jwc2AsIGBhZHZhbmNlMl9icHNgLApgY2xhaW1fd2luZG93X3NlY3NgLCBgcmVtYWluZGVyX3dpbmRvd19zZWNzYCwgYGRlbGl2ZXJ5X2RlYWRsaW5lYCwgYGNvbnRyYWN0ZWRfcXVhbnRpdHlgLApgZ3JhZGVfcHJpY2VfYnBzYCk6ClNtYXJ0IGNvbnRyYWN0cyBjYW5ub3QgcXVlcnkgaGlzdG9yaWNhbCBldmVudCBsb2dzOyBldmVyeSBndWFyZCwgZGVhZGxpbmUgY2hlY2ssCmFuZCBzZXR0bGVtZW50IHBheW91dCBlcXVhdGlvbiByZXF1aXJlcyB0aGVzZSBiYXNlbGluZSB0ZXJtcyBvbi1jaGFpbi4KMy4gKipTdGF0ZSAmIExpZmVjeWNsZSBGbGFncyoqIChgc3RhdHVzYCwgYGNyZWF0ZWRfYXRgLCBgYWR2YW5jZTFfZGVhZGxpbmVgLApgYWR2YW5jZTFfY2xhaW1lZGAsIGBhZHZhbmNlMV9leHBpcmVkYCwgYGFkdmFuY2UyX2RlYWRsaW5lYCwgYGFkdmFuY2UyX2NsYWltZWRgLApgYWR2YW5jZTJfZXhwaXJlZGAsIGByZW1haW5kZXJfZGVhZGxpbmVgLCBgcmVtYWluZGVyX2Z1bmRlAAAAAAAAAApDb21taXRtZW50AAAAAAAsAAAANUJhc2lzIHBvaW50cyAob2YgYHRvdGFsX2Ftb3VudGApIHJlbGVhc2VkIGF0IGxvY2staW4uAAAAAAAADGFkdmFuY2UxX2JwcwAAAAQAAABLYHRydWVgIG9uY2UgYGNsYWltX2FkdmFuY2VfMWAgaGFzIHRyYW5zZmVycmVkIHRyYW5jaGUgMSB0byB0aGUKY29vcGVyYXRpdmUuAAAAABBhZHZhbmNlMV9jbGFpbWVkAAAAAQAAALEwID0gbm90IHlldCBvcGVuZWQuIE9uY2UgYHJlbGVhc2VfYWR2YW5jZV8xYCBydW5zLCB0aGlzIGlzIHNldCB0bwp0aGUgbGVkZ2VyIHRpbWVzdGFtcCBhZnRlciB3aGljaCB0aGUgY29vcGVyYXRpdmUgY2FuIG5vIGxvbmdlcgpjbGFpbSBhbmQgdGhlIGJ1eWVyIGJlY29tZXMgZWxpZ2libGUgdG8gcmVjbGFpbS4AAAAAAAARYWR2YW5jZTFfZGVhZGxpbmUAAAAAAAAGAAAARGB0cnVlYCBvbmNlIGByZWNsYWltX2FkdmFuY2VfMWAgaGFzIHJldHVybmVkIHRyYW5jaGUgMSB0byB0aGUgYnV5ZXIuAAAAEGFkdmFuY2UxX2V4cGlyZWQAAAABAAAAM0Jhc2lzIHBvaW50cyByZWxlYXNlZCBhdCB0aGUgbWlkLXNlYXNvbiBjaGVja3BvaW50LgAAAAAMYWR2YW5jZTJfYnBzAAAABAAAAEtgdHJ1ZWAgb25jZSBgY2xhaW1fYWR2YW5jZV8yYCBoYXMgdHJhbnNmZXJyZWQgdHJhbmNoZSAyIHRvIHRoZQpjb29wZXJhdGl2ZS4AAAAAEGFkdmFuY2UyX2NsYWltZWQAAAABAAAAWzAgPSBub3QgeWV0IG9wZW5lZC4gU2V0IGJ5IGByZWxlYXNlX2FkdmFuY2VfMmAgdG8KYGxlZGdlci50aW1lc3RhbXAoKSArIGNsYWltX3dpbmRvd19zZWNzYC4AAAAAEWFkdmFuY2UyX2RlYWRsaW5lAAAAAAAABgAAAERgdHJ1ZWAgb25jZSBgcmVjbGFpbV9hZHZhbmNlXzJgIGhhcyByZXR1cm5lZCB0cmFuY2hlIDIgdG8gdGhlIGJ1eWVyLgAAABBhZHZhbmNlMl9leHBpcmVkAAAAAQAAAEpBY2NvdW50IHRoYXQgZnVuZGVkIHRoZSBkZXBvc2l0IGFuZCByZWNlaXZlcyBzZXR0bGVtZW50IHNob3J0ZmFsbApyZWZ1bmRzLgAAAAAABWJ1eWVyAAAAAAAAEwAAAIZDYWxsZXIgYm91bnR5IGluIGJhc2lzIHBvaW50cyAoYDAuLj1NQVhfQ0FMTEVSX0JPVU5UWV9CUFNgKSBwYWlkIG91dCBvZgpzd2VwdCBiYWxhbmNlcyBvbiBwZXJtaXNzaW9ubGVzcyB0ZXJtaW5hbCBleHBpcnkgY2FsbHMgKCM0NTMpLgAAAAAAEWNhbGxlcl9ib3VudHlfYnBzAAAAAAAABAAAAEtIb3cgbG9uZyB0aGUgY29vcGVyYXRpdmUgaGFzIHRvIGNsYWltIGFuIGFkdmFuY2Ugb25jZSBpdCBvcGVucywgaW4Kc2Vjb25kcy4AAAAAEWNsYWltX3dpbmRvd19zZWNzAAAAAAAABgAAAElUaGUgcXVhbnRpdHkgKGNhbGxlci1kZWZpbmVkIHVuaXQsIGUuZy4ga2cpIHRoZSBidXllciBpcyBjb250cmFjdGluZwpmb3IuAAAAAAAAE2NvbnRyYWN0ZWRfcXVhbnRpdHkAAAAABAAAAGJBZ3JpY3VsdHVyYWwgY29vcGVyYXRpdmUg4oCUIHJlY2VpdmVzIGFkdmFuY2UgcGF5b3V0cyBhbmQgdGhlIGZpbmFsCnNldHRsZW1lbnQgYW1vdW50IGF0IGBzZXR0bGVgLgAAAAAAC2Nvb3BlcmF0aXZlAAAAABMAAABFTGVkZ2VyIHRpbWVzdGFtcCB3aGVuIGBpbml0aWFsaXplYCByYW4uIEJhc2UgZm9yCmBkZWxpdmVyeV9kZWFkbGluZWAuAAAAAAAACmNyZWF0ZWRfYXQAAAAAAAYAAAC9U2V0IGJ5IGBjb25maXJtX2RlbGl2ZXJ5YC4gMCB1bnRpbCB0aGVuIChhbHNvIGEgbGVnaXRpbWF0ZSByZWFsCnZhbHVlIOKAlCB0b3RhbCBjcm9wIGZhaWx1cmUg4oCUIGJ1dCBub3RoaW5nIHJlYWRzIHRoaXMgZmllbGQgYmVmb3JlCmBTdGF0dXM6OkRlbGl2ZXJlZGAsIHNvIG5vIHNlcGFyYXRlIHNlbnRpbmVsIGlzIG5lZWRlZCkuAAAAAAAAEmRlbGl2ZXJlZF9xdWFudGl0eQAAAAAABAAAAOZBYnNvbHV0ZSBkZWFkbGluZSAoYGNyZWF0ZWRfYXQgKyBkZWxpdmVyeV93aW5kb3dfc2Vjc2ApLCBjb21wdXRlZApvbmNlIGF0IGBpbml0aWFsaXplYCDigJQgdW5saWtlIHRoZSB0cmFuY2hlL3JlbWFpbmRlciBkZWFkbGluZXMsIHRoaXMKb25lIGRvZXNuJ3QgZGVwZW5kIG9uIHNvbWUgb3RoZXIgY2FsbCBoYXBwZW5pbmcgZmlyc3QsIHNvIHRoZXJlJ3Mgbm8KIjAgPSB1bnNldCIgc3RhdGUgZm9yIGl0LgAAAAAAEWRlbGl2ZXJ5X2RlYWRsaW5lAAAAAAAABgAAADROdW1iZXIgb2YgbGFwc2VkIGRpc3B1dGUgd2luZG93cyBhY2N1bXVsYXRlZCBzbyBmYXIuAAAADWRpc3B1dGVfY291bnQAAAAAAAAEAAAA3jAgd2hlbmV2ZXIgYHN0YXR1c2AgaXNuJ3QgYERpc3B1dGVkYC4gUmV1c2VzIGByZW1haW5kZXJfd2luZG93X3NlY3NgCmFzIHRoZSB3aW5kb3cgbGVuZ3RoLCBzYW1lIHJlYXNvbmluZyBhcyBgZnhfc2hvcnRmYWxsX2RlYWRsaW5lYAphYm92ZSDigJQgc2VlIGBmbGFnX2Rpc3B1dGVgJ3MgZG9jIGNvbW1lbnQgZm9yIHdoeSBhIGRpc3B1dGUgZnJlZXplCm5lZWRzIGEgYm91bmQgYXQgYWxsLgAAAAAAEGRpc3B1dGVfZGVhZGxpbmUAAAAGAAAAXVNldCBieSBgZmxhZ19kaXNwdXRlYCwgdGhlIHN0YXR1cyB0byByZXN0b3JlIG9uIGByZXNvbHZlX2Rpc3B1dGVgIG9yCmBleHBpcmVfZGlzcHV0ZV93aW5kb3dgLgAAAAAAABJkaXNwdXRlX3ByZV9zdGF0dXMAAAAAB9AAAAAGU3RhdHVzAAAAAADBQWJzb2x1dGUgZGVhZGxpbmUgKGBjcmVhdGVkX2F0ICsgZHJhZnRfZXhwaXJ5X3NlY3NgKSBzdHJpY3RseSBhZnRlcgp3aGljaCBhbiB1bmxvY2tlZCBgRHJhZnRgIG1heSBiZSBjbG9zZWQgcGVybWlzc2lvbmxlc3NseSB2aWEKYGV4cGlyZV9kcmFmdGAgKCM0NTQpLiBgMGAgbWVhbnMgbm8gZHJhZnQgZXhwaXJ5IHdhcyBjb25maWd1cmVkLgAAAAAAAA5kcmFmdF9kZWFkbGluZQAAAAAABgAAAItNaW5pbXVtIGd1YXJhbnRlZWQgcGF5b3V0IHBlciBkZWxpdmVyZWQgdW5pdCBpbiB0aGUgc2V0dGxlbWVudCB0b2tlbidzCnNtYWxsZXN0IHVuaXRzLCByZWdhcmRsZXNzIG9mIGF0dGVzdGVkIGdyYWRlICgjNDUxKS4gYDBgID0gZGlzYWJsZWQuAAAAABRmbG9vcl9wcmljZV9wZXJfdW5pdAAAAAsAAACTQWRkaXRpb25hbCBidXllciB0b3AtdXAgb3dlZCBhdCBzZXR0bGVtZW50IGJlY2F1c2UgdGhlIGZsb29yLXByaWNlCmd1YXJhbnRlZSBleGNlZWRzIHdoYXQgaXMgY3VycmVudGx5IGVzY3Jvd2VkICgjNDUxKS4gYDBgIHdoZW4gbm8KdG9wLXVwIGlzIG93ZWQuAAAAABJmbG9vcl90b3B1cF9hbW91bnQAAAAAAAsAAACQSW5jbHVzaXZlIGRlYWRsaW5lIChgbm93ICsgcmVtYWluZGVyX3dpbmRvd19zZWNzYCkgYnkgd2hpY2ggdGhlIGJ1eWVyCm11c3QgZnVuZCBgZmxvb3JfdG9wdXBfYW1vdW50YCAoIzQ1MSkuIGAwYCB3aGVuIGBmbG9vcl90b3B1cF9hbW91bnQgPT0gMGAuAAAAFGZsb29yX3RvcHVwX2RlYWRsaW5lAAAABgAAAGlgdHJ1ZWAgb25jZSBgZnVuZF9mbG9vcl90b3B1cGAgaGFzIHBhaWQgYGZsb29yX3RvcHVwX2Ftb3VudGAsIG9yIHdoZW4Kbm8gZmxvb3IgdG9wLXVwIGlzIHJlcXVpcmVkICgjNDUxKS4AAAAAAAASZmxvb3JfdG9wdXBfZnVuZGVkAAAAAAABAAAAlWBvcmFjbGVfY29uZmlnLmRlbm9taW5hdGVkX2Ftb3VudGAsIGFkanVzdGVkIGJ5IGBzZXR0bGVtZW50X2Jwc2AgYW5kCmNvbnZlcnRlZCB0byB0aGUgc2V0dGxlbWVudCB0b2tlbiBhdCB0aGUgZnJlc2ggcmF0ZQpgcmVzb2x2ZV9meF9zaG9ydGZhbGxgIHJlYWQuAAAAAAAAEWZ4X2FkanVzdGVkX3RvdGFsAAAAAAAACwAAAIlTZXQgYnkgYHJlZnJlc2hfZnhfcXVvdGVfc3RhdHVzYCAoIzEpOiB0aGUgbW9zdCByZWNlbnQKb3JhY2xlLWZyZXNobmVzcyBwcm9iZSBmb3VuZCBhIHF1b3RlIG9sZGVyIHRoYW4KYG9yYWNsZV9jb25maWcubWF4X2FnZV9zZWNzYCwgaS5lLgAAAAAAAA5meF9xdW90ZV9zdGFsZQAAAAAAAQAAASJUaGUgcHJpY2UgYW5kIHRpbWVzdGFtcCBvZiB0aGUgUmVmbGVjdG9yIHF1b3RlIHJlY29yZGVkIGF0CmBjb25maXJtX2RlbGl2ZXJ5YCDigJQgaWYgYW4gb3JhY2xlIGlzIGNvbmZpZ3VyZWQsCmByZXNvbHZlX2Z4X3Nob3J0ZmFsbGAgdXNlcyB0aGlzIHJlY29yZGVkIHNuYXBzaG90IGluc3RlYWQgb2YKcmVhZGluZyBhIGxpdmUgcXVvdGUsIGZpeGluZyB0aGUgcmF0ZSBhdCB0aGUgbW9tZW50IHRoZSBkZWxpdmVyeSB3YXMKYXR0ZXN0ZWQgKFBSRCDCpzQuMiBvcHRpb24gKGIpIGZpcnN0LWNhbGxlciBmaXgpLgAAAAAAEWZ4X3JlY29yZGVkX3ByaWNlAAAAAAAACwAAAAAAAAAVZnhfcmVjb3JkZWRfdGltZXN0YW1wAAAAAAAABgAAAE5TZXQgYnkgYHJlc29sdmVfZnhfc2hvcnRmYWxsYCwgb25seSBtZWFuaW5nZnVsIHdoZW4gYG9yYWNsZV9jb25maWdgCmlzIGBTb21lYC4AAAAAAAtmeF9yZXNvbHZlZAAAAAABAAAAZUhvdyBtdWNoIG1vcmUgdGhlIGJ1eWVyIG93ZXMgYmV5b25kIHdoYXQncyBhbHJlYWR5IGVzY3Jvd2VkLCBwZXIKYHJlc29sdmVfZnhfc2hvcnRmYWxsYCdzIGNvbXBhcmlzb24uAAAAAAAAE2Z4X3Nob3J0ZmFsbF9hbW91bnQAAAAACwAAADUwIGlmIGBmeF9zaG9ydGZhbGxfYW1vdW50YCBpcyAwIChubyBkZWFkbGluZSBuZWVkZWQpLgAAAAAAABVmeF9zaG9ydGZhbGxfZGVhZGxpbmUAAAAAAAAGAAAAoWB0cnVlYCBvbmNlIGBmdW5kX2Z4X3Nob3J0ZmFsbGAgaGFzIHBhaWQgdGhlIGNvbXB1dGVkIHRvcC11cCwgb3Igc2V0CmltbWVkaWF0ZWx5IGJ5IGByZXNvbHZlX2Z4X3Nob3J0ZmFsbGAgd2hlbiBubyBzaG9ydGZhbGwgZXhpc3RzCihgZnhfc2hvcnRmYWxsX2Ftb3VudCA9PSAwYCkuAAAAAAAAE2Z4X3Nob3J0ZmFsbF9mdW5kZWQAAAAAAQAAAFxTZXQgYnkgYGNvbmZpcm1fZGVsaXZlcnlgIOKAlCB3aGljaCBgZ3JhZGVfcHJpY2VfYnBzYCBlbnRyeSB0aGUKd2FyZWhvdXNlIG9wZXJhdG9yIGF0dGVzdGVkLgAAAAtncmFkZV9pbmRleAAAAAAEAAAA/FByZS1hZ3JlZWQgZ3JhZGUgLT4gcHJpY2UtbXVsdGlwbGllciB0YWJsZSwgaW4gYmFzaXMgcG9pbnRzIG9mCmB0b3RhbF9hbW91bnRgJ3MgaW1wbGllZCB1bml0IHByaWNlICgxMF8wMDAgPSBmdWxsIHByaWNlKSwgc2V0IGF0CmBpbml0aWFsaXplYCBhbmQgbmV2ZXIgY2hhbmdlZCDigJQgInByZS1hZ3JlZWQsIiBwZXIgdGhlIFBSRCwgbWVhbnMKYWdyZWVkIGJlZm9yZSBkZWxpdmVyeSwgbm90IGRlY2lkZWQgYXQgc2V0dGxlbWVudCB0aW1lLgAAAA9ncmFkZV9wcmljZV9icHMAAAAD6gAAAAQAAADOSW1tdXRhYmxlIGRlc2NyaXB0b3Igb2Ygd2hhdCB0aGUgY29tbWl0bWVudCBpcyBhYm91dCwgc2V0IGF0CmBpbml0aWFsaXplYCAoIzQ1NikuIEFsc28gcmV0dXJuZWQgYnkgYGdldF9tZXRhZGF0YWAsIGluY2x1ZGVkIGluCmBnZXRfY29tbWl0bWVudF92aWV3YCwgYW5kIHB1Ymxpc2hlZCBpbiB0aGUgYENvbW1pdG1lbnRDcmVhdGVkYApjcmVhdGlvbiBldmVudC4AAAAAAARtZXRhAAAH0AAAAA5Db21taXRtZW50TWV0YQAAAAAAjEFkZHJlc3Mgb2YgdGhlIHNldHRsZWQgcHJlZGVjZXNzb3IgY29tbWl0bWVudCB0aGlzIGVzY3JvdyB3YXMgcm9sbGVkCm92ZXIgZnJvbSAoIzQ1MCksIG9yIGBOb25lYCBmb3IgYSBmaXJzdC1zZWFzb24gLyBzdGFuZGFsb25lIGNvbW1pdG1lbnQuAAAAD3ByZXZpb3VzX2VzY3JvdwAAAAPoAAAAEwAAAHlTZXQgYnkgYHJlYWR5X2Zvcl9kZWxpdmVyeWAgd2hlbiB0aGUgcmVtYWluZGVyIGlzIG5vbi16ZXJvIGFuZCBieQpgZnVuZF9yZW1haW5kZXJgIG9uY2UgdGhlIGJ1eWVyJ3Mgc2Vjb25kIGRlcG9zaXQgbGFuZHMuAAAAAAAAEnJlbWFpbmRlcl9kZWFkbGluZQAAAAAABgAAAFJgdHJ1ZWAgb25jZSBgZnVuZF9yZW1haW5kZXJgIGhhcyB0cmFuc2ZlcnJlZCB0aGUgc2Vjb25kLXBoYXNlCnBheW1lbnQgaW50byBlc2Nyb3cuAAAAAAAQcmVtYWluZGVyX2Z1bmRlZAAAAAEAAABYSG93IGxvbmcgdGhlIGJ1eWVyIGhhcyB0byBmdW5kIHRoZSByZW1haW5kZXIgb25jZQpgcmVhZHlfZm9yX2RlbGl2ZXJ5YCBvcGVucyB0aGUgd2luZG93LgAAABVyZW1haW5kZXJfd2luZG93X3NlY3MAAAAAAAAGAAAAh1NldCBieSBgY29uZmlybV9kZWxpdmVyeWA6IHRoZSBjb21iaW5lZCBxdWFudGl0eSB4IGdyYWRlIG11bHRpcGxpZXIsCmluIGJhc2lzIHBvaW50cyBvZiBgdG90YWxfYW1vdW50YCwgdGhhdCBgc2V0dGxlYCBwYXlzIG91dCBhZ2FpbnN0LgAAAAAOc2V0dGxlbWVudF9icHMAAAAAAAQAAABsQ3VycmVudCBsaWZlY3ljbGUgc3RhdGUuIFVwZGF0ZWQgZXhjbHVzaXZlbHkgdGhyb3VnaCBgc2V0X3N0YXR1c2AsCndoaWNoIGFsc28gZW1pdHMgYSBgU3RhdHVzQ2hhbmdlZGAgZXZlbnQuAAAABnN0YXR1cwAAAAAH0AAAAAZTdGF0dXMAAAAAAEJTQUMgb3IgbmF0aXZlLVhMTSB0b2tlbiBjb250cmFjdCB1c2VkIGZvciBhbGwgaW4tZXNjcm93IHRyYW5zZmVycy4AAAAAAAV0b2tlbgAAAAAAABMAAABbRnVsbCBmYWNlIHZhbHVlIG9mIHRoZSBkZWFsIGluIHRoZSBzZXR0bGVtZW50IHRva2VuJ3Mgc21hbGxlc3QgdW5pdAooZS5nLiBzdHJvb3BzIGZvciBYTE0pLgAAAAAMdG90YWxfYW1vdW50AAAACwAAAENBdHRlc3RzIGNyb3AgcHJvZ3Jlc3MgdmlhIGBtYXJrX2NoZWNrcG9pbnRgIGFuZCBgY29uZmlybV9kZWxpdmVyeWAuAAAAABJ3YXJlaG91c2Vfb3BlcmF0b3IAAAAAABM=",
        "AAAAAgAAAHJXaG8gYWJzb3JicyBwcmluY2lwYWwgbG9zdCB0byBhbiBpbnNvbHZlbnQgbGVuZGluZyBwb29sICgjNDMxKS4gQWdyZWVkCm9uY2UsIGluIGBEcmFmdGAsIGFzIHBhcnQgb2YgYFlpZWxkQ29uZmlnYC4AAAAAAAAAAAAKTG9zc0JlYXJlcgAAAAAAAwAAAAAAAAAnVGhlIGJ1eWVyJ3MgbGVncyBhYnNvcmIgdGhlIGxvc3MgZmlyc3QuAAAAAAVCdXllcgAAAAAAAAAAAAB/VGhlIGNvb3BlcmF0aXZlJ3MgbGVncyAoaXRzIG93biByZXNpZHVhbCBmaXJzdCwgdGhlbiBhbnkgbGVuZGVyCmNhcnZlLW91dCB1bmRlciBhIHJlY2VpdmFibGUgYXNzaWdubWVudCkgYWJzb3JiIHRoZSBsb3NzIGZpcnN0LgAAAAALQ29vcGVyYXRpdmUAAAAAAAAAADlFdmVyeSBvd2VkIGxlZyBpcyB3cml0dGVuIGRvd24gaW4gcHJvcG9ydGlvbiB0byBpdHMgc2l6ZS4AAAAAAAAHUHJvUmF0YQA=",
        "AAAAAQAAAEJUaGUgcGFydCBvZiBhIHNldHRsZW1lbnQgdGhlIG1lbWJlcnMgbWF5IGNsYWltIChSdW5nIDIsICMzODggwqc0KS4AAAAAAAAAAAAKTWVtYmVyUG9vbAAAAAAAAwAAAH1MZWRnZXIgdGltZXN0YW1wIGFmdGVyIHdoaWNoIHVuY2xhaW1lZCBzaGFyZXMgbWF5IGJlIHN3ZXB0IHRvIHRoZQpjb29wZXJhdGl2ZS4gYHNldHRsZWAgc2V0cyBpdCB0byBgbm93ICsgY2xhaW1fd2luZG93X3NlY3NgLgAAAAAAAA5jbGFpbV9kZWFkbGluZQAAAAAABgAAAEJIb3cgbWFueSBtZW1iZXJzIGhhdmUgY2xhaW1lZCBzbyBmYXIsIGZvciB0aGUgc3dlZXAgZXZlbnQncyBjb3VudC4AAAAAAA1jbGFpbWVkX2NvdW50AAAAAAAABAAAADFXaGF0IGlzIGxlZnQgdG8gY2xhaW0sIGluIHNldHRsZW1lbnQtdG9rZW4gdW5pdHMuAAAAAAAACXJlbWFpbmluZwAAAAAAAAs=",
        "AAAAAQAAAQxBIGxpdmUgcmF0ZSByZWFkIGZyb20gdGhlIGNvbmZpZ3VyZWQgUmVmbGVjdG9yIG9yYWNsZSwgcmV0dXJuZWQgYnkKYG9yYWNsZV9yYXRlYC4gTWlycm9ycyBSZWZsZWN0b3IncyBvd24gYFByaWNlRGF0YWAgc2hhcGUgKHNlZQpgcmVmbGVjdG9yLnJzYCkgcmF0aGVyIHRoYW4gcmV1c2luZyB0aGF0IHR5cGUgZGlyZWN0bHksIHNpbmNlIHRoaXMgaXMKdGhpcyBjb250cmFjdCdzIG93biBwdWJsaWMgaW50ZXJmYWNlLCBub3QgYSByZS1leHBvcnQgb2YgUmVmbGVjdG9yJ3MuAAAAAAAAAApPcmFjbGVSYXRlAAAAAAACAAABg2BwcmljZSAvIDEwXmRlY2ltYWxzYCBpcyB0aGUgYWN0dWFsIHJhdGUsIHdoZXJlIGBkZWNpbWFsc2AgY29tZXMKZnJvbSB0aGUgb3JhY2xlIGNvbnRyYWN0J3Mgb3duIGBkZWNpbWFscygpYCAoMTQsIGZvciBSZWZsZWN0b3IncwpmaWF0IGV4Y2hhbmdlIHJhdGUgb3JhY2xlIGFzIG9mIHRoaXMgd3JpdGluZykg4oCUIG5vdCBkdXBsaWNhdGVkCmludG8gYE9yYWNsZUNvbmZpZ2AsIHNpbmNlIGl0J3MgYSBwcm9wZXJ0eSBvZiB0aGUgb3JhY2xlLCBub3Qgb2YKdGhpcyBjb21taXRtZW50LCBhbmQgY2FsbGVycyBjYW4gcmVhZCBpdCBkaXJlY3RseSBvZmYgdGhlIG9yYWNsZQpjb250cmFjdCBpZiB0aGV5IG5lZWQgaXQuIEFsd2F5cyAxNCB3aXRoIGEgYHNlY29uZGFyeV9vcmFjbGVgLgAAAAAFcHJpY2UAAAAAAAALAAAAvlRoZSBsZWRnZXIgdGltZXN0YW1wIHRoZSBvcmFjbGUgcmVjb3JkZWQgdGhpcyBxdW90ZSBhdCDigJQgYWxyZWFkeQpjaGVja2VkIGFnYWluc3QgYG1heF9hZ2Vfc2Vjc2AgYnkgdGhlIHRpbWUgdGhpcyBpcyByZXR1cm5lZCwgYnV0CnN1cmZhY2VkIGFueXdheSBzbyBhIGNhbGxlciBjYW4gZGlzcGxheSAiYXMgb2YiIGZyZXNobmVzcy4AAAAAAAl0aW1lc3RhbXAAAAAAAAAG",
        "AAAAAQAAAD1UaGUgcGFuZWwncyBwaGFzZXMgYW5kIGJhbGxvdHMgZm9yIHRoZSBhY3RpdmUgZGlzcHV0ZSAoIzQ0MikuAAAAAAAAAAAAAApQYW5lbFN0YXRlAAAAAAAEAAAAMUJhbGxvdHMgaW4gY29tbWl0IG9yZGVyLCBhdCBtb3N0IG9uZSBwZXIgYXJiaXRlci4AAAAAAAAHYmFsbG90cwAAAAPqAAAH0AAAAAtQYW5lbEJhbGxvdAAAAAB/Vm90ZXMgbWF5IGJlIHJldmVhbGVkIHdoaWxlIGBjb21taXRfZGVhZGxpbmUgPCBub3cgPD0gcmV2ZWFsX2RlYWRsaW5lYC4KQWxzbyBpZGVudGlmaWVzIHRoZSBkaXNwdXRlIHJvdW5kIGluc2lkZSB0aGUgdm90ZSBoYXNoLgAAAAAPY29tbWl0X2RlYWRsaW5lAAAAAAYAAABFVm90ZXMgbWF5IGJlIGNvbW1pdHRlZCB3aGlsZSBgY29tbWl0X29wZW5zIDwgbm93IDw9IGNvbW1pdF9kZWFkbGluZWAuAAAAAAAADGNvbW1pdF9vcGVucwAAAAYAAAAjTGFzdCBzZWNvbmQgYSB2b3RlIG1heSBiZSByZXZlYWxlZC4AAAAAD3JldmVhbF9kZWFkbGluZQAAAAAG",
        "AAAAAgAAAM5QUkQgwqc0LjkncyB0cmFuc3BhcmVuY3kgbGFkZGVyICgjMzc4LCBgZG9jcy90cmFuc3BhcmVuY3ktbGFkZGVyLm1kYCDCpzEpOgpob3cgYHNldHRsZWAgcGF5cyB0aGUgbWVtYmVycycgcGFydC4gRml4ZWQgYXQgYGluaXRpYWxpemVgLCBzbyBhIGJ1eWVyCmZ1bmRzIGEgZGVhbCBrbm93aW5nIGhvdyBpdHMgc2V0dGxlbWVudCB3aWxsIGJlIGRpc3RyaWJ1dGVkLgAAAAAAAAAAAApQYXlvdXRSdW5nAAAAAAADAAAAAAAAAH5SdW5nIDEsIHRoZSBkZWZhdWx0OiBgc2V0dGxlYCBwYXlzIHRoZSBjb29wZXJhdGl2ZSBvbmUgbHVtcCBzdW0gYW5kCnRoZSBjb29wZXJhdGl2ZSBkaXN0cmlidXRlcyBvZmYgY2hhaW4uIE5vIGFsbG9jYXRpb24gcm9vdC4AAAAAAAtUcmFuc3BhcmVudAAAAAAAAAAAb1J1bmcgMjogYHNldHRsZWAgaG9sZHMgYmFjayB0aGUgYWxsb2NhdGVkIHNoYXJlIG9mIHRoZSBwYXltZW50IGFuZAplYWNoIG1lbWJlciBwdWxscyB0aGVpcnMgd2l0aCBgY2xhaW1fc2hhcmVgLgAAAAAMTWVtYmVyQ2xhaW1zAAAAAAAAAOdSdW5nIDM6IGFzIFJ1bmcgMiwgZXhjZXB0IHRoZSBjb29wZXJhdGl2ZSBrZWVwcyBvbmx5IGl0cyBhZ3JlZWQKYGNvb3BfbWFyZ2luX2Jwc2AsIHRoZSByZXN0IGlzIGhlbGQgZm9yIHRoZSBtZW1iZXJzIGJ5IHNoYXJlLCBhbmQKYW55b25lIG1heSBwdXNoIG1lbWJlcnMnIHNoYXJlcyB0byB0aGVpciB3YWxsZXRzIHdpdGggYHB1c2hfc2hhcmVzYC4KUHVsbCBzdGF5cyBhdmFpbGFibGUgdW5kZXJuZWF0aC4AAAAAD0RpcmVjdEJ5RGVmYXVsdAA=",
        "AAAAAQAAApVXaGF0IHRoZSBjb29wZXJhdGl2ZSBjYW4gc3RpbGwgYmUgcGFpZCBieSB0aGlzIGNvbW1pdG1lbnQgKCM0MzMpLCBmb3IgYQpsZW5kZXIgcHJpY2luZyB0aGF0IHBheW1lbnQgc3RyZWFtLgoKYG1pbmAgYW5kIGBtYXhgIGNvdmVyIHBheW1lbnRzICoqZnJvbSBub3cgb24qKiBhbmQgYXJlIGluIHRoZSBzZXR0bGVtZW50CnRva2VuJ3Mgc21hbGxlc3QgdW5pdC4gVGhleSBhcmUgdGhlIGV4dHJlbWVzIG92ZXIgZXZlcnkgdGVybWluYWwgc3RhdHVzCnN0aWxsIHJlYWNoYWJsZSBhdCB0aGUgY3VycmVudCBsZWRnZXIgdGltZSwgc28gYSBjb21taXRtZW50IHRoYXQgaGFzIG5vdApiZWVuIGRlbGl2ZXJlZCBhbHdheXMgaGFzIGBtaW4gPT0gMGA6IGEgY2FuY2VsbGF0aW9uIG9yIGEgZm9yZmVpdHVyZQpyZXR1cm5zIHRoZSBlc2Nyb3cgdG8gdGhlIGJ1eWVyLiBUaGV5IHNheSBub3RoaW5nIGFib3V0ICp3aGVuKiBhIHRlcm1pbmFsCnN0YXR1cyBpcyByZWFjaGVkLgoKQ29tcHV0ZWQgZnJvbSB0aGlzIGNvbnRyYWN0J3Mgb3duIHN0b3JhZ2UgYWxvbmUuIFRva2VucyBzZW50IHRvIHRoZQpjb250cmFjdCBvdXRzaWRlIGl0cyBlbnRyeSBwb2ludHMgYXJlIHRoZXJlZm9yZSBub3QgY291bnRlZCwgYWx0aG91Z2ggYQpmaW5hbCBzd2VlcCB3b3VsZCBwYXkgdGhlbSBvdXQuAAAAAAAAAAAAAApSZWNlaXZhYmxlAAAAAAAFAAAAxlRoZSBsZW5kZXIgbmFtZWQgYnkgdGhlIHJlY2VpdmFibGUgYXNzaWdubWVudCBvbiByZWNvcmQgKCM0MzIpLCBpZgphbnkuIFRoZSBhc3NpZ25tZW50IG1heSBiZSBjYXBwZWQgYmVsb3cgdGhlIHJlbWFpbmluZyBwYXltZW50czsgc2VlCmBnZXRfcmVjZWl2YWJsZWAgZm9yIHRoZSBjYXAgYW5kIHdoYXQgaGFzIGJlZW4gcGFpZCBhZ2FpbnN0IGl0LgAAAAAAC2Fzc2lnbmVkX3RvAAAAA+gAAAATAAAA01doeSB0aGUgcGF5bWVudCBpcyB1bmNlcnRhaW4sIGluIHRoZSBvcmRlciBbYFJpc2tSZWFzb25gXSBkZWNsYXJlcy4KV2hlbiBpdCBpcyBlbXB0eSwgYG1pbiA9PSBtYXhgLiBBIGRpc3B1dGUgZmxhZ2dlZCBsYXRlciBjYW4gc3RpbGwgZW5kIGluCmEgc3BsaXQgb3V0c2lkZSBhbiBlYXJsaWVyIHJhbmdlOyBub3RoaW5nIGJlZm9yZSBpdCBjYW4gcnVsZSB0aGF0IG91dC4AAAAAD2F0X3Jpc2tfcmVhc29ucwAAAAPqAAAH0AAAAApSaXNrUmVhc29uAAAAAAC8VGhlIG1vc3QgdGhlIGNvb3BlcmF0aXZlIGNhbiBzdGlsbCByZWNlaXZlLiBgTm9uZWAgd2hpbGUgYW4KdW5yZXNvbHZlZCBGWCByYXRlIGRlY2lkZXMgdGhlIGFtb3VudDogdGhlIGJ1eWVyJ3MgdG9wLXVwIGhhcyBubwpjZWlsaW5nIHRoaXMgY29udHJhY3Qga25vd3MgYmVmb3JlIGByZXNvbHZlX2Z4X3Nob3J0ZmFsbGAgcnVucy4AAAADbWF4AAAAA+gAAAALAAAALFRoZSBsZWFzdCB0aGUgY29vcGVyYXRpdmUgY2FuIHN0aWxsIHJlY2VpdmUuAAAAA21pbgAAAAALAAAAK1doYXQgdGhlIGNvb3BlcmF0aXZlIGhhcyBhbHJlYWR5IGJlZW4gcGFpZC4AAAAAB3NldHRsZWQAAAAACw==",
        "AAAAAgAAAEdXaHkgYSBbYFJlY2VpdmFibGVgXSBpcyBub3QgeWV0IGEgZml4ZWQgYW1vdW50LCBvciBub3QgeWV0IGNvbGxlY3RhYmxlLgAAAAAAAAAAClJpc2tSZWFzb24AAAAAAAgAAAAAAAAArVRoZSBjb21taXRtZW50IGlzIGZyb3plbi4gSXQgY2FuIHJlc3VtZSB3aGVyZSBpdCBzdG9wcGVkLCBvciBlbmQgaW4gYQpzcGxpdCB0aGF0IGdpdmVzIHRoZSBjb29wZXJhdGl2ZSBhbnl0aGluZyBmcm9tIG5vbmUgdG8gYWxsIG9mIHRoZQplc2Nyb3cgKCM0NDMpLiBUaGUgYm91bmRzIGNvdmVyIGJvdGguAAAAAAAACERpc3B1dGVkAAAAAAAAADZTdGlsbCBgRHJhZnRgOiB0aGUgYnV5ZXIgaGFzIG5vdCBlc2Nyb3dlZCB0aGUgZGVwb3NpdC4AAAAAAAlOb3RGdW5kZWQAAAAAAAAAAAAAgEF0IGxlYXN0IG9uZSBhZHZhbmNlIGlzIG5laXRoZXIgY2xhaW1lZCBub3IgcmVjbGFpbWVkLiBBbiBhZHZhbmNlIHRoZQpjb29wZXJhdGl2ZSBkb2VzIG5vdCBjbGFpbSBpbiB0aW1lIGdvZXMgYmFjayB0byB0aGUgYnV5ZXIuAAAAEUFkdmFuY2VVbnJlc29sdmVkAAAAAAAAAAAAACNUaGUgYnV5ZXIgc3RpbGwgb3dlcyB0aGUgcmVtYWluZGVyLgAAAAARUmVtYWluZGVyVW5mdW5kZWQAAAAAAAAAAAAAO1RoZSB3YXJlaG91c2Ugb3BlcmF0b3IgaGFzIG5vdCBhdHRlc3RlZCBxdWFudGl0eSBhbmQgZ3JhZGUuAAAAABNEZWxpdmVyeVVuY29uZmlybWVkAAAAAAAAAABtYGRlbGl2ZXJ5X2RlYWRsaW5lYCBoYXMgcGFzc2VkIHdpdGhvdXQgYW4gYXR0ZXN0YXRpb24sIHNvIHRoZSBidXllcgpjYW4gdGFrZSBiYWNrIGV2ZXJ5dGhpbmcgc3RpbGwgaW4gZXNjcm93LgAAAAAAAA9EZWxpdmVyeU92ZXJkdWUAAAAAAAAAAD9BbiBvcmFjbGUgaXMgY29uZmlndXJlZCBhbmQgYHJlc29sdmVfZnhfc2hvcnRmYWxsYCBoYXMgbm90IHJ1bi4AAAAADEZ4VW5yZXNvbHZlZAAAAAAAAAA+VGhlIEZYIHRvcC11cCBoYXMgYmVlbiBjb21wdXRlZCBhbmQgdGhlIGJ1eWVyIGhhcyBub3QgcGFpZCBpdC4AAAAAABNGeFNob3J0ZmFsbFVuZnVuZGVkAA==",
        "AAAAAQAAADxZaWVsZCBhY2NvdW50aW5nLCBrZXB0IHN0cmljdGx5IGFwYXJ0IGZyb20gcHJpbmNpcGFsICgjNDI5KS4AAAAAAAAACllpZWxkU3RhdGUAAAAAAAUAAAA6UnVubmluZyB0b3RhbCBvZiBwcmluY2lwYWwgd3JpdHRlbiBvZmYgdG8gcG9vbCBpbnNvbHZlbmN5LgAAAAAADWxvc3NfcmVhbGl6ZWQAAAAAAAALAAAAM1BheW91dHMgb3dlZCBidXQgbm90IHlldCBtYWRlLCBvbGRlc3QgZmlyc3QgKCM0MzEpLgAAAAAHcGVuZGluZwAAAAPqAAAH0AAAABFQZW5kaW5nV2l0aGRyYXdhbAAAAAAAAKlQcmluY2lwYWwgY3VycmVudGx5IHN1cHBsaWVkIHRvIHRoZSBwb29sIChjb3N0IGJhc2lzLCBub3QgbWFya2V0CnZhbHVlKS4gUmVkdWNlZCBhcyB3aXRoZHJhd2FscyByZXR1cm4gcHJpbmNpcGFsLCBhbmQgd3JpdHRlbiBkb3duIGlmCnRoZSBwb29sIHR1cm5zIG91dCB0byBiZSBpbnNvbHZlbnQuAAAAAAAAEnByaW5jaXBhbF9zdXBwbGllZAAAAAAACwAAAD9SdW5uaW5nIHRvdGFsIG9mIHlpZWxkIGRpc3RyaWJ1dGVkIChgWWllbGREaXN0cmlidXRlZGAgZXZlbnRzKS4AAAAAEXlpZWxkX2Rpc3RyaWJ1dGVkAAAAAAAACwAAAIBZaWVsZCB3aXRoZHJhd24gaW50byB0aGUgZXNjcm93IGJ1dCBub3QgeWV0IGRpc3RyaWJ1dGVkLiBPbmx5IGV2ZXIKbm9uLXplcm8gb25jZSBldmVyeSBzdXBwbGllZCB1bml0IG9mIHByaW5jaXBhbCBoYXMgY29tZSBiYWNrLgAAAAp5aWVsZF9oZWxkAAAAAAAL",
        "AAAABQAAAJRFbWl0dGVkIGJ5IGByZXNvbHZlX2Z4X3Nob3J0ZmFsbGAgYWZ0ZXIgdGhlIEZYIHNob3J0ZmFsbCBhbW91bnQgaXMgY29tcHV0ZWQgKCMyMTApLgpgZGVhZGxpbmVgIGlzIDAgd2hlbiBgc2hvcnRmYWxsYCBpcyAwIChubyB0b3AtdXAgd2luZG93IG5lZWRlZCkuAAAAAAAAAApGeFJlc29sdmVkAAAAAAABAAAAC2Z4X3Jlc29sdmVkAAAAAAYAAAB/VGhlIHJhdGUgdGhlIGNvbnZlcnNpb24gYWN0dWFsbHkgdXNlZDogYHJhd19yYXRlYCBjbGFtcGVkIGludG8gdGhlCkZYIGNvbGxhciAoIzQyMSkuIEVxdWFsIHRvIGByYXdfcmF0ZWAgd2hlbiBubyBjb2xsYXIgaXMgc2V0LgAAAAAEcmF0ZQAAAAsAAAAAAAAAMFRoZSBvcmFjbGUncyBvd24gcmF0ZSwgYmVmb3JlIHRoZSBjb2xsYXIgKCM0MjEpLgAAAAhyYXdfcmF0ZQAAAAsAAAAAAAAAAAAAAA5yYXRlX3RpbWVzdGFtcAAAAAAABgAAAAAAAAAAAAAAEWZ4X2FkanVzdGVkX3RvdGFsAAAAAAAACwAAAAAAAAAAAAAACXNob3J0ZmFsbAAAAAAAAAsAAAAAAAAAAAAAAAhkZWFkbGluZQAAAAYAAAAAAAAAAg==",
        "AAAABQAAAENFbWl0dGVkIGJ5IGB0YWxseV9wYW5lbGAgd2hlbiB0aGUgcGFuZWwncyBydWxpbmcgaXMgYXBwbGllZCAoIzQ0MikuAAAAAAAAAAAKUGFuZWxSdWxlZAAAAAAAAQAAAAtwYW5lbF9ydWxlZAAAAAAGAAAAK0NhdGVnb3JpemVkIHJlYXNvbiBvZiB0aGUgcmVzb2x2ZWQgZGlzcHV0ZS4AAAAABnJlYXNvbgAAAAAH0AAAAA1EaXNwdXRlUmVhc29uAAAAAAAAAQAAABRUaGUgd2lubmluZyBvdXRjb21lLgAAAAdvdXRjb21lAAAAB9AAAAANUnVsaW5nT3V0Y29tZQAAAAAAAAAAAAAjVm90ZXMgdGhlIHdpbm5pbmcgb3V0Y29tZSByZWNlaXZlZC4AAAAABXZvdGVzAAAAAAAABAAAAAAAAAA0Q29tbWl0bWVudCBzdGF0dXMgZW50ZXJlZCBhZnRlciBhcHBseWluZyB0aGUgcnVsaW5nLgAAAA10YXJnZXRfc3RhdHVzAAAAAAAH0AAAAAZTdGF0dXMAAAAAAAAAAAAlUHJpbmNpcGFsIGF3YXJkZWQgdG8gdGhlIGNvb3BlcmF0aXZlLgAAAAAAAAtjb29wX2Ftb3VudAAAAAALAAAAAAAAAB9QcmluY2lwYWwgYXdhcmRlZCB0byB0aGUgYnV5ZXIuAAAAAAxidXllcl9hbW91bnQAAAALAAAAAAAAAAI=",
        "AAAAAQAAAmNUaGUgb3B0aW9uYWwgZGVwZWcgY2lyY3VpdCBicmVha2VyICgjNDE3LCBQUkQgwqcxNi4zICJTdGFibGVjb2luIGRlcGVnIG9yCmlzc3VlciBmYWlsdXJlIikuIEFncmVlZCBvbmNlLCBpbiBgRHJhZnRgLCBieSBgY29uZmlndXJlX2RlcGVnX2JyZWFrZXJgCndpdGggYnV5ZXIgKyBjb29wZXJhdGl2ZSBjb25zZW50LCBzbyBib3RoIHNpZGVzIGtub3cgdGhlIHRocmVzaG9sZCwgdGhlCmhvbGQgYW5kIHRoZSBsb3NzLWFsbG9jYXRpb24gcnVsZSBiZWZvcmUgYW55IG1vbmV5IGlzIGVzY3Jvd2VkLgoKYHNldHRsZWAgY29tcGFyZXMgdGhlIHNldHRsZW1lbnQgdG9rZW4ncyBvcmFjbGUgcHJpY2Ugd2l0aCBgcGVnX3ByaWNlYC4KT3V0c2lkZSBgZGVwZWdfdGhyZXNob2xkX2Jwc2Agb2YgaXQsIHNldHRsZW1lbnQgd2FpdHMgaW4gYSBwZWcgaG9sZCBvZiBhdAptb3N0IGBtYXhfaG9sZF9zZWNzYDsgc2VlIGBjaGVja19wZWdgIGZvciBob3cgYSBob2xkIG9wZW5zIGFuZCBjbG9zZXMuCk5vIGFkbWluIGtleSBleGlzdHM6IGV2ZXJ5IGV4aXQgaXMgYSBmcmVzaCBpbi1iYW5kIHF1b3RlIChvcmFjbGUtZHJpdmVuKQpvciB0aGUgaG9sZCBydW5uaW5nIG91dCAodGltZS1kcml2ZW4pLgAAAAAAAAAAC0RlcGVnQ29uZmlnAAAAAAgAAAGTVGhlIGxvc3MtYWxsb2NhdGlvbiBydWxlLCBhcHBsaWVkIG9ubHkgd2hlbiBhIGhvbGQgZXhwaXJlcyB3aXRoIHRoZQp0b2tlbiBzdGlsbCBvZmYgaXRzIHBlZzogdGhlIHNoYXJlIG9mIHRoZSBkZXBlZywgaW4gYmFzaXMgcG9pbnRzLAp0aGUgYnV5ZXIgYmVhcnMgKGAwLi49MTBfMDAwYCkuIGAwYCBsZWF2ZXMgdGhlIGNvb3BlcmF0aXZlJ3MgdG9rZW4KcGF5bWVudCB1bmNoYW5nZWQgKGl0IGJlYXJzIHRoZSBkZXBlZyk7IGAxMF8wMDBgIGdyb3NzZXMgdGhlIHBheW1lbnQKdXAgdG8gaXRzIG9uLXBlZyB2YWx1ZSwgb3V0IG9mIHRoZSBidXllcidzIHJlZnVuZC4gU3ltbWV0cmljOiBhIHRva2VuCnRyYWRpbmcgYWJvdmUgaXRzIHBlZyBzY2FsZXMgdGhlIHBheW1lbnQgZG93biBieSB0aGUgc2FtZSBydWxlLgAAAAAUYnV5ZXJfbG9zc19zaGFyZV9icHMAAAAEAAAAZkxhcmdlc3QgZGV2aWF0aW9uIGZyb20gYHBlZ19wcmljZWAsIGluIGJhc2lzIHBvaW50cyBvZiBpdCwgdGhhdCBzdGlsbApjb3VudHMgYXMgb24tcGVnIChgMS4uPTEwXzAwMGApLgAAAAAAE2RlcGVnX3RocmVzaG9sZF9icHMAAAAABAAAAElNYXhpbXVtIGFnZSwgaW4gc2Vjb25kcywgYSBxdW90ZSBtYXkgaGF2ZSBhbmQgc3RpbGwgYmUgdXNlZC4gTXVzdCBiZQo+IDAuAAAAAAAADG1heF9hZ2Vfc2VjcwAAAAYAAACASG93IGxvbmcsIGluIHNlY29uZHMsIGEgcGVnIGhvbGQgbWF5IGxhc3QgYmVmb3JlIHNldHRsZW1lbnQgZ29lcwphaGVhZCB1bmRlciB0aGUgbG9zcy1hbGxvY2F0aW9uIHJ1bGUgKGAxLi49TUFYX1BFR19IT0xEX1NFQ1NgKS4AAAANbWF4X2hvbGRfc2VjcwAAAAAAAAYAAAAvVGhlIFNFUC00MCBvcmFjbGUgcXVvdGluZyB0aGUgc2V0dGxlbWVudCB0b2tlbi4AAAAAD29yYWNsZV9jb250cmFjdAAAAAATAAAAf1RoZSBwcmljZSB0aGUgdG9rZW4gaXMgbWVhbnQgdG8gaG9sZCwgaW4gdGhlIG9yYWNsZSdzIHJhdyB1bml0cyDigJQKZS5nLiBgMTBeMTRgIGZvciAkMS4wMCBvbiBhIDE0LWRlY2ltYWwgb3JhY2xlLiBNdXN0IGJlID4gMC4AAAAACXBlZ19wcmljZQAAAAAAAAsAAABYRmlhdC9DRVggZmVlZCBmb3IgdGhlIHNldHRsZW1lbnQgdG9rZW4sIGUuZy4gYE90aGVyKFVTREMpYC4gTGVhdmUKdW5zZXQgZm9yIGEgREVYIHF1b3RlLgAAAAtwcmljZV9hc3NldAAAAAPoAAAAEQAAAC5ERVggZmVlZCwgcXVvdGVkIGFzIGBTdGVsbGFyKHRva2VuX2NvbnRyYWN0KWAuAAAAAAANc3RlbGxhcl9hc3NldAAAAAAAA+gAAAAT",
        "AAAAAQAAAIlPbmUgbGVhZiBvZiB0aGUgYWxsb2NhdGlvbiByb290LCB3aXRoIGl0cyBwcm9vZiwgYXMgYHB1c2hfc2hhcmVzYCB0YWtlcyBpdAooIzM3OCkuIFRoZSBzYW1lIGZvdXIgdmFsdWVzIGBjbGFpbV9zaGFyZWAgdGFrZXMgYXMgYXJndW1lbnRzLgAAAAAAAAAAAAALTWVtYmVyU2hhcmUAAAAABAAAABlUaGUgbWVtYmVyJ3Mgc2FsdGVkIGhhc2guAAAAAAAAC21lbWJlcl9oYXNoAAAAA+4AAAAgAAAAIlRoZSBsZWFmJ3MgYm90dG9tLXVwIHNpYmxpbmcgcGF0aC4AAAAAAAVwcm9vZgAAAAAAA+oAAAPuAAAAIAAAAC1UaGUgbWVtYmVyJ3Mgc2hhcmUsIGFzIGNvbW1pdHRlZCBpbiB0aGUgbGVhZi4AAAAAAAAJc2hhcmVfYnBzAAAAAAAABAAAACFUaGUgd2FsbGV0IGNvbW1pdHRlZCBpbiB0aGUgbGVhZi4AAAAAAAAGd2FsbGV0AAAAAAAT",
        "AAAAAQAAADNPbmUgYXJiaXRlcidzIGJhbGxvdCBmb3IgdGhlIGFjdGl2ZSBkaXNwdXRlICgjNDQyKS4AAAAAAAAAAAtQYW5lbEJhbGxvdAAAAAADAAAAG1RoZSBhcmJpdGVyIHRoYXQgY29tbWl0dGVkLgAAAAAHYXJiaXRlcgAAAAATAAAAM1RoZSBoYXNoIGl0IGNvbW1pdHRlZCB0bzsgc2VlIFtgcGFuZWxfY29tbWl0bWVudGBdLgAAAAAKY29tbWl0bWVudAAAAAAD7gAAACAAAACHVGhlIHZvdGUgb25jZSByZXZlYWxlZCwgZW1wdHkgdW50aWwgdGhlbi4gKEEgbGlzdCBvZiBhdCBtb3N0IG9uZToKYE9wdGlvbmAgb2YgYSBjb250cmFjdCBzdHJ1Y3QgaXMgbm90IHN1cHBvcnRlZCBieSBgI1tjb250cmFjdHR5cGVdYC4pAAAAAAR2b3RlAAAD6gAAB9AAAAAJUGFuZWxWb3RlAAAA",
        "AAAAAQAAAMJBIGstb2YtbiBhcmJpdGVyIHBhbmVsIHdpdGggY29tbWl0LXJldmVhbCB2b3RpbmcgKCM0NDIpLiBBZ3JlZWQgb25jZSwgaW4KYERyYWZ0YCwgYnkgYnV5ZXIgKyBjb29wZXJhdGl2ZSB2aWEgYGNvbmZpZ3VyZV9hcmJpdGVyX3BhbmVsYDsgbXV0dWFsbHkKZXhjbHVzaXZlIHdpdGggdGhlIHNpbmdsZS1hcmJpdGVyIGNvbmZpZ3VyYXRpb25zLgAAAAAAAAAAAAtQYW5lbENvbmZpZwAAAAAFAAAAU1RoZSBwYW5lbDogYDEuLj1NQVhfUEFORUxfQVJCSVRFUlNgIGRpc3RpbmN0IGFkZHJlc3Nlcywgbm9uZSBvZiB0aGVtIGEKbmFtZWQgcGFydHkuAAAAAAhhcmJpdGVycwAAA+oAAAATAAAAPFNlY29uZHMgdGhlIGNvbW1pdCBwaGFzZSBsYXN0cyBhZnRlciB0aGUgbmVnb3RpYXRpb24gd2luZG93LgAAABJjb21taXRfd2luZG93X3NlY3MAAAAAAAYAAABBU2Vjb25kcyBhZnRlciBhIGRpc3B1dGUgaXMgZmxhZ2dlZCBiZWZvcmUgdm90ZXMgbWF5IGJlIGNvbW1pdHRlZC4AAAAAAAAXbmVnb3RpYXRpb25fd2luZG93X3NlY3MAAAAABgAAADZTZWNvbmRzIHRoZSByZXZlYWwgcGhhc2UgbGFzdHMgYWZ0ZXIgdGhlIGNvbW1pdCBwaGFzZS4AAAAAABJyZXZlYWxfd2luZG93X3NlY3MAAAAAAAYAAAA5TWF0Y2hpbmcgdm90ZXMgYW4gb3V0Y29tZSBuZWVkcywgaW4gYDEuLj1hcmJpdGVycy5sZW4oKWAuAAAAAAAACXRocmVzaG9sZAAAAAAAAAQ=",
        "AAAAAgAAAEFXaGljaCBwYXJ0eSBhIHBheW91dCAob3IgYSBxdWV1ZWQgcGVuZGluZyB3aXRoZHJhd2FsKSBpcyBvd2VkIHRvLgAAAAAAAAAAAAALUGF5b3V0UGFydHkAAAAAAwAAAAAAAAAXVGhlIGNvbW1pdG1lbnQncyBidXllci4AAAAABUJ1eWVyAAAAAAAAAAAAAB1UaGUgY29tbWl0bWVudCdzIGNvb3BlcmF0aXZlLgAAAAAAAAtDb29wZXJhdGl2ZQAAAAAAAAAANlRoZSBsZW5kZXIgb24gcmVjb3JkIHVuZGVyIGBhc3NpZ25fcmVjZWl2YWJsZWAgKCM0MzIpLgAAAAAABkxlbmRlcgAA",
        "AAAAAQAAAEhPbmUgYWR2YW5jZSB0cmFuY2hlJ3MgY2xhaW0gc3RhdGUuIGBkZWFkbGluZSA9PSAwYCBtZWFucyBub3Qgb3BlbmVkIHlldC4AAAAAAAAAC1RyYW5jaGVWaWV3AAAAAAMAAAAAAAAAB2NsYWltZWQAAAAAAQAAAAAAAAAIZGVhZGxpbmUAAAAGAAAAAAAAAAdleHBpcmVkAAAAAAE=",
        "AAAAAgAAAW9Ib3cgYWxyZWFkeS1jbGFpbWVkIGFkdmFuY2VzIGFyZSB0cmVhdGVkIHdoZW4gYSBjb21taXRtZW50IGlzIG11dHVhbGx5CmNhbmNlbGxlZCB2aWEgW2BFc2Nyb3dDb250cmFjdDo6Y2FuY2VsX3dpdGhfdW53aW5kYF0gKFBSRCDCpzcsICM0NTIpLgoKUmVtYWluaW5nIHVuY2xhaW1lZCBlc2Nyb3cgc3RpbGwgaGVsZCBieSB0aGUgY29udHJhY3QgYWx3YXlzIHJldHVybnMgdG8gdGhlCmJ1eWVyIGltbWVkaWF0ZWx5OyB0aGlzIHNjaGVkdWxlIHJlY29yZHMgdGhlIGFncmVlZCBkaXNwb3NpdGlvbiBvZiBhZHZhbmNlcwp0aGF0IGFscmVhZHkgbGVmdCBlc2Nyb3csIHdpdGggKipubyByZXB1dGF0aW9uIHBlbmFsdHkqKiB0byBlaXRoZXIgcGFydHkuAAAAAAAAAAALVW53aW5kVGVybXMAAAAAAwAAAAAAAABfQWxyZWFkeS1jbGFpbWVkIGFkdmFuY2VzIGFyZSBmb3JnaXZlbjsgdGhlIGNvb3BlcmF0aXZlIHJldGFpbnMgdGhlbQp3aXRoIG5vIGZ1cnRoZXIgb2JsaWdhdGlvbi4AAAAACEZvcmdpdmVuAAAAAQAAAF1BbHJlYWR5LWNsYWltZWQgYWR2YW5jZXMgYXJlIGNyZWRpdGVkL29mZnNldCBhZ2FpbnN0IHRoZSBuYW1lZApzdWNjZXNzb3IgY29tbWl0bWVudCBjb250cmFjdC4AAAAAAAAWT2Zmc2V0QWdhaW5zdFN1Y2Nlc3NvcgAAAAAAAQAAABMAAAABAAAAqUFscmVhZHktY2xhaW1lZCBhZHZhbmNlcyB3aWxsIGJlIHJlcGFpZCBvZmYtY2hhaW4gYnkgdGhlIGdpdmVuIFVuaXgKdGltZXN0YW1wIChzZWNvbmRzKS4gTXVzdCBiZSBzdHJpY3RseSBncmVhdGVyIHRoYW4gdGhlIGN1cnJlbnQgbGVkZ2VyCnRpbWVzdGFtcCBhdCBjYW5jZWxsYXRpb24gdGltZS4AAAAAAAAMUmVwYWlkQnlEYXRlAAAAAQAAAAY=",
        "AAAAAQAAARxUaGUgb3B0aW9uYWwgeWllbGQgc3RyYXRlZ3kgZm9yIHRoZSBpZGxlIGRlcG9zaXQgKCM0MjkpLCBpdHMgZGlzdHJpYnV0aW9uCnBvbGljeSAoIzQzMCkgYW5kIGl0cyBwb29sLWluc29sdmVuY3kgbG9zcyBydWxlICgjNDMxKS4gU2V0IG9uY2UsIGluCmBEcmFmdGAsIGJ5IGBjb25maWd1cmVfeWllbGRgIHdpdGggYnV5ZXIgKyBjb29wZXJhdGl2ZSBjb25zZW50OyBhYnNlbnQKbWVhbnMgdGhlIGVzY3JvdyBuZXZlciBzdXBwbGllcyBhbnl0aGluZyBhbnl3aGVyZSAoUnVuZyAxLCB1bmNoYW5nZWQpLgAAAAAAAAALWWllbGRDb25maWcAAAAABAAAACpXaG8gYWJzb3JicyBhIHBvb2wtaW5zb2x2ZW5jeSBsb3NzICgjNDMxKS4AAAAAAAtsb3NzX2JlYXJlcgAAAAfQAAAACkxvc3NCZWFyZXIAAAAAAPRUaGUgbW9zdCBvZiB0aGUgZGVwb3NpdCwgaW4gYmFzaXMgcG9pbnRzIChgMS4uPTEwXzAwMGApLCB0aGF0IG1heSBiZQpzdXBwbGllZCBhdCBvbmNlLiBUaGUgYW1vdW50IGFjdHVhbGx5IHN1cHBsaWVkIGF0IGBsb2NrYCBpcyB0aGUgc21hbGxlcgpvZiB0aGlzIGNhcCBhbmQgdGhlIGRlcG9zaXQgbWludXMgdHJhbmNoZSAxICh3aGljaCBzdGF5cyBsaXF1aWQsIHNpbmNlCml0IGNhbiBiZSByZWxlYXNlZCBpbW1lZGlhdGVseSkuAAAAE21heF91dGlsaXNhdGlvbl9icHMAAAAABAAAAEpUaGUgbGVuZGluZy1wb29sIChCbGVuZCBhZGFwdGVyKSBjb250cmFjdCB0aGUgaWRsZSBkZXBvc2l0IGlzIHN1cHBsaWVkIHRvLgAAAAAABHBvb2wAAAATAAAAHldobyByZWNlaXZlcyB0aGUgeWllbGQgKCM0MzApLgAAAAAACXJlY2lwaWVudAAAAAAAB9AAAAAOWWllbGRSZWNpcGllbnQAAA==",
        "AAAABQAAAGtFbWl0dGVkIHdoZW4gYHB1c2hfc2hhcmVzYCBwYXlzIGEgbWVtYmVyJ3Mgc2hhcmUgdG8gdGhlaXIgd2FsbGV0ICgjMzc4LApgZG9jcy90cmFuc3BhcmVuY3ktbGFkZGVyLm1kYCDCpzkpLgAAAAAAAAAAC1NoYXJlUHVzaGVkAAAAAAEAAAAMc2hhcmVfcHVzaGVkAAAAAwAAABlUaGUgbWVtYmVyJ3Mgc2FsdGVkIGhhc2guAAAAAAAAC21lbWJlcl9oYXNoAAAAA+4AAAAgAAAAAQAAACNUaGUgbWVtYmVyJ3Mgd2FsbGV0LCBmcm9tIHRoZSBsZWFmLgAAAAAGd2FsbGV0AAAAAAATAAAAAQAAABNBbW91bnQgdHJhbnNmZXJyZWQuAAAAAAZhbW91bnQAAAAAAAsAAAAAAAAAAg==",
        "AAAAAQAAAL5QUkQgwqc0LjIgb3B0aW9uIChiKSdzIEZYLXJlc29sdXRpb24gc3RhdGUuIEFsbCBmaWVsZHMgYXJlIHplcm8vZmFsc2UgZm9yIGEKY29tbWl0bWVudCBpbml0aWFsaXplZCB3aXRob3V0IGFuIGBvcmFjbGVfY29uZmlnYDsgYGNvbmZpZ3VyZWRgIHRlbGxzIHRoZQp0d28gYXBhcnQgd2l0aG91dCBhIHNlY29uZCBzdG9yYWdlIHJlYWQuAAAAAAAAAAAADENvbW1pdG1lbnRGeAAAAAcAAAAAAAAADmFkanVzdGVkX3RvdGFsAAAAAAALAAAAAAAAAApjb25maWd1cmVkAAAAAAABAAAAAAAAAAtxdW90ZV9zdGFsZQAAAAABAAAAAAAAAAhyZXNvbHZlZAAAAAEAAAAAAAAAEHNob3J0ZmFsbF9hbW91bnQAAAALAAAAAAAAABJzaG9ydGZhbGxfZGVhZGxpbmUAAAAAAAYAAAAAAAAAEHNob3J0ZmFsbF9mdW5kZWQAAAAB",
        "AAAAAQAAAUZBIG1lbWJlcidzIFJ1bmcgMyBwdXNoIG9wdC1pbiAoIzM3OSk6IHRoZSB3YWxsZXQgdGhhdCBwcm92ZWQgaXQgaXMgbGl2ZQphbmQgYWdyZWVkIHRvIHJlY2VpdmUgcHVzaGVzLCBjb3VudGVyc2lnbmVkIGJ5IHRoZSBjb29wZXJhdGl2ZS4KCkl0IG5ldmVyIHJvdXRlcyBtb25leS4gV2hlcmUgYSBzaGFyZSBnb2VzIGlzIGZpeGVkIGJ5IHRoZSBsZWFmIGluIHRoZQphbGxvY2F0aW9uIHJvb3QgKGBkb2NzL3RyYW5zcGFyZW5jeS1sYWRkZXIubWRgIMKnNik7IGBwdXNoX3NoYXJlc2Agb25seQpwdXNoZXMgdG8gYSBsZWFmIHdob3NlIHdhbGxldCBpcyB0aGUgYm91bmQgb25lLgAAAAAAAAAAAAxNZW1iZXJXYWxsZXQAAAACAAAARkxlZGdlciB0aW1lc3RhbXAgb2YgdGhlIGJpbmRpbmcsIHdoaWNoIHN0YXJ0cyB0aGUgcmUtYmluZGluZyBjb29sZG93bi4AAAAAAAhib3VuZF9hdAAAAAYAAABEVGhlIGJvdW5kIHdhbGxldDogYW4gYWNjb3VudCAoYEcuLi5gKSBvciBhIGNvbnRyYWN0IHdhbGxldCAoYEMuLi5gKS4AAAAGd2FsbGV0AAAAAAAT",
        "AAAAAQAAATJXaGljaCBSZWZsZWN0b3Igb3JhY2xlIGluc3RhbmNlIGFuZCBhc3NldCBgb3JhY2xlX3JhdGVgIGFuZApgcmVzb2x2ZV9meF9zaG9ydGZhbGxgIHJlYWQgZnJvbSwgaG93IG9sZCBhIHF1b3RlIHRoZXknbGwgYWNjZXB0LCBhbmQKd2hhdCB0aGUgZGVhbCBpcyBhY3R1YWxseSB3b3J0aCBpbiB0aGF0IGN1cnJlbmN5LiBFeGFjdGx5IG9uZSBhc3NldApmaWVsZCBzZWxlY3RzIHRoZSBmZWVkLiBBIGxlZ2FjeSBtYXAgd2l0aCBvbmx5IGBwcmljZV9hc3NldGAgc3RpbGwKZGVjb2RlcyBhcyBhIHN5bWJvbCBxdW90ZSBvbiBQcm90b2NvbCAzMC4AAAAAAAAAAAAMT3JhY2xlQ29uZmlnAAAADQAABABUaGUgZGVhbCdzIHRydWUgdmFsdWUgaW4gdGhlIHNlbGVjdGVkIGFzc2V0LCBpbiB0aGUgc2FtZSAic21hbGxlc3QKdW5pdCwgNyBkZWNpbWFsIHBsYWNlcyIgY29udmVudGlvbiBgdG90YWxfYW1vdW50YCBhbHJlYWR5IHVzZXMKZm9yIHRoZSBzZXR0bGVtZW50IHRva2VuIChzbyBlLmcuIDEgTkdOID09IDEwXzAwMF8wMDAgdW5pdHMgaGVyZSwKbWF0Y2hpbmcgaG93IDEgWExNID09IDEwXzAwMF8wMDAgc3Ryb29wcykg4oCUICoqbm90KiogdGhlIHNhbWUKbnVtYmVyIGFzIGB0b3RhbF9hbW91bnRgLCB3aGljaCBpcyBgZGVub21pbmF0ZWRfYW1vdW50YCdzIHZhbHVlCiphdCB3aGF0ZXZlciByYXRlIGhhcHBlbmVkIHRvIGhvbGQgd2hlbiB0aGUgZGVhbCB3YXMgZnVuZGVkKi4KYHJlc29sdmVfZnhfc2hvcnRmYWxsYCByZXByaWNlcyB0aGlzIGF0IGEgZnJlc2ggcmF0ZTsgdGhlIGdhcApiZXR3ZWVuIHRoYXQgYW5kIHdoYXQncyBhY3R1YWxseSBlc2Nyb3dlZCBpcyBQUkQgwqc0LjIncyBGWCByaXNrLAptYWtlIGNvbmNyZXRlLiBUaGlzIGZpZWxkIGFsd2F5cyB1c2VzIHRoZSA3LWRlY2ltYWwgY29udmVudGlvbjsKYHJlc29sdmVfZnhfc2hvcnRmYWxsYCBjb252ZXJ0cyB0aGUgcmVzdWx0IHRvIHRoZSBzZXR0bGVtZW50IHRva2VuJ3MKb3duIGBkZWNpbWFscygpYCAod2hpY2ggaXMgbm90IG5lY2Vzc2FyaWx5IDcg4oCUIHNlZSAjMjU4KSBiZWZvcmUKY29tcGFyaW5nIGl0IHdpdGggdGhlIGVzY3Jvd2VkIGJhbGFuY2UuIFNlZSB0aGF0IGZ1bmN0aW9uJ3MgZG9jCmNvbW1lbnQgZm9yIHRoZSB3b3JrZWQgZXhhbXBsZS4KCioqTm90KiogdGhlIG9yYWNsZSdzIGBkZWNpbWFscygpYCDigJQgdGhhdCBpcyBhIHByb3BlcnR5IG9mIHRoZQpvcmFjbGUsIHJlYWQgbGl2ZSBhdCBzZXR0bGVtZW50IGFuZCBhc3N1bWVkIGltbXV0YWJsZSAoc2VlCmBkb2NzL3JlZmxlY3Rvci1kZWNpbWFscy1hc3N1bXB0aW9uLm1kYCwgaXNzdWUgIzYzKTsgdGhpcyBmaWVsZCBpcwp0aGUgZGVhbCdzIHZhbHVlIGluIHRoZSBzAAAAEmRlbm9taW5hdGVkX2Ftb3VudAAAAAAACwAAAPdIaWdoZXN0IHJhdGUgYHJlc29sdmVfZnhfc2hvcnRmYWxsYCB3aWxsIGNvbnZlcnQgYXQg4oCUIHRoZSBGWApjb2xsYXIncyBjYXAgKCM0MjEpLiBTYW1lIHVuaXRzIGFzIGBmeF9mbG9vcmAuIEEgcXVvdGUgYWJvdmUgdGhlIGNhcAppcyBjbGFtcGVkIGRvd24gdG8gaXQsIHdoaWNoIGNhcHMgdGhlIGJ1eWVyJ3MgdG9wLXVwLiBgTm9uZWAgbGVhdmVzCnRoZSByYXRlIHVuYm91bmRlZCBhYm92ZS4gTXVzdCBiZSA+IDAgd2hlbiBzZXQuAAAAAAZmeF9jYXAAAAAAA+gAAAALAAABnkxvd2VzdCByYXRlIGByZXNvbHZlX2Z4X3Nob3J0ZmFsbGAgd2lsbCBjb252ZXJ0IGF0IOKAlCB0aGUgRlggY29sbGFyJ3MKZmxvb3IgKCM0MjEsIFBSRCDCpzQuMikuIFNhbWUgdW5pdHMgYXMgYE9yYWNsZVJhdGU6OnByaWNlYCAodGhlCm9yYWNsZSdzIHJhdyBwcmljZSwgc2NhbGVkIGJ5IHRoZSBvcmFjbGUncyBvd24gYGRlY2ltYWxzKClgLCBvcgoxNCBkZWNpbWFscyB3aXRoIGEgYHNlY29uZGFyeV9vcmFjbGVgKS4gQQpxdW90ZSBiZWxvdyB0aGUgZmxvb3IgaXMgY2xhbXBlZCB1cCB0byBpdCwgd2hpY2ggY2FwcyB0aGUKY29vcGVyYXRpdmUncyBkb3duc2lkZS4gYE5vbmVgIGxlYXZlcyB0aGUgcmF0ZSB1bmJvdW5kZWQgYmVsb3cuCk11c3QgYmUgPiAwIHdoZW4gc2V0LCBhbmQgbm8gZ3JlYXRlciB0aGFuIGBmeF9jYXBgLgAAAAAACGZ4X2Zsb29yAAAD6AAAAAsAAABoTWF4aW11bSBhZ2UsIGluIHNlY29uZHMsIGEgcXVvdGUgbWF5IGhhdmUgYW5kIHN0aWxsIGJlIGFjY2VwdGVkIOKAlApQUkQgwqcxNi4zJ3Mgb3JhY2xlIHN0YWxlbmVzcyBib3VuZC4AAAAMbWF4X2FnZV9zZWNzAAAABgAAAD9MYXJnZXN0IGFjY2VwdGVkIGdhcCwgaW4gYnBzIG9mIHRoZSBsb3dlciBwcmljZSAoYDEuLj0xMF8wMDBgKS4AAAAAEm1heF9kaXZlcmdlbmNlX2JwcwAAAAAD6AAAAAQAAACrVGhlIFJlZmxlY3RvciBvcmFjbGUgY29udHJhY3QgdG8gY2FsbCDigJQgZS5nLiB0aGUgdGVzdG5ldAoiRmlhdCBleGNoYW5nZSByYXRlcyIgaW5zdGFuY2UsIGBDQ1NTT0hUQkwzTEVXVUNCQkVCNU5KRkMyT0tGUkM3NE9XRUlKSVpMUkpCR0FBVTRWTVU1TlY0V2AKKHNlZSBgcmVmbGVjdG9yLnJzYCkuAAAAAA9vcmFjbGVfY29udHJhY3QAAAAAEwAAAD5GaWF0L0NFWCBmZWVkLCBlLmcuIGBPdGhlcihFVVIpYC4gTGVhdmUgdW5zZXQgZm9yIGEgREVYIHF1b3RlLgAAAAAAC3ByaWNlX2Fzc2V0AAAAA+gAAAARAAAAN09wdGlvbmFsIHNlY29uZCBTRVAtNDAgc291cmNlIGZvciB0aGUgc2FtZSBwYWlyICgjNDE5KS4AAAAAEHNlY29uZGFyeV9vcmFjbGUAAAPoAAAAEwAAADhTeW1ib2wgYXQgdGhlIHNlY29uZCBzb3VyY2UsIGlmIG5vdCB0aGUgcHJpbWFyeSdzIGFzc2V0LgAAABVzZWNvbmRhcnlfcHJpY2VfYXNzZXQAAAAAAAPoAAAAEQAAACZMaWtld2lzZSwgYXMgYSB0b2tlbiBjb250cmFjdCBhZGRyZXNzLgAAAAAAF3NlY29uZGFyeV9zdGVsbGFyX2Fzc2V0AAAAA+gAAAATAAAALkRFWCBmZWVkLCBxdW90ZWQgYXMgYFN0ZWxsYXIodG9rZW5fY29udHJhY3QpYC4AAAAAAA1zdGVsbGFyX2Fzc2V0AAAAAAAD6AAAABMAAAA7QXZlcmFnZSB0aGlzIG1hbnkgcmVjZW50IHJlY29yZHMgKGAyLi49MTJgKSBieSB0aW1lICgjNDIwKS4AAAAADHR3YXBfcmVjb3JkcwAAA+gAAAAEAAAAIUhvdyBmYXIgYmFjayB0aGUgYXZlcmFnZSByZWFjaGVzLgAAAAAAABB0d2FwX3dpbmRvd19zZWNzAAAD6AAAAAY=",
        "AAAABQAAAIpFbWl0dGVkIGJ5IGByZXNvbHZlX2Rpc3B1dGVgLCBgZXhwaXJlX2Rpc3B1dGVfd2luZG93YCwgYHJlc29sdmVfZGlzcHV0ZV9zcGxpdGAsCmFuZCBgYXJiaXRlcl9ydWxlX3NwbGl0YCB3aGVuIGEgZGlzcHV0ZSBlbmRzICgjMjA4LCAjNDQzKS4AAAAAAAAAAAAMRGlzcHV0ZUVuZGVkAAAAAQAAAA1kaXNwdXRlX2VuZGVkAAAAAAAAAgAAABpIb3cgdGhlIGRpc3B1dGUgY29uY2x1ZGVkLgAAAAAAB291dGNvbWUAAAAH0AAAAA5EaXNwdXRlT3V0Y29tZQAAAAAAAQAAAIZTdGF0dXMgdGhlIGNvbW1pdG1lbnQgdHJhbnNpdGlvbmVkIGludG8gKGBkaXNwdXRlX3ByZV9zdGF0dXNgIG9uIHJlc3VtZSwKb3IgYFN0YXR1czo6U2V0dGxlZEJ5U3BsaXRgIG9uIHNwbGl0L2FyYml0cmF0ZWQgdGVybWluYXRpb24pLgAAAAAACHJlc3RvcmVkAAAH0AAAAAZTdGF0dXMAAAAAAAAAAAAC",
        "AAAABQAAAJRFbWl0dGVkIGJ5IGBhcmJpdGVyX3J1bGVgIHdoZW4gdGhlIGNvbmZpZ3VyZWQgYXJiaXRlciBpc3N1ZXMgYSBiaW5kaW5nCmRpc3B1dGUgcnVsaW5nIGFmdGVyIHRoZSBuZWdvdGlhdGlvbiB3aW5kb3cgaGFzIHN0cmljdGx5IHBhc3NlZAooIzQ0NCwgIzQ0OSkuAAAAAAAAAAxEaXNwdXRlUnVsZWQAAAABAAAADWRpc3B1dGVfcnVsZWQAAAAAAAAGAAAALkNvbmZpZ3VyZWQgYXJiaXRlciB0aGF0IGF1dGhvcml6ZWQgdGhlIHJ1bGluZy4AAAAAAAdhcmJpdGVyAAAAABMAAAABAAAAK0NhdGVnb3JpemVkIHJlYXNvbiBvZiB0aGUgcmVzb2x2ZWQgZGlzcHV0ZS4AAAAABnJlYXNvbgAAAAAH0AAAAA1EaXNwdXRlUmVhc29uAAAAAAAAAQAAAB9CaW5kaW5nIHJ1bGluZyBvdXRjb21lIGFwcGxpZWQuAAAAAAdvdXRjb21lAAAAB9AAAAANUnVsaW5nT3V0Y29tZQAAAAAAAAAAAAA0Q29tbWl0bWVudCBzdGF0dXMgZW50ZXJlZCBhZnRlciBhcHBseWluZyB0aGUgcnVsaW5nLgAAAA10YXJnZXRfc3RhdHVzAAAAAAAH0AAAAAZTdGF0dXMAAAAAAAAAAABCVG9rZW4gYW1vdW50IHRyYW5zZmVycmVkIHRvIHRoZSBjb29wZXJhdGl2ZSBhcyBwYXJ0IG9mIHRoZSBydWxpbmcuAAAAAAALY29vcF9hbW91bnQAAAAACwAAAAAAAAA8VG9rZW4gYW1vdW50IHRyYW5zZmVycmVkIHRvIHRoZSBidXllciBhcyBwYXJ0IG9mIHRoZSBydWxpbmcuAAAADGJ1eWVyX2Ftb3VudAAAAAsAAAAAAAAAAg==",
        "AAAABQAAAHJFbWl0dGVkIGJ5IGBleHBpcmVfZHJhZnRgIHdoZW4gYW4gdW5sb2NrZWQgYERyYWZ0YCBjb21taXRtZW50IGlzIGNsb3NlZApzdHJpY3RseSBwYXN0IGl0cyBgZHJhZnRfZGVhZGxpbmVgICgjNDU0KS4AAAAAAAAAAAAMRHJhZnRFeHBpcmVkAAAAAQAAAA1kcmFmdF9leHBpcmVkAAAAAAAAAgAAACVUaGUgZXhwaXJlZCBkcmFmdCBkZWFkbGluZSB0aW1lc3RhbXAuAAAAAAAADmRyYWZ0X2RlYWRsaW5lAAAAAAAGAAAAAAAAAE9XaGV0aGVyIGEgcHJlLWxvY2sgYWxsb2NhdGlvbiBsZWRnZXIgZW50cnkgd2FzIHJlbW92ZWQgZnJvbSBwZXJzaXN0ZW50IHN0b3JhZ2UuAAAAABNhbGxvY2F0aW9uX3JlbGVhc2VkAAAAAAEAAAAAAAAAAg==",
        "AAAABQAAAC9FbWl0dGVkIHdoZW4gYSBtZW1iZXIgcHVsbHMgdGhlaXIgc2hhcmUgKCMzODgpLgAAAAAAAAAADFNoYXJlQ2xhaW1lZAAAAAEAAAANc2hhcmVfY2xhaW1lZAAAAAAAAAQAAAAAAAAAC21lbWJlcl9oYXNoAAAAA+4AAAAgAAAAAQAAAAAAAAAGd2FsbGV0AAAAAAATAAAAAQAAAAAAAAAGYW1vdW50AAAAAAALAAAAAAAAAAAAAAAOcG9vbF9yZW1haW5pbmcAAAAAAAsAAAAAAAAAAg==",
        "AAAABQAAADtFbWl0dGVkIGJ5IGBzZXR0bGVgIHdoZW4gdGhlIG9uLWNoYWluIHN3YXAgc3VjY2VlZHMgKCM0MjMpLgAAAAAAAAAADFN3YXBFeGVjdXRlZAAAAAEAAAANc3dhcF9leGVjdXRlZAAAAAAAAAQAAAArVGhlIGNvb3BlcmF0aXZlIHJlY2VpdmluZyB0aGUgcGF5b3V0IGFzc2V0LgAAAAACdG8AAAAAABMAAAABAAAALkFtb3VudCBvZiBzZXR0bGVtZW50IHRva2VuIHNlbnQgdG8gdGhlIHJvdXRlci4AAAAAAAlhbW91bnRfaW4AAAAAAAALAAAAAAAAADNBbW91bnQgb2YgcGF5b3V0IGFzc2V0IHJlY2VpdmVkIGJ5IHRoZSBjb29wZXJhdGl2ZS4AAAAACmFtb3VudF9vdXQAAAAAAAsAAAAAAAAAKlRoZSBwYXlvdXQgYXNzZXQgdGhlIGNvb3BlcmF0aXZlIHJlY2VpdmVkLgAAAAAADHBheW91dF9hc3NldAAAABMAAAABAAAAAg==",
        "AAAABQAAAKJFbWl0dGVkIGJ5IGBhZGRfdHJhbmNoZWAgYWZ0ZXIgYSBjb25zZW50ZWQgbWlkLXNlYXNvbiB0cmFuY2hlIGlzIGZ1bmRlZAppbnRvIGVzY3JvdyBhbmQgaXRzIGNsYWltIHdpbmRvdyBvcGVucyAoIzQ0MCkuIGB0cmFuY2hlYCBpcyBpdHMgMS1iYXNlZAppbmRleCAoMywgNCwgLi4uKS4AAAAAAAAAAAAMVHJhbmNoZUFkZGVkAAAAAQAAAA10cmFuY2hlX2FkZGVkAAAAAAAABAAAAAAAAAAHdHJhbmNoZQAAAAAEAAAAAQAAAAAAAAADYnBzAAAAAAQAAAAAAAAAAAAAAAZhbW91bnQAAAAAAAsAAAAAAAAAAAAAAAhkZWFkbGluZQAAAAYAAAAAAAAAAg==",
        "AAAAAQAAAF5QcmUtYWdyZWVkIGFyYml0cmF0aW9uIHBhcmFtZXRlcnMgc2V0IG9uY2UgaW4gYERyYWZ0YCBieSBidXllciBhbmQKY29vcGVyYXRpdmUgY29uc2VudCAoIzQ0NikuAAAAAAAAAAAADUFyYml0ZXJDb25maWcAAAAAAAAFAAAARkRlc2lnbmF0ZWQgYXJiaXRlciBhZGRyZXNzIGF1dGhvcml6ZWQgdG8gYWNjZXB0IGFuZCBydWxlIG9uIGEgZGlzcHV0ZS4AAAAAAAdhcmJpdGVyAAAAABMAAABoTm8tc2hvdyBib25kIHBvc3RlZCBieSB0aGUgYXJiaXRlciB1cG9uIGNhbGxpbmcgYGFjY2VwdF9hcmJpdHJhdGlvbmAuCk11c3QgYmUgaW4gYDAuLj1NQVhfVE9UQUxfQU1PVU5UYC4AAAALYm9uZF9hbW91bnQAAAAACwAAAMZCdXllcidzIHNoYXJlIG9mIGBmZWVfYW1vdW50YCwgaW4gYmFzaXMgcG9pbnRzIChgMC4uPTEwXzAwMGApLgpCdXllciBwYXlzIGBmZWVfYW1vdW50ICogYnV5ZXJfZmVlX2JwcyAvIDEwXzAwMGA7IGNvb3BlcmF0aXZlIHBheXMKYGZlZV9hbW91bnQgLSBidXllcl9mZWVgIHNvIGJvdGggc2hhcmVzIHN1bSB0byBgZmVlX2Ftb3VudGAgZXhhY3RseS4AAAAAAA1idXllcl9mZWVfYnBzAAAAAAAABAAAAGFUb3RhbCBhcmJpdHJhdGlvbiBmZWUgaW4gdGhlIHNldHRsZW1lbnQgdG9rZW4ncyBzbWFsbGVzdCB1bml0LgpNdXN0IGJlIGluIGAwLi49TUFYX1RPVEFMX0FNT1VOVGAuAAAAAAAACmZlZV9hbW91bnQAAAAAAAsAAACQRHVyYXRpb24gKGluIHNlY29uZHMpIGFmdGVyIGFjY2VwdGFuY2Ugd2l0aGluIHdoaWNoIHRoZSBhcmJpdGVyIG11c3QKaXNzdWUgYSBydWxpbmcgYmVmb3JlIGBmb3JmZWl0X2FyYml0ZXJfYm9uZGAgYmVjb21lcyBjYWxsYWJsZS4gTXVzdCBiZSA+IDAuAAAAEnJ1bGluZ193aW5kb3dfc2VjcwAAAAAABg==",
        "AAAAAgAAAXZDYXRlZ29yaXplZCByZWFzb24gY29kZSBmb3IgZmxhZ2dpbmcgYSBkaXNwdXRlICgjNDQ5KS4KCkVhY2ggdmFsaWQgcmVhc29uIG1hcHMgdG8gYW4gZXhwbGljaXQgYWxsb3dsaXN0IG9mIFtgUnVsaW5nT3V0Y29tZWBdcwplbmZvcmNlZCBvbi1jaGFpbiBieSBgYXJiaXRlcl9ydWxlYC4gW2BTZWxmOjpHcmFkZWBdIGlzIGRlbGliZXJhdGVseQpyZWplY3RlZCBhdCBmbGFnIHRpbWUgd2l0aCBbYEVycm9yOjpHcmFkZURpc3B1dGVVc2VPcGVyYXRvckFwcGVhbHNgXSBzbwpjYWxsZXJzIGFyZSBwb2ludGVkIGRpcmVjdGx5IHRvIHRoZSB3YXJlaG91c2Ugb3BlcmF0b3IncyBncmFkaW5nIGFwcGVhbHMKcHJvY2VzcyAoYGRvY3MvZGlzcHV0ZS1zY29wZS5tZGApLgAAAAAAAAAAAA1EaXNwdXRlUmVhc29uAAAAAAAABgAAAAAAAAA8QWxsZWdlZCBmYWlsdXJlIGJ5IHRoZSBjb29wZXJhdGl2ZSB0byBkZWxpdmVyIGFzIGNvbnRyYWN0ZWQuAAAAC05vbkRlbGl2ZXJ5AAAAAAAAAABHQ29udGVzdGVkIGRlbGl2ZXJlZCBxdWFudGl0eSBvciBzaG9ydGZhbGwgb3V0c2lkZSBzdGFuZGFyZCBhdHRlc3RhdGlvbi4AAAAACFF1YW50aXR5AAAAAAAAAD9BbGxlZ2VkIGJhZC1mYWl0aCBjb25kdWN0IG9yIGNvbnRyYWN0IGJyZWFjaCBieSBhIGNvdW50ZXJwYXJ0eS4AAAAAE0NvdW50ZXJwYXJ0eUNvbmR1Y3QAAAAAAAAAAEFDb250ZXN0ZWQgcmVtYWluZGVyLCBGWCB0b3AtdXAsIG9yIHNldHRsZW1lbnQgcGF5bWVudCBvYmxpZ2F0aW9uLgAAAAAAAAdQYXltZW50AAAAAAAAAABvR2VuZXJhbCBkaXNwdXRlIHJlYXNvbiBub3QgY292ZXJlZCBieSBhIG5hcnJvd2VyIGNhdGVnb3J5IChhbHNvIHRoZQpkZWZhdWx0IHJlY29yZGVkIGJ5IGxlZ2FjeSBgZmxhZ19kaXNwdXRlYCkuAAAAAAVPdGhlcgAAAAAAAAAAAADAQ29udGVzdGVkIGNyb3AgcXVhbGl0eSBncmFkZSDigJQgcmVqZWN0ZWQgb24tY2hhaW4gd2l0aApbYEVycm9yOjpHcmFkZURpc3B1dGVVc2VPcGVyYXRvckFwcGVhbHNgXTsgbXVzdCBnbyB0aHJvdWdoIHRoZQp3YXJlaG91c2Ugb3BlcmF0b3IncyBncmFkaW5nIGFwcGVhbHMgcHJvY2VzcyBwZXIgYGRvY3MvZGlzcHV0ZS1zY29wZS5tZGAuAAAABUdyYWRlAAAA",
        "AAAAAgAAAKhCaW5kaW5nIHJlc29sdXRpb24gb3V0Y29tZSBhbiBhcmJpdGVyIChgYXJiaXRlcl9ydWxlYCkgb3IgYW4gYXJiaXRlciBwYW5lbAooYHRhbGx5X3BhbmVsYCkgbWF5IG9yZGVyIG9uY2UgdGhlIG5lZ290aWF0aW9uIHdpbmRvdyBoYXMgc3RyaWN0bHkgcGFzc2VkCigjNDQ0LCAjNDQ5LCAjNDQyKS4AAAAAAAAADVJ1bGluZ091dGNvbWUAAAAAAAAGAAAAAAAAAEhMaWZ0IHRoZSBkaXNwdXRlIGZyZWV6ZSBhbmQgcmVzdG9yZSBgZGlzcHV0ZV9wcmVfc3RhdHVzYDsgbm8gZnVuZHMgbW92ZS4AAAAGUmVzdW1lAAAAAAAAAAAAXVVud2luZCB0aGUgY29tbWl0bWVudCAoYFN0YXR1czo6Q2FuY2VsbGVkYCkgYW5kIHJlZnVuZCB0aGUgY3VycmVudAplc2Nyb3cgYmFsYW5jZSB0byBgYnV5ZXJgLgAAAAAAAA9DYW5jZWxBbmRSZWZ1bmQAAAAAAAAAAGdSZWNvcmQgY29vcGVyYXRpdmUgbm9uLWRlbGl2ZXJ5IChgU3RhdHVzOjpGb3JmZWl0ZWRgKSBhbmQgcmVmdW5kIHRoZQpjdXJyZW50IGVzY3JvdyBiYWxhbmNlIHRvIGBidXllcmAuAAAAAA5Gb3JmZWl0VG9CdXllcgAAAAAAAAAAAGFSZWNvcmQgYnV5ZXIgZGVmYXVsdCAoYFN0YXR1czo6RGVmYXVsdGVkYCkgYW5kIHN3ZWVwIHRoZSBjdXJyZW50IGVzY3JvdwpiYWxhbmNlIHRvIGBjb29wZXJhdGl2ZWAuAAAAAAAAFERlZmF1bHRUb0Nvb3BlcmF0aXZlAAAAAAAAAJdTZXR0bGUgdGhlIGRpc3B1dGUgKGBTdGF0dXM6OlNldHRsZWRgKSBieSBzcGxpdHRpbmcgdGhlIGN1cnJlbnQgZXNjcm93CmJhbGFuY2UgYmV0d2VlbiBgY29vcGVyYXRpdmVgIChgY29vcF9icHMgLyAxMF8wMDBgKSBhbmQgYGJ1eWVyYCAodGhlCnJlbWFpbmRlcikuAAAAAApTcGxpdEZ1bmRzAAAAAAAAAAAAy1VwaG9sZCB0aGUgb3BlcmF0b3IncyBhdHRlc3RhdGlvbjogcGF5IGV4YWN0bHkgd2hhdCBgc2V0dGxlYCB3b3VsZCBwYXkKYW5kIGVudGVyIGBTdGF0dXM6OlNldHRsZWRgICgjNDQxKS4gT25seSBmb3IgYSBkaXNwdXRlIGZsYWdnZWQgZnJvbQpgRGVsaXZlcmVkYCwgd2l0aCBldmVyeXRoaW5nIGBzZXR0bGVgIHJlcXVpcmVzIGFscmVhZHkgcmVzb2x2ZWQuAAAAABBTZXR0bGVBc0F0dGVzdGVk",
        "AAAABQAAAJdFbWl0dGVkIGJ5IGBmbGFnX2Rpc3B1dGVgICh3aGVuIGBldmlkZW5jZV9oYXNoYCBpcyBgU29tZWApIGFuZCBgYWRkX2V2aWRlbmNlYAp3aGVuZXZlciBhIG5hbWVkIHBhcnR5IGFuY2hvcnMgYSBkaXNwdXRlIGV2aWRlbmNlIGRpZ2VzdCBvbiBjaGFpbiAoIzQ0NSkuAAAAAAAAAAANRXZpZGVuY2VBZGRlZAAAAAAAAAEAAAAOZXZpZGVuY2VfYWRkZWQAAAAAAAMAAAAvTmFtZWQgcGFydHkgdGhhdCBzdWJtaXR0ZWQgdGhlIGV2aWRlbmNlIGRpZ2VzdC4AAAAACXN1Ym1pdHRlcgAAAAAAABMAAAABAAAAP0ZpeGVkIDMyLWJ5dGUgZGlnZXN0IGFuY2hvcmluZyB0aGUgb2ZmLWNoYWluIGV2aWRlbmNlIGFydGlmYWN0LgAAAAANZXZpZGVuY2VfaGFzaAAAAAAAA+4AAAAgAAAAAAAAAEFaZXJvLWJhc2VkIGluZGV4IG9mIHRoaXMgZW50cnkgaW4gdGhlIGNvbW1pdG1lbnQncyBldmlkZW5jZSBsaXN0LgAAAAAAAAVpbmRleAAAAAAAAAQAAAAAAAAAAg==",
        "AAAABQAABABQdWJsaXNoZWQgb24gZXZlcnkgcmVhbCBzdGF0dXMgdHJhbnNpdGlvbiDigJQgYGxvY2tgLCBib3RoIGFkdmFuY2UKcmVsZWFzZXMsIGNoZWNrcG9pbnQsIGRlbGl2ZXJ5IGNvbmZpcm1hdGlvbiwgc2V0dGxlbWVudCwgY2FuY2VsbGF0aW9uLApib3RoIGRlZmF1bHQgcGF0aHMsIGFuZCB0aGUgZGlzcHV0ZSBmcmVlemUvcmVzdW1lIHBhaXIuIEV2ZXJ5IGVtaXNzaW9uCnBvaW50IGlzIGBzZXRfc3RhdHVzYCAodGhlIG9ubHkgcGxhY2UgYHN0YXR1c2AgaXMgYXNzaWduZWQgYWZ0ZXIKYGluaXRpYWxpemVgKSwgc28gYSBmdXR1cmUgdHJhbnNpdGlvbiBnZXRzIGFuIGV2ZW50IGJ5IGNvbnN0cnVjdGlvbgpyYXRoZXIgdGhhbiBieSByZW1lbWJlcmluZyB0byBhZGQgb25lLgoKQm90aCBzdGF0dXNlcyByaWRlIGFzIHRvcGljcywgaW4gdGhlIHNoYXBlIFNFUC00MSdzIGB0cmFuc2ZlcmAgdXNlcwooaW5kZXhlZCBkaW1lbnNpb25zIGZpcnN0LCBwYXlsb2FkIHNlY29uZCk6IGFuIG9mZi1jaGFpbiBjb25zdW1lciBjYW4KdG9waWMtZmlsdGVyIGZvciBhIHNwZWNpZmljIHRyYW5zaXRpb24g4oCUIGUuZy4gZXZlcnl0aGluZyB0aGF0IGp1c3QKYmVjYW1lIGBEZWZhdWx0ZWRgIOKAlCBpbnN0ZWFkIG9mIGZldGNoaW5nIGV2ZXJ5IGV2ZW50IGFuZCBkZWNvZGluZyBkYXRhLgpgaW5pdGlhbGl6ZWAgZGVsaWJlcmF0ZWx5IGRvZXNuJ3QgZW1pdCBhIGBTdGF0dXNDaGFuZ2VkYDogYSBjb21taXRtZW50CmJlaW5nIGNyZWF0ZWQgaW4gYERyYWZ0YCBpcyBhbiBpbml0aWFsIHN0YXRlLCBub3QgYSB0cmFuc2l0aW9uIGludG8gb25lCihpdCBwdWJsaXNoZXMgdGhlIHNlcGFyYXRlIGBDb21taXRtZW50Q3JlYXRlZGAgZXZlbnQgaW5zdGVhZCkuCgpBZGRlZCBmb3IgIzY5LCB3aGljaCBhc2tlZCB3aGV0aGVyIGFuIGluZGV4ZXIgd291bGQgYmVuZWZpdDogbm9uZQpleGlzdHMgeWV0LCBidXQgdGhlIEFQSSdzIGNhY2hlIGlzIHJlYWQtdHJpZ2dlcmVkIHByZWNpc2VseSBiZWNhdXNlCnRoZXJlIGlzIG5vIGNoZWFwZXIgAAAAAAAAAA1TdGF0dXNDaGFuZ2VkAAAAAAAAAQAAAA5zdGF0dXNfY2hhbmdlZAAAAAAAAgAAAIRQcmV2aW91cyBzdGF0dXMsIGluZGV4ZWQgYXMgYSBTb3JvYmFuIGV2ZW50IHRvcGljIHNvIG9mZi1jaGFpbgpjb25zdW1lcnMgY2FuIGZpbHRlciBieSB0cmFuc2l0aW9uIChlLmcuIGV2ZXJ5dGhpbmcg4oaSIGBEZWZhdWx0ZWRgKS4AAAAEZnJvbQAAB9AAAAAGU3RhdHVzAAAAAAABAAAALU5ldyBzdGF0dXMsIGluZGV4ZWQgYXMgYSBTb3JvYmFuIGV2ZW50IHRvcGljLgAAAAAAAAJ0bwAAAAAH0AAAAAZTdGF0dXMAAAAAAAEAAAAA",
        "AAAAAgAAAPBUaGUgdGltZXN0YW1wLCBpZiBhbnksIHRoYXQgYm91bmRzIGEgY2FsbGFibGUgYWN0aW9uLiBUaGUgdmFyaWFudCBzYXlzCndoaWNoIHNpZGUgb2YgdGhlIGJvdW5kYXJ5IHRoZSBhY3Rpb24gbGl2ZXMgb24sIHNvIGEgY2xpZW50IGNhbiB0ZWxsCiJjbGFpbSBjbG9zZXMgYXQgVCIgZnJvbSAiZXhwaXJ5IG9wZW5zIGp1c3QgYWZ0ZXIgVCIgd2l0aG91dCBrbm93aW5nCmVhY2ggZnVuY3Rpb24ncyBndWFyZCBieSBoZWFydC4AAAAAAAAADkFjdGlvbkRlYWRsaW5lAAAAAAADAAAAAAAAADNObyBkZWFkbGluZSBnYXRlcyB0aGlzIGFjdGlvbiBpbiB0aGUgY3VycmVudCBzdGF0ZS4AAAAABE5vbmUAAAABAAAALExlZ2FsIHdoaWxlIGBlbnYubGVkZ2VyKCkudGltZXN0YW1wKCkgPD0gVGAuAAAACUluY2x1c2l2ZQAAAAAAAAEAAAAGAAAAAQAAACpMZWdhbCBvbmNlIGBlbnYubGVkZ2VyKCkudGltZXN0YW1wKCkgPiBUYC4AAAAAAAlFeGNsdXNpdmUAAAAAAAABAAAABg==",
        "AAAAAQAAAMJDb21taXRtZW50IG1ldGFkYXRhIHNldCBvbmNlIGF0IGBpbml0aWFsaXplYCBhbmQgbmV2ZXIgY2hhbmdlZDoKd2hhdCB0aGUgZGVhbCBpcyBhYm91dCAoY3JvcCwgcmVnaW9uLCBzZWFzb24pIGFuZCB0aGUgaGFzaCBvZiB0aGUKc2lnbmVkIG9mZi1jaGFpbiBhZ3JlZW1lbnQgdGhlIG9uLWNoYWluIHRlcm1zIG11c3QgbWF0Y2ggKCM0NTYpLgAAAAAAAAAAAA5Db21taXRtZW50TWV0YQAAAAAABAAAAG9TSEEtMjU2IG9mIHRoZSBzaWduZWQgbGVnYWwgYWdyZWVtZW50LCBzbyBlaXRoZXIgcGFydHkgY2FuIHByb3ZlIHRoZQpwYXBlciBkb2N1bWVudCBtYXRjaGVzIHRoZSBvbi1jaGFpbiB0ZXJtcy4AAAAADmFncmVlbWVudF9oYXNoAAAAAAPuAAAAIAAAAAAAAAAEY3JvcAAAABEAAAAAAAAABnJlZ2lvbgAAAAAAEQAAAAAAAAAGc2Vhc29uAAAAAAAE",
        "AAAAAQAABABBIHN0YWJsZSwgdmVyc2lvbmVkIHJlYWQgbW9kZWwgZm9yIGEgY29tbWl0bWVudCAoIzI1NikuCgpbYENvbW1pdG1lbnRgXSBpcyB0aGUgc3RvcmFnZSBzdHJ1Y3Q6IGV2ZXJ5IGZpZWxkIGV4aXN0cyBiZWNhdXNlIHNvbWUgZ3VhcmQKb3IgcGF5b3V0IG5lZWRzIGl0IG9uIGNoYWluLCBhbmQgaXRzIHNoYXBlIGlzIGZyZWUgdG8gY2hhbmdlIGZvciBzdG9yYWdlCnJlYXNvbnMuIE9mZi1jaGFpbiBjbGllbnRzIHJlYWQgdGhpcyB2aWV3IGluc3RlYWQsIHNvIGEgc3RvcmFnZS1sYXlvdXQKY2hhbmdlIGRvZXMgbm90IHJld3JpdGUgdGhlaXIgQUJJLgoKKipTdGFiaWxpdHkgcHJvbWlzZS4qKiBGaWVsZHMgYXJlIG9ubHkgYWRkZWQsIG9yIHRoZWlyIG1lYW5pbmcgY2hhbmdlZCwgaW4KYSByZWxlYXNlIHRoYXQgaW5jcmVtZW50cyBbYENPTU1JVE1FTlRfVklFV19TQ0hFTUFfVkVSU0lPTmBdOyByZWFkZXJzCnNob3VsZCByZWZ1c2UgYSBgc2NoZW1hX3ZlcnNpb25gIG5ld2VyIHRoYW4gdGhleSB1bmRlcnN0YW5kIGFuZCBtYXkgYXNzdW1lCnRoYXQgYSBgc2NoZW1hX3ZlcnNpb25gIHRoZXkgZG8gdW5kZXJzdGFuZCBrZWVwcyB0aGUgc2FtZSBmaWVsZCBtZWFuaW5ncy4KVGhlIHN0b3JhZ2Ugc3RydWN0IGNhbiBjaGFuZ2Ugd2l0aG91dCBhIHZlcnNpb24gYnVtcCDigJQgb25seSB0aGlzIHZpZXcncwpzaGFwZSBpcyBjb250cmFjdHVhbC4KClRoZSBncm91cGluZyBpcyBzZW1hbnRpYywgbm90IHN0b3JhZ2Ugb3JkZXI6IGBwYXJ0aWVzYCAod2hvKSwgYHRlcm1zYAooYWdyZWVkIGJlZm9yZSBmdW5kaW5nKSwgYHRyYW5jaGVzYCAoYWR2YW5jZSBjbGFpbSBzdGF0ZSksIGBmdW5kaW5nYAoodHdvLXBoYXNlIHBheW1lbnQpLCBgZGVsaXZlcnlgICh0aGUgb3BlcmF0b3IncyBhdHRlc3RhdGlvbiksIGBmeGAgKG9yYWNsZQpjb252ZXJzaW9uKSwgYW5kIGBkaXNwdXRlYCAodGhlIGJvdW5kZWQgZnJlZXplKS4gYHN0YXR1c2AsIGBjcmVhdGVkX2F0YAphbmQgYG1ldGFgIHN0YXkgdG9wLWxldmVsIGJlY2F1c2UgAAAAAAAAAA5Db21taXRtZW50VmlldwAAAAAACwAAAAAAAAAKY3JlYXRlZF9hdAAAAAAABgAAAAAAAAAIZGVsaXZlcnkAAAfQAAAAEkNvbW1pdG1lbnREZWxpdmVyeQAAAAAAAAAAAAdkaXNwdXRlAAAAB9AAAAARQ29tbWl0bWVudERpc3B1dGUAAAAAAAAAAAAAB2Z1bmRpbmcAAAAH0AAAABFDb21taXRtZW50RnVuZGluZwAAAAAAAAAAAAACZngAAAAAB9AAAAAMQ29tbWl0bWVudEZ4AAAAAAAAAARtZXRhAAAH0AAAAA5Db21taXRtZW50TWV0YQAAAAAAAAAAAAdwYXJ0aWVzAAAAB9AAAAARQ29tbWl0bWVudFBhcnRpZXMAAAAAAAAAAAAADnNjaGVtYV92ZXJzaW9uAAAAAAAEAAAAAAAAAAZzdGF0dXMAAAAAB9AAAAAGU3RhdHVzAAAAAAAAAAAABXRlcm1zAAAAAAAH0AAAAA9Db21taXRtZW50VGVybXMAAAAAAAAAAAh0cmFuY2hlcwAAB9AAAAASQ29tbWl0bWVudFRyYW5jaGVzAAA=",
        "AAAAAQAAAHVBY3RpdmUgZGlzcHV0ZSBtZXRhZGF0YSBwZXJzaXN0ZWQgd2hpbGUgYHN0YXR1cyA9PSBTdGF0dXM6OkRpc3B1dGVkYAooIzQ0NCwgIzQ0OSkuIENsZWFyZWQgd2hlbmV2ZXIgdGhlIGRpc3B1dGUgZW5kcy4AAAAAAAAAAAAADkRpc3B1dGVDb250ZXh0AAAAAAADAAAAVWB0cnVlYCBvbmNlIGBlc2NhbGF0ZV9kaXNwdXRlYCBoYXMgcmVjb3JkZWQgZXNjYWxhdGlvbiBmb3IgdGhlIGFjdGl2ZQpkaXNwdXRlIHdpbmRvdy4AAAAAAAAJZXNjYWxhdGVkAAAAAAAAAQAAAHlMZWRnZXIgdGltZXN0YW1wIGFmdGVyIHdoaWNoIGFyYml0ZXIgZXNjYWxhdGlvbiBvcGVucwooYG5vdyA+IGVzY2FsYXRpb25fZGVhZGxpbmVgKSwgb3IgYDBgIGlmIG5vIGFyYml0ZXIgd2FzIGNvbmZpZ3VyZWQuAAAAAAAAE2VzY2FsYXRpb25fZGVhZGxpbmUAAAAABgAAADhDYXRlZ29yaXplZCByZWFzb24gdGhlIGFjdGl2ZSBkaXNwdXRlIHdhcyBmbGFnZ2VkIHVuZGVyLgAAAAZyZWFzb24AAAAAB9AAAAANRGlzcHV0ZVJlYXNvbgAAAA==",
        "AAAAAgAAACdIb3cgYSBkaXNwdXRlIGVuZGVkICgjMjA4LCAjNDQzLCAjNDQ2KS4AAAAAAAAAAA5EaXNwdXRlT3V0Y29tZQAAAAAABAAAAAAAAABSVW5hbmltb3VzIHRocmVlLXBhcnR5IGNvbnNlbnQgcmVzdG9yZWQgdGhlIHByZS1kaXNwdXRlIHN0YXR1cyAoYHJlc29sdmVfZGlzcHV0ZWApLgAAAAAACFJlc29sdmVkAAAAAAAAAFVEaXNwdXRlIHdpbmRvdyBleHBpcmVkIGFuZCByZXN0b3JlZCB0aGUgcHJlLWRpc3B1dGUgc3RhdHVzIChgZXhwaXJlX2Rpc3B1dGVfd2luZG93YCkuAAAAAAAAB0V4cGlyZWQAAAAAAAAAAEpCdXllciBhbmQgY29vcGVyYXRpdmUgYWdyZWVkIG9uIGEgcGFydGlhbCBzcGxpdCAoYHJlc29sdmVfZGlzcHV0ZV9zcGxpdGApLgAAAAAABVNwbGl0AAAAAAAAAAAAAEBDb25maWd1cmVkIGFyYml0ZXIgcnVsZWQgYSBwYXJ0aWFsIHNwbGl0IChgYXJiaXRlcl9ydWxlX3NwbGl0YCkuAAAACkFyYml0cmF0ZWQAAA==",
        "AAAAAgAAAIBXaG8gcmVjZWl2ZXMgdGhlIHlpZWxkIHRoZSBlc2Nyb3dlZCBkZXBvc2l0IGVhcm5zIGluIHRoZSBsZW5kaW5nIHBvb2wKKCM0MzApLiBBZ3JlZWQgb25jZSwgaW4gYERyYWZ0YCwgYXMgcGFydCBvZiBgWWllbGRDb25maWdgLgAAAAAAAAAOWWllbGRSZWNpcGllbnQAAAAAAAMAAAAAAAAAaUFsbCB5aWVsZCB0byB0aGUgYnV5ZXIg4oCUIHRoZSBuYXR1cmFsIGRlZmF1bHQ6IGNvbXBlbnNhdGlvbiBmb3IgdGhlCmNvc3Qgb2YgY2FwaXRhbCB0aGUgYnV5ZXIgbG9ja2VkIHVwLgAAAAAAAAVCdXllcgAAAAAAAAAAAAA5QWxsIHlpZWxkIHRvIHRoZSBjb29wZXJhdGl2ZSDigJQgYSBzd2VldGVuZXIgb24gdGhlIGRlYWwuAAAAAAAAC0Nvb3BlcmF0aXZlAAAAAAEAAACGVGhlIGNvb3BlcmF0aXZlJ3Mgc2hhcmUsIGluIGJhc2lzIHBvaW50cyAoYDAuLj0xMF8wMDBgKTsgdGhlIGJ1eWVyCnJlY2VpdmVzIHRoZSByZXN0LCBzbyB0aGUgdHdvIGxlZ3MgYWx3YXlzIHN1bSB0byB0aGUgeWllbGQgZXhhY3RseS4AAAAAAAVTcGxpdAAAAAAAAAEAAAAE",
        "AAAABQAAAFFFbWl0dGVkIGJ5IGBmbGFnX2Rpc3B1dGVgIHdoZW4gYSBuYW1lZCBwYXJ0eSBmcmVlemVzIHRoZSBjb21taXRtZW50ICgjMjA4LCAjNDQ1KS4AAAAAAAAAAAAADkRpc3B1dGVGbGFnZ2VkAAAAAAABAAAAD2Rpc3B1dGVfZmxhZ2dlZAAAAAAEAAAAJU5hbWVkIHBhcnR5IHRoYXQgZmxhZ2dlZCB0aGUgZGlzcHV0ZS4AAAAAAAAHZmxhZ2dlcgAAAAATAAAAAQAAACtTdGF0dXMgcmVjb3JkZWQgYmVmb3JlIGVudGVyaW5nIGBEaXNwdXRlZGAuAAAAAApwcmVfc3RhdHVzAAAAAAfQAAAABlN0YXR1cwAAAAAAAAAAADFMZWRnZXIgdGltZXN0YW1wIHdoZW4gdGhlIGRpc3B1dGUgd2luZG93IGV4cGlyZXMuAAAAAAAACGRlYWRsaW5lAAAABgAAAAAAAAA4T3B0aW9uYWwgYXBwbGljYXRpb24tZGVmaW5lZCBkaXNwdXRlIHJlYXNvbiBjb2RlICgjNDQ1KS4AAAALcmVhc29uX2NvZGUAAAAD6AAAAAQAAAAAAAAAAg==",
        "AAAABQAAAJtFbWl0dGVkIGJ5IGBjaGVja19wZWdgIHdoZW4gaXQgb3BlbnMgdGhlIGNvbW1pdG1lbnQncyBwZWcgaG9sZCAoIzQxNykuCmBwcmljZWAgaXMgdGhlIG9mZi1wZWcgcXVvdGUgaXQgcmVhZCwgb3IgYDBgIGlmIHRoZSBvcmFjbGUgY291bGQgbm90IGJlCnJlYWQgYXQgYWxsLgAAAAAAAAAADlBlZ0hvbGRFbnRlcmVkAAAAAAABAAAAEHBlZ19ob2xkX2VudGVyZWQAAAACAAAAAAAAAAVwcmljZQAAAAAAAAsAAAAAAAAAAAAAAApleHBpcmVzX2F0AAAAAAAGAAAAAAAAAAI=",
        "AAAABQAAAH9FbWl0dGVkIGJ5IGBjbGFpbV9hZHZhbmNlXzFgIC8gYGNsYWltX2FkdmFuY2VfMmAgYWZ0ZXIgYSB0cmFuY2hlIGlzCnRyYW5zZmVycmVkIHRvIHRoZSBjb29wZXJhdGl2ZS4gYHRyYW5jaGVgIGlzIDEgb3IgMiAoIzIwMikuAAAAAAAAAAAOVHJhbmNoZUNsYWltZWQAAAAAAAEAAAAPdHJhbmNoZV9jbGFpbWVkAAAAAAMAAAAAAAAAB3RyYW5jaGUAAAAABAAAAAEAAAAAAAAAAnRvAAAAAAATAAAAAAAAAAAAAAAGYW1vdW50AAAAAAALAAAAAAAAAAI=",
        "AAAAAQAABABUaGUgZGVhbCdzIGFncmVlZCB0ZXJtcyBhbmQgd2luZG93cywgZml4ZWQgYXQgYGluaXRpYWxpemVgLgoKKipUaGUgb25lIGRlZmluaXRpb24gb2YgInRoZSB0ZXJtcyIgKCMyNzApLioqIGBpbml0aWFsaXplYCB0YWtlcyB0aGlzCnN0cnVjdCBpbnN0ZWFkIG9mIGEgcnVuIG9mIGVpZ2h0IHBvc2l0aW9uYWwgYXJndW1lbnRzLCBhbmQKYGdldF9jb21taXRtZW50X3ZpZXdgIHJldHVybnMgdGhlIHNhbWUgc3RydWN0IGFzIGB0ZXJtc2Ag4oCUIHNvIHRoZQpnZW5lcmF0ZWQgYmluZGluZ3MsIHRoZSByZWFkIG1vZGVsLCBhbmQgYGRvY3MvMDAwMi1pbnRlcmZhY2Utc3BlYy5tZGAKYWxsIG5hbWUgdGhlIHNhbWUgZmllbGRzLiBUaGF0IGlzIHRoZSB3aG9sZSBwb2ludDogYGFkdmFuY2UxX2Jwc2AgYW5kCmBhZHZhbmNlMl9icHNgIGFyZSBhZGphY2VudCBgdTMyYHMsIGFuZCBgY2xhaW1fd2luZG93X3NlY3NgLApgcmVtYWluZGVyX3dpbmRvd19zZWNzYCBhbmQgYGRlbGl2ZXJ5X3dpbmRvd19zZWNzYCBhcmUgYWRqYWNlbnQgYHU2NGBzLApzbyBhIHBvc2l0aW9uYWwgc3dhcCB0eXBlLWNoZWNrZWQgYW5kIHNpbGVudGx5IHByb2R1Y2VkIGEgZGlmZmVyZW50CmRlYWwuIEEgbmFtZWQgZmllbGQgY2Fubm90IGJlIHN3YXBwZWQgc2lsZW50bHksIGFuZCBnZW5lcmF0ZWQgY2xpZW50cwpjYXJyeSB0aGUgbmFtZXMgdGhyb3VnaC4KCmBkZWxpdmVyeV93aW5kb3dfc2Vjc2AgaXMgdGhlICp3aW5kb3cgbGVuZ3RoKiwgbm90IHRoZSBhYnNvbHV0ZQpkZWFkbGluZTogYGluaXRpYWxpemVgIGNvbXB1dGVzIGBkZWxpdmVyeV9kZWFkbGluZSA9IGNyZWF0ZWRfYXQgKwpkZWxpdmVyeV93aW5kb3dfc2Vjc2Agb25jZSBhbmQgc3RvcmVzIHRoYXQgYWJzb2x1dGUgdmFsdWUgaW4KW2BDb21taXRtZW50YF0uIFRoZSB2aWV3IHJlY29uc3RydWN0cyB0aGUgd2luZG93IGFzCmBkZWxpdmVyeV9kZWFkbGluZSAtIGNyZWF0ZWRfYXRgLCB3aGljaCBpcyBleGFjdGx5IHRoZSB2YWx1ZSBwYXNzZWQKaGVyZSwgc28gdGhlIHJlYWQgAAAAAAAAAA9Db21taXRtZW50VGVybXMAAAAADgAAADNCYXNpcyBwb2ludHMgb2YgYHRvdGFsX2Ftb3VudGAgcmVsZWFzZWQgYXQgbG9jay1pbi4AAAAADGFkdmFuY2UxX2JwcwAAAAQAAAAzQmFzaXMgcG9pbnRzIHJlbGVhc2VkIGF0IHRoZSBtaWQtc2Vhc29uIGNoZWNrcG9pbnQuAAAAAAxhZHZhbmNlMl9icHMAAAAEAAAAo0NhbGxlciBib3VudHkgaW4gYmFzaXMgcG9pbnRzIHBhaWQgb3V0IG9mIHN3ZXB0IGJhbGFuY2VzIG9uCnBlcm1pc3Npb25sZXNzIHRlcm1pbmFsIGV4cGlyeSBjYWxscyAoIzQ1MykuIGAwYCBkaXNhYmxlcyBib3VudGllczsKbXVzdCBiZSBgPD0gTUFYX0NBTExFUl9CT1VOVFlfQlBTYC4AAAAAEWNhbGxlcl9ib3VudHlfYnBzAAAAAAAABAAAAD9Ib3cgbG9uZyB0aGUgY29vcGVyYXRpdmUgaGFzIHRvIGNsYWltIGFuIGFkdmFuY2Ugb25jZSBpdCBvcGVucy4AAAAAEWNsYWltX3dpbmRvd19zZWNzAAAAAAAABgAAAENUaGUgcXVhbnRpdHkgdGhlIGJ1eWVyIGlzIGNvbnRyYWN0aW5nIGZvciwgaW4gY2FsbGVyLWRlZmluZWQgdW5pdHMuAAAAABNjb250cmFjdGVkX3F1YW50aXR5AAAAAAQAAADLVGhlIGNvb3BlcmF0aXZlJ3MgYWdyZWVkIHNlcnZpY2UgbWFyZ2luIGluIFJ1bmcgMywgaW4gYmFzaXMgcG9pbnRzIG9mCnRoZSBzZXR0bGVtZW50IHBheW1lbnQgKCMzNzgpLiBgMC4uPTEwXzAwMGA7IG11c3QgYmUgYDBgIGluIFJ1bmdzIDEKYW5kIDIsIHdoZXJlIHRoZSBjb29wZXJhdGl2ZSBrZWVwcyB0aGUgdW5hbGxvY2F0ZWQgc2hhcmUgaW5zdGVhZC4AAAAAD2Nvb3BfbWFyZ2luX2JwcwAAAAAEAAAARUhvdyBsb25nIGFmdGVyIGBjcmVhdGVkX2F0YCB0aGUgY29vcGVyYXRpdmUgaGFzIHRvIHJlYWNoCmBEZWxpdmVyZWRgLgAAAAAAABRkZWxpdmVyeV93aW5kb3dfc2VjcwAAAAYAAABkT3B0aW9uYWwgbGlmZXRpbWUgKGluIHNlY29uZHMpIGZvciBhbiB1bmxvY2tlZCBgRHJhZnRgIGNvbW1pdG1lbnQKKCM0NTQpLiBgMGAgZGlzYWJsZXMgZHJhZnQgZXhwaXJ5LgAAABFkcmFmdF9leHBpcnlfc2VjcwAAAAAAAAYAAAC4TWluaW11bSBndWFyYW50ZWVkIHBheW91dCBwZXIgZGVsaXZlcmVkIHVuaXQgaW4gdGhlIHNldHRsZW1lbnQgdG9rZW4ncwpzbWFsbGVzdCB1bml0cywgcmVnYXJkbGVzcyBvZiBhdHRlc3RlZCBncmFkZSAoIzQ1MSkuIGAwYCBkaXNhYmxlcyB0aGUKZmxvb3IgcHJpY2UuIE11c3QgYmUgaW4gYDAuLj10b3RhbF9hbW91bnRgLgAAABRmbG9vcl9wcmljZV9wZXJfdW5pdAAAAAsAAABSUHJlLWFncmVlZCBncmFkZSAtPiBwcmljZSBtdWx0aXBsaWVyIHRhYmxlLCBpbiBiYXNpcyBwb2ludHMgKDEwXzAwMAo9IGZ1bGwgcHJpY2UpLgAAAAAAD2dyYWRlX3ByaWNlX2JwcwAAAAPqAAAABAAAAHpXaGljaCBydW5nIG9mIHRoZSB0cmFuc3BhcmVuY3kgbGFkZGVyIHNldHRsZW1lbnQgZm9sbG93cyAoIzM3OCwKYGRvY3MvdHJhbnNwYXJlbmN5LWxhZGRlci5tZGAgwqcxKS4gRml4ZWQgYXQgYGluaXRpYWxpemVgLgAAAAAAC3BheW91dF9ydW5nAAAAB9AAAAAKUGF5b3V0UnVuZwAAAAAAWEhvdyBsb25nIHRoZSBidXllciBoYXMgdG8gZnVuZCB0aGUgcmVtYWluZGVyIG9uY2UKYHJlYWR5X2Zvcl9kZWxpdmVyeWAgb3BlbnMgdGhlIHdpbmRvdy4AAAAVcmVtYWluZGVyX3dpbmRvd19zZWNzAAAAAAAABgAAAAAAAAAMdG90YWxfYW1vdW50AAAACwAAAIlNaW5pbXVtIHRpbWUgYmV0d2VlbiB0d28gYmluZGluZ3Mgb2YgdGhlIHNhbWUgbWVtYmVyJ3Mgd2FsbGV0ICgjMzc5KS4KYDBgIGFsbG93cyByZS1iaW5kaW5nIGF0IGFueSB0aW1lLCBzdGlsbCBvbmx5IHdpdGggYm90aCBzaWduYXR1cmVzLgAAAAAAABt3YWxsZXRfcmViaW5kX2Nvb2xkb3duX3NlY3MAAAAABg==",
        "AAAAAQAAAPpPbmUgb24tY2hhaW4gYW5jaG9yZWQgZGlzcHV0ZSBldmlkZW5jZSBkaWdlc3QgKCM0NDUpLgoKT25seSB0aGUgMzItYnl0ZSBkaWdlc3QgKGUuZy4gU0hBLTI1NiBvZiBhbiBvZmYtY2hhaW4gZXZpZGVuY2UgYnVuZGxlKSBpcwpzdG9yZWQgb24gY2hhaW47IHJhdyBkb2N1bWVudHMgc3RheSBvZmYtY2hhaW4gc28gUElJIHJlbWFpbnMgZXJhc2FibGUgcGVyCk5EUEEgd2l0aG91dCB0b3VjaGluZyBpbW11dGFibGUgbGVkZ2VyIGhpc3RvcnkuAAAAAAAAAAAAD0Rpc3B1dGVFdmlkZW5jZQAAAAADAAAAP0ZpeGVkIDMyLWJ5dGUgZGlnZXN0IGFuY2hvcmluZyB0aGUgb2ZmLWNoYWluIGV2aWRlbmNlIGFydGlmYWN0LgAAAAANZXZpZGVuY2VfaGFzaAAAAAAAA+4AAAAgAAAALkxlZGdlciB0aW1lc3RhbXAgd2hlbiB0aGUgZGlnZXN0IHdhcyBhbmNob3JlZC4AAAAAAAxzdWJtaXR0ZWRfYXQAAAAGAAAAWE5hbWVkIHBhcnR5IChgYnV5ZXJgLCBgY29vcGVyYXRpdmVgLCBvciBgd2FyZWhvdXNlX29wZXJhdG9yYCkgdGhhdAphbmNob3JlZCB0aGlzIGRpZ2VzdC4AAAAJc3VibWl0dGVyAAAAAAAAEw==",
        "AAAABQAAAGtFbWl0dGVkIGJ5IGBhY2NlcHRfYXJiaXRyYXRpb25gIHdoZW4gdGhlIGFyYml0ZXIgcG9zdHMgdGhlIG5vLXNob3cgYm9uZCBhbmQKb3BlbnMgdGhlIHJ1bGluZyB3aW5kb3cgKCM0NDYpLgAAAAAAAAAAD0FyYml0ZXJBY2NlcHRlZAAAAAABAAAAEGFyYml0ZXJfYWNjZXB0ZWQAAAADAAAAJ0FyYml0ZXIgYWRkcmVzcyB0aGF0IGFjY2VwdGVkIHRoZSBjYXNlLgAAAAAHYXJiaXRlcgAAAAATAAAAAQAAACxOby1zaG93IGJvbmQgYW1vdW50IGVzY3Jvd2VkIGJ5IHRoZSBhcmJpdGVyLgAAAAtib25kX2Ftb3VudAAAAAALAAAAAAAAADpMZWRnZXIgdGltZXN0YW1wIGJ5IHdoaWNoIHRoZSBhcmJpdGVyIG11c3QgaXNzdWUgYSBydWxpbmcuAAAAAAAPcnVsaW5nX2RlYWRsaW5lAAAAAAYAAAAAAAAAAg==",
        "AAAABQAAAFZFbWl0dGVkIGJ5IGByZWFzc2lnbl9idXllcmAgYWZ0ZXIgdGhlIGJ1eWVyIHBvc2l0aW9uIGlzIG5vdmF0ZWQgdG8gYG5ld19idXllcmAgKCMyMDYpLgAAAAAAAAAAAA9CdXllclJlYXNzaWduZWQAAAAAAQAAABBidXllcl9yZWFzc2lnbmVkAAAAAgAAAAAAAAAIcHJldmlvdXMAAAATAAAAAQAAAAAAAAAJbmV3X2J1eWVyAAAAAAAAEwAAAAEAAAAC",
        "AAAABQAAAFNFbWl0dGVkIHdoZW4gdW5jbGFpbWVkIHNoYXJlcyBnbyB0byB0aGUgY29vcGVyYXRpdmUgYWZ0ZXIgdGhlIHdpbmRvdwpjbG9zZXMgKCMzODgpLgAAAAAAAAAAD01lbWJlclBvb2xTd2VwdAAAAAABAAAAEW1lbWJlcl9wb29sX3N3ZXB0AAAAAAAAAgAAAAAAAAAGYW1vdW50AAAAAAALAAAAAAAAAAAAAAARdW5jbGFpbWVkX21lbWJlcnMAAAAAAAAEAAAAAAAAAAI=",
        "AAAABQAAAEpFbWl0dGVkIGJ5IGBmdW5kX3JlbWFpbmRlcmAgYWZ0ZXIgdGhlIGJ1eWVyJ3Mgc2Vjb25kIGRlcG9zaXQgbGFuZHMgKCMyMDIpLgAAAAAAAAAAAA9SZW1haW5kZXJGdW5kZWQAAAAAAQAAABByZW1haW5kZXJfZnVuZGVkAAAAAgAAAAAAAAAEZnJvbQAAABMAAAAAAAAAAAAAAAZhbW91bnQAAAAAAAsAAAAAAAAAAg==",
        "AAAABQAAAIdFbWl0dGVkIGJ5IGBjb25maWd1cmVfeWllbGRgIHdoZW4gdGhlIHlpZWxkIHN0cmF0ZWd5LCBkaXN0cmlidXRpb24gcG9saWN5CmFuZCBsb3NzLWJlYXJlciBydWxlIGFyZSBmaXhlZCBpbiBgRHJhZnRgICgjNDI5LCAjNDMwLCAjNDMxKS4AAAAAAAAAAA9ZaWVsZENvbmZpZ3VyZWQAAAAAAQAAABB5aWVsZF9jb25maWd1cmVkAAAABAAAAAAAAAAEcG9vbAAAABMAAAABAAAAAAAAABNtYXhfdXRpbGlzYXRpb25fYnBzAAAAAAQAAAAAAAAAAAAAAAlyZWNpcGllbnQAAAAAAAfQAAAADllpZWxkUmVjaXBpZW50AAAAAAAAAAAAAAAAAAtsb3NzX2JlYXJlcgAAAAfQAAAACkxvc3NCZWFyZXIAAAAAAAAAAAAC",
        "AAAAAQAAAmNPbmUgZmFybWVyIG1lbWJlcidzIHJlY29yZGVkIHNoYXJlIG9mIGEgY29tbWl0bWVudCwgY2FwdHVyZWQgYnkKYHNldF9hbGxvY2F0aW9uYC4gYG1lbWJlcl9oYXNoYCBpcyBhIHBlci1tZW1iZXIgc2FsdGVkIGhhc2gg4oCUIG5ldmVyIGEKYmFyZSBwaG9uZSBudW1iZXIgb3Igb3RoZXIgUElJIOKAlCBjb21wdXRlZCBvZmYtY2hhaW4gKEFQSSkgYXMKYEhNQUMtU0hBMjU2KHNhbHQsIHBob25lX251bWJlcilgIHdpdGggYSBmcmVzaCByYW5kb20gc2FsdCBwZXIKbWVtYmVyLiBUaGUgc2FsdCBhbmQgdGhlIHBob25lLW51bWJlciBtYXBwaW5nIGxpdmUgb25seSBpbiB0aGUgQVBJJ3MKUG9zdGdyZXMsIHdoaWNoIGlzIHdoYXQgbWFrZXMgdGhpcyBnZW51aW5lbHkgZXJhc2FibGUgcGVyIE5EUEEgcy4zNDoKZGVsZXRlIHRoZSBvZmYtY2hhaW4gcm93IGFuZCB0aGlzIGhhc2ggYmVjb21lcyBwZXJtYW5lbnRseQp1bmxpbmthYmxlIHRvIGEgcmVhbCBwZXJzb24sIHNpbmNlIHRoZSBzYWx0IGlzIGdvbmUgYW5kIGJydXRlLQpmb3JjaW5nIGEgcmFuZG9tIHNhbHQgaXMgaW5mZWFzaWJsZSByZWdhcmRsZXNzIG9mIGhvdyBzbWFsbCB0aGUKcGhvbmUtbnVtYmVyIGtleXNwYWNlIGlzLgAAAAAAAAAAEEFsbG9jYXRpb25NZW1iZXIAAAACAAABAE9mZi1jaGFpbiBmYXJtZXIgaWRlbnRpdHksIHN0b3JlZCBhcyBgSE1BQy1TSEEyNTYoc2FsdCwKcGhvbmVfbnVtYmVyKWAg4oCUIG5ldmVyIGJhcmUgUElJLiBUaGUgcmFuZG9tIHNhbHQgYW5kIHBsYWludGV4dCBtYXAKbGl2ZSBvbmx5IGluIHRoZSBBUEkncyBQb3N0Z3JlczsgZGVsZXRpbmcgdGhhdCByb3cgbWFrZXMgdGhpcyBoYXNoCnBlcm1hbmVudGx5IHVubGlua2FibGUgdG8gYSByZWFsIHBlcnNvbiAoTkRQQSBzLjM0IGVyYXNhYmlsaXR5KS4AAAALbWVtYmVyX2hhc2gAAAAD7gAAACAAAAC9QmFzaXMgcG9pbnRzIG9mIHRoZSBjb21taXRtZW50J3MgdG90YWwgcGF5b3V0IHRoaXMgbWVtYmVyIGlzCmVudGl0bGVkIHRvLCBvZmYtY2hhaW4uIFJlY29yZC1vbmx5IGluIHYxIOKAlCBzZWUgYHNldF9hbGxvY2F0aW9uYCdzCmRvYyBjb21tZW50IGZvciB3aHkgYHNldHRsZWAgZG9lc24ndCBwcm8tcmF0ZSBhZ2FpbnN0IHRoaXMuAAAAAAAACXNoYXJlX2JwcwAAAAAAAAQ=",
        "AAAAAgAAAEhMaWZlY3ljbGUgcGhhc2Ugb2YgYW4gYXJiaXRyYXRpb24gY2FzZSBpbnNpZGUgYFN0YXR1czo6RGlzcHV0ZWRgICgjNDQ2KS4AAAAAAAAAEEFyYml0cmF0aW9uUGhhc2UAAAAEAAAAAAAAADFObyBhcmJpdHJhdGlvbiBpcyBhY3RpdmUgZm9yIHRoZSBjdXJyZW50IGRpc3B1dGUuAAAAAAAABE5vbmUAAAAAAAAASU9uZSBwYXJ0eSBoYXMgZnVuZGVkIGl0cyBzaGFyZSBvZiB0aGUgYXJiaXRlciBmZWU7IHdhaXRpbmcgZm9yIHRoZSBvdGhlci4AAAAAAAAHRnVuZGluZwAAAAAAAAAATkZ1bGwgYXJiaXRlciBmZWUgaXMgZXNjcm93ZWQ7IHdhaXRpbmcgZm9yIHRoZSBhcmJpdGVyIHRvIGFjY2VwdCBhbmQgcG9zdCBib25kLgAAAAAACUZlZUZ1bmRlZAAAAAAAAAAAAABIQXJiaXRlciBoYXMgYWNjZXB0ZWQgYW5kIHBvc3RlZCB0aGUgbm8tc2hvdyBib25kOyBydWxpbmcgd2luZG93IGlzIG9wZW4uAAAACEFjY2VwdGVk",
        "AAAAAQAAAO1BY3RpdmUgYXJiaXRyYXRpb24gYWNjb3VudGluZyBmb3IgdGhlIGN1cnJlbnQgZGlzcHV0ZSAoIzQ0NikuCgpUcmFja3MgZXZlcnkgYXJiaXRyYXRpb24gc3Ryb29wIHNlcGFyYXRlbHkgZnJvbSB0aGUgdW5kZXJseWluZyBkZWFsIGVzY3JvdwpzbyBhcmJpdHJhdGlvbiBmZWVzIGFuZCB0aGUgYXJiaXRlcidzIGJvbmQgY2FuIG5ldmVyIGxlYWsgaW50byBlc2Nyb3cKc3dlZXBzIG9yIHNwbGl0IGNhbGN1bGF0aW9ucy4AAAAAAAAAAAAAEEFyYml0cmF0aW9uU3RhdGUAAAAHAAAANUV4YWN0IG5vLXNob3cgYm9uZCBjdXJyZW50bHkgZXNjcm93ZWQgYnkgdGhlIGFyYml0ZXIuAAAAAAAACWJvbmRfaGVsZAAAAAAAAAsAAABBYHRydWVgIG9uY2UgdGhlIGJ1eWVyJ3Mgc2hhcmUgb2YgYGZlZV9hbW91bnRgIGhhcyBiZWVuIHNhdGlzZmllZC4AAAAAAAAQYnV5ZXJfZmVlX2Z1bmRlZAAAAAEAAAA+RXhhY3QgdG9rZW4gYW1vdW50IGZ1bmRlZCBieSB0aGUgYnV5ZXIgdG93YXJkIHRoZSBhcmJpdGVyIGZlZS4AAAAAAA5idXllcl9mZWVfcGFpZAAAAAAACwAAAEdgdHJ1ZWAgb25jZSB0aGUgY29vcGVyYXRpdmUncyBzaGFyZSBvZiBgZmVlX2Ftb3VudGAgaGFzIGJlZW4gc2F0aXNmaWVkLgAAAAAWY29vcGVyYXRpdmVfZmVlX2Z1bmRlZAAAAAAAAQAAAERFeGFjdCB0b2tlbiBhbW91bnQgZnVuZGVkIGJ5IHRoZSBjb29wZXJhdGl2ZSB0b3dhcmQgdGhlIGFyYml0ZXIgZmVlLgAAABRjb29wZXJhdGl2ZV9mZWVfcGFpZAAAAAsAAAAdQ3VycmVudCBwaGFzZSBvZiBhcmJpdHJhdGlvbi4AAAAAAAAFcGhhc2UAAAAAAAfQAAAAEEFyYml0cmF0aW9uUGhhc2UAAABrTGVkZ2VyIHRpbWVzdGFtcCBieSB3aGljaCB0aGUgYXJiaXRlciBtdXN0IGlzc3VlIGEgcnVsaW5nICgwIHVubGVzcwpgcGhhc2UgPT0gQXJiaXRyYXRpb25QaGFzZTo6QWNjZXB0ZWRgKS4AAAAAD3J1bGluZ19kZWFkbGluZQAAAAAG",
        "AAAAAQAAAUxBcmJpdGVyIGVzY2FsYXRpb24gY29uZmlndXJhdGlvbiBmb3IgYSBjb21taXRtZW50ICgjNDQ0KS4KCkNvbmZpZ3VyZWQgb25jZSBieSBtdXR1YWwgYnV5ZXIgKyBjb29wZXJhdGl2ZSBjb25zZW50IHZpYQpgY29uZmlndXJlX2FyYml0ZXJgLiBUaGUgYXJiaXRlciBnYWlucyBhdXRob3JpdHkgdG8gcnVsZSBvbiBhbiBhY3RpdmUKZGlzcHV0ZSBvbmx5IHN0cmljdGx5IGFmdGVyIGBuZWdvdGlhdGlvbl93aW5kb3dfc2Vjc2AgaGFzIGVsYXBzZWQgZnJvbQpgZmxhZ19kaXNwdXRlYCAvIGBmbGFnX2Rpc3B1dGVfd2l0aF9yZWFzb25gIChgbm93ID4gZXNjYWxhdGlvbl9kZWFkbGluZWApLgAAAAAAAAAQRXNjYWxhdGlvbkNvbmZpZwAAAAIAAABwQWRkcmVzcyBhdXRob3JpemVkIHRvIGlzc3VlIGEgYmluZGluZyBydWxpbmcgdmlhIGBhcmJpdGVyX3J1bGVgIG9uY2UKdGhlIG5lZ290aWF0aW9uIHdpbmRvdyBoYXMgc3RyaWN0bHkgcGFzc2VkLgAAAAdhcmJpdGVyAAAAABMAAADERHVyYXRpb24sIGluIHNlY29uZHMsIGFmdGVyIGEgZGlzcHV0ZSBpcyBmbGFnZ2VkIGR1cmluZyB3aGljaCBvbmx5IHRoZQpuYW1lZCBwYXJ0aWVzIG1heSByZXNvbHZlIHZpYSBgcmVzb2x2ZV9kaXNwdXRlYCBhbmQgYXJiaXRlciBjYWxscyBhcmUKcmVqZWN0ZWQgKGBub3cgPD0gZXNjYWxhdGlvbl9kZWFkbGluZWApLiBNdXN0IGJlIGA+IDBgLgAAABduZWdvdGlhdGlvbl93aW5kb3dfc2VjcwAAAAAG",
        "AAAAAQAAAGRSZWFkLW1vZGVsIHNoYXBlIGZvciBvbmUgZXh0cmEgdHJhbmNoZTogaXRzIGJwcyBwbHVzIHRoZSBzYW1lIGNsYWltIHN0YXRlCnRoZSBmaXhlZCB0cmFuY2hlcyBleHBvc2UuAAAAAAAAABBFeHRyYVRyYW5jaGVWaWV3AAAABAAAAAAAAAADYnBzAAAAAAQAAAAAAAAAB2NsYWltZWQAAAAAAQAAAAAAAAAIZGVhZGxpbmUAAAAGAAAAAAAAAAdleHBpcmVkAAAAAAE=",
        "AAAAAQAAAVRPcHRpb25hbCBpbmRleC1saW5rZWQgcHJpY2UgYWRqdXN0bWVudCAoIzQ1NSwgUFJEIMKnNC40KS4gV2hlbiBzZXQsCmBsb2NrYCBzbmFwc2hvdHMgdGhlIGN1cnJlbnQgaW5kZXggdmFsdWUgYXMgdGhlIGJhc2UsIGFuZCBgc2V0dGxlYAphZGp1c3RzIHRoZSBjb250cmFjdCB0b3RhbCBieSB0aGUgaW5kZXgncyBtb3ZlIHNpbmNlIHRoZW4g4oCUIGxpbWl0ZWQKdG8gYHBhcnRpY2lwYXRpb25fYnBzYCBvZiB0aGUgbW92ZSBhbmQgY2xhbXBlZCB0byDCsWBiYW5kX2Jwc2AuIEEgc3RhbGUKb3IgbWlzc2luZyBxdW90ZSBhdCBlaXRoZXIgcG9pbnQgZmFsbHMgYmFjayB0byB0aGUgZml4ZWQgcHJpY2UuAAAAAAAAABBQcmljZUluZGV4Q29uZmlnAAAABQAAAE1NYXhpbXVtIGFic29sdXRlIGFkanVzdG1lbnQsIGluIGJwcyBvZiB0aGUgY29udHJhY3QgdG90YWwuIE11c3QgYmUKPD0gMTBfMDAwLgAAAAAAAAhiYW5kX2JwcwAAAAQAAABJTWF4aW11bSBhZ2UsIGluIHNlY29uZHMsIGEgcXVvdGUgbWF5IGhhdmUgYW5kIHN0aWxsIGJlIHVzZWQuIE11c3QKYmUgPiAwLgAAAAAAAAxtYXhfYWdlX3NlY3MAAAAGAAAALlNFUC00MCBvcmFjbGUgY29udHJhY3QgdG8gcmVhZCB0aGUgaW5kZXggZnJvbS4AAAAAAA9vcmFjbGVfY29udHJhY3QAAAAAEwAAAH5TaGFyZSBvZiB0aGUgaW5kZXggbW92ZSBwYXNzZWQgdGhyb3VnaCB0byB0aGUgY29udHJhY3QgdG90YWwsIGluCmJhc2lzIHBvaW50cyAoMTBfMDAwID0gZnVsbCBwYXNzLXRocm91Z2gsIDAgPSBubyBhZGp1c3RtZW50KS4AAAAAABFwYXJ0aWNpcGF0aW9uX2JwcwAAAAAAAAQAAAAySW5kZXggc3ltYm9sIHRvIHF1b3RlIHZpYSBgUmVmbGVjdG9yQXNzZXQ6Ok90aGVyYC4AAAAAAAtwcmljZV9hc3NldAAAAAAR",
        "AAAABQAAAFtFbWl0dGVkIGJ5IGBmdW5kX2FyYml0ZXJfZmVlYCB3aGVuIGEgcGFydHkgZXNjcm93cyBpdHMgc2hhcmUgb2YgdGhlCmFyYml0cmF0aW9uIGZlZSAoIzQ0NikuAAAAAAAAAAAQQXJiaXRlckZlZUZ1bmRlZAAAAAEAAAASYXJiaXRlcl9mZWVfZnVuZGVkAAAAAAADAAAAN1BhcnR5IChgYnV5ZXJgIG9yIGBjb29wZXJhdGl2ZWApIHRoYXQgZnVuZGVkIGl0cyBzaGFyZS4AAAAABXBheWVyAAAAAAAAEwAAAAEAAAAwVG9rZW4gYW1vdW50IHRyYW5zZmVycmVkIGludG8gZXNjcm93IGJ5IGBwYXllcmAuAAAABmFtb3VudAAAAAAACwAAAAAAAABKYHRydWVgIG9uY2UgYm90aCBwYXJ0aWVzJyBzaGFyZXMgYXJlIHNhdGlzZmllZCBhbmQgdGhlIGFyYml0ZXIgbWF5IGFjY2VwdC4AAAAAAAxmdWxseV9mdW5kZWQAAAABAAAAAAAAAAI=",
        "AAAABQAAAIVFbWl0dGVkIGJ5IGBzZXRfYnV5ZXJfYXBwcm92YWxgIHdoZW4gdGhlIGNvb3BlcmF0aXZlIGFkZHMgYW4gYWRkcmVzcyB0bwp0aGUgbGlzdCBgdHJhbnNmZXJfYnV5ZXJgIGNoZWNrcywgb3IgdGFrZXMgb25lIG9mZiBpdCAoIzQzNCkuAAAAAAAAAAAAABBCdXllckFwcHJvdmFsU2V0AAAAAQAAABJidXllcl9hcHByb3ZhbF9zZXQAAAAAAAIAAAAAAAAACWNhbmRpZGF0ZQAAAAAAABMAAAABAAAAAAAAAAhhcHByb3ZlZAAAAAEAAAAAAAAAAg==",
        "AAAABQAAAL5FbWl0dGVkIHdoZW4gYSBwZXJtaXNzaW9ubGVzcyB0ZXJtaW5hbCBleHBpcnkgY2FsbCBwYXlzIGEgY2FsbGVyIGJvdW50eQpvdXQgb2YgdGhlIHN3ZXB0IGJhbGFuY2UgKCM0NTMpLiBOb3QgZW1pdHRlZCB3aGVuIGBjYWxsZXJfYm91bnR5X2JwcyA9PSAwYApvciB3aGVuIHRoZSBjb21wdXRlZCBib3VudHkgcm91bmRzIHRvIHplcm8uAAAAAAAAAAAAEENhbGxlckJvdW50eVBhaWQAAAABAAAAEmNhbGxlcl9ib3VudHlfcGFpZAAAAAAAAwAAAFBTaG9ydCBzeW1ib2wgbmFtaW5nIHRoZSBleHBpcnkgcGF0aCAoYGV4cF9yZW1gLCBgZXhwX2Z4YCwgYGV4cF9kZWxgLCBgZXhwX2ZscmApLgAAAAZyZWFzb24AAAAAABEAAAABAAAAOFJlY2lwaWVudCBhZGRyZXNzIHN1cHBsaWVkIGJ5IHRoZSBwZXJtaXNzaW9ubGVzcyBjYWxsZXIuAAAABmNhbGxlcgAAAAAAEwAAAAAAAAA/Qm91bnR5IGFtb3VudCB0cmFuc2ZlcnJlZCB0byBgY2FsbGVyYCBvdXQgb2YgdGhlIHN3ZXB0IGJhbGFuY2UuAAAAAAZhbW91bnQAAAAAAAsAAAAAAAAAAg==",
        "AAAABQAAAIVFbWl0dGVkIHdoZW4gYW4gYWN0aXZlIGRpc3B1dGUncyBuZWdvdGlhdGlvbiB3aW5kb3cgaGFzIHN0cmljdGx5IHBhc3NlZCBhbmQKZXNjYWxhdGlvbiB0byB0aGUgY29uZmlndXJlZCBhcmJpdGVyIHRha2VzIGVmZmVjdCAoIzQ0NCkuAAAAAAAAAAAAABBEaXNwdXRlRXNjYWxhdGVkAAAAAQAAABFkaXNwdXRlX2VzY2FsYXRlZAAAAAAAAAMAAAAsQ29uZmlndXJlZCBhcmJpdGVyIGdhaW5pbmcgcnVsaW5nIGF1dGhvcml0eS4AAAAHYXJiaXRlcgAAAAATAAAAAQAAADNDYXRlZ29yaXplZCByZWFzb24gcmVjb3JkZWQgZm9yIHRoZSBhY3RpdmUgZGlzcHV0ZS4AAAAABnJlYXNvbgAAAAAH0AAAAA1EaXNwdXRlUmVhc29uAAAAAAAAAQAAADJMZWRnZXIgdGltZXN0YW1wIGF0IHdoaWNoIGVzY2FsYXRpb24gd2FzIHJlY29yZGVkLgAAAAAADGVzY2FsYXRlZF9hdAAAAAYAAAAAAAAAAg==",
        "AAAABQAAAHNFbWl0dGVkIGJ5IGBpbml0aWFsaXplX3JvbGxvdmVyYCB3aGVuIGEgbmV3IHNlYXNvbidzIGNvbW1pdG1lbnQgaXMgbGlua2VkCnRvIGl0cyBzZXR0bGVkIHByZWRlY2Vzc29yIGVzY3JvdyAoIzQ1MCkuAAAAAAAAAAAQRXNjcm93Um9sbGVkT3ZlcgAAAAEAAAASZXNjcm93X3JvbGxlZF9vdmVyAAAAAAAEAAAALkFkZHJlc3Mgb2YgdGhlIHNldHRsZWQgcHJlZGVjZXNzb3IgY29tbWl0bWVudC4AAAAAAA9wcmV2aW91c19lc2Nyb3cAAAAAEwAAAAEAAAA1QWRkcmVzcyBvZiB0aGUgbmV3bHkgaW5pdGlhbGl6ZWQgcm9sbG92ZXIgY29tbWl0bWVudC4AAAAAAAAKbmV3X2VzY3JvdwAAAAAAEwAAAAEAAAAgQnV5ZXIgY29udGludWluZyBhY3Jvc3Mgc2Vhc29ucy4AAAAFYnV5ZXIAAAAAAAATAAAAAAAAACZDb29wZXJhdGl2ZSBjb250aW51aW5nIGFjcm9zcyBzZWFzb25zLgAAAAAAC2Nvb3BlcmF0aXZlAAAAABMAAAAAAAAAAg==",
        "AAAABQAAAEdFbWl0dGVkIGJ5IGBzZXR0bGVgIHdoZW4gaXQgY29uc3VtZXMgdGhlIG9uZS10aW1lIGZhbGxiYWNrIHJhdGUgKCM0MjIpLgAAAAAAAAAAEEZhbGxiYWNrUmF0ZVVzZWQAAAABAAAAEmZhbGxiYWNrX3JhdGVfdXNlZAAAAAAAAwAAACRUaGUgZmFsbGJhY2sgcmF0ZSB0aGF0IHdhcyBjb25zdW1lZC4AAAAEcmF0ZQAAAAsAAAAAAAAAHlRoZSBjb29wZXJhdGl2ZSB0aGF0IHdhcyBwYWlkLgAAAAAAAnRvAAAAAAATAAAAAQAAADdBbW91bnQgcGFpZCB0byB0aGUgY29vcGVyYXRpdmUgaW4gdGhlIHNldHRsZW1lbnQgdG9rZW4uAAAAAAZhbW91bnQAAAAAAAsAAAAAAAAAAg==",
        "AAAABQAAAFBFbWl0dGVkIGJ5IGBmdW5kX2Zsb29yX3RvcHVwYCBhZnRlciB0aGUgYnV5ZXIncyBmbG9vci1wcmljZSB0b3AtdXAgbGFuZHMgKCM0NTEpLgAAAAAAAAAQRmxvb3JUb3B1cEZ1bmRlZAAAAAEAAAASZmxvb3JfdG9wdXBfZnVuZGVkAAAAAAACAAAAIFRoZSBidXllciB3aG8gZnVuZGVkIHRoZSB0b3AtdXAuAAAABGZyb20AAAATAAAAAAAAACZUb3AtdXAgYW1vdW50IHRyYW5zZmVycmVkIGludG8gZXNjcm93LgAAAAAABmFtb3VudAAAAAAACwAAAAAAAAAC",
        "AAAABQAAAHpFbWl0dGVkIGJ5IGBjaGVja19wZWdgIHdoZW4gYSBmcmVzaCBpbi1iYW5kIHF1b3RlIGNsb3NlcyBhbiBvcGVuIHBlZyBob2xkCigjNDE3KS4gQ2FycmllcyB0aGUgb24tcGVnIHByaWNlIHRoYXQgY2xvc2VkIGl0LgAAAAAAAAAAABBQZWdIb2xkUmVjb3ZlcmVkAAAAAQAAABJwZWdfaG9sZF9yZWNvdmVyZWQAAAAAAAEAAAAAAAAABXByaWNlAAAAAAAACwAAAAAAAAAA",
        "AAAABQAAAGxFbWl0dGVkIGJ5IGByZWNsYWltX2FkdmFuY2VfMWAgLyBgcmVjbGFpbV9hZHZhbmNlXzJgIGFmdGVyIGEgbGFwc2VkCnRyYW5jaGUgaXMgcmV0dXJuZWQgdG8gdGhlIGJ1eWVyICgjMjAyKS4AAAAAAAAAEFRyYW5jaGVSZWNsYWltZWQAAAABAAAAEXRyYW5jaGVfcmVjbGFpbWVkAAAAAAAAAwAAAAAAAAAHdHJhbmNoZQAAAAAEAAAAAQAAAAAAAAACdG8AAAAAABMAAAAAAAAAAAAAAAZhbW91bnQAAAAAAAsAAAAAAAAAAg==",
        "AAAABQAAAMtFbWl0dGVkIG9uIGV2ZXJ5IHRlcm1pbmFsIHBhdGggb2YgYSB5aWVsZC1jb25maWd1cmVkIGNvbW1pdG1lbnQsIGFuZCBhZ2FpbgpieSBgcmV0cnlfd2l0aGRyYXdhbGAgd2hlbmV2ZXIgbGF0ZS1yZXR1cm5pbmcgeWllbGQgaXMgZGlzdHJpYnV0ZWQgKCM0MzApLgpgYnV5ZXJfYW1vdW50ICsgY29vcGVyYXRpdmVfYW1vdW50ID09IHRvdGFsYCwgYWx3YXlzLgAAAAAAAAAAEFlpZWxkRGlzdHJpYnV0ZWQAAAABAAAAEXlpZWxkX2Rpc3RyaWJ1dGVkAAAAAAAABAAAAAAAAAAJcmVjaXBpZW50AAAAAAAH0AAAAA5ZaWVsZFJlY2lwaWVudAAAAAAAAAAAAAAAAAAMYnV5ZXJfYW1vdW50AAAACwAAAAAAAAAAAAAAEmNvb3BlcmF0aXZlX2Ftb3VudAAAAAAACwAAAAAAAAAAAAAABXRvdGFsAAAAAAAACwAAAAAAAAAC",
        "AAAAAQAAAEBEaXNwdXRlIGZyZWV6ZSBzdGF0ZTsgYHByZV9zdGF0dXNgIGlzIGBEcmFmdGAgd2hlbiBub3QgZGlzcHV0ZWQuAAAAAAAAABFDb21taXRtZW50RGlzcHV0ZQAAAAAAAAIAAAAAAAAACGRlYWRsaW5lAAAABgAAAAAAAAAKcHJlX3N0YXR1cwAAAAAH0AAAAAZTdGF0dXMAAA==",
        "AAAAAQAAALtUd28tcGhhc2UgZnVuZGluZyBzdGF0ZTogdGhlIGRlcG9zaXQgaXMgZXNjcm93ZWQgYnkgYGxvY2tgLCB0aGUgcmVtYWluZGVyCmJ5IGBmdW5kX3JlbWFpbmRlcmAgb25jZSBgcmVhZHlfZm9yX2RlbGl2ZXJ5YCBvcGVucyBpdHMgd2luZG93LCBhbmQgYW55CmZsb29yLXByaWNlIHRvcC11cCBieSBgZnVuZF9mbG9vcl90b3B1cGAuAAAAAAAAAAARQ29tbWl0bWVudEZ1bmRpbmcAAAAAAAAFAAAASEFkZGl0aW9uYWwgZmxvb3ItcHJpY2UgdG9wLXVwIG93ZWQgYnkgdGhlIGJ1eWVyIChgMGAgd2hlbiBub25lIGlzIG93ZWQpLgAAABJmbG9vcl90b3B1cF9hbW91bnQAAAAAAAsAAABGSW5jbHVzaXZlIGRlYWRsaW5lIGZvciBmdW5kaW5nIHRoZSBmbG9vci1wcmljZSB0b3AtdXAgKGAwYCB3aGVuIG5vbmUpLgAAAAAAFGZsb29yX3RvcHVwX2RlYWRsaW5lAAAABgAAADNgdHJ1ZWAgb25jZSB0aGUgZmxvb3ItcHJpY2UgdG9wLXVwIGhhcyBiZWVuIGZ1bmRlZC4AAAAAEmZsb29yX3RvcHVwX2Z1bmRlZAAAAAAAAQAAAAAAAAAScmVtYWluZGVyX2RlYWRsaW5lAAAAAAAGAAAAAAAAABByZW1haW5kZXJfZnVuZGVkAAAAAQ==",
        "AAAAAQAAADJUaGUgdGhyZWUgbmFtZWQgcGFydGllcyBwbHVzIHRoZSBzZXR0bGVtZW50IHRva2VuLgAAAAAAAAAAABFDb21taXRtZW50UGFydGllcwAAAAAAAAQAAAAAAAAABWJ1eWVyAAAAAAAAEwAAAAAAAAALY29vcGVyYXRpdmUAAAAAEwAAAAAAAAAFdG9rZW4AAAAAAAATAAAAAAAAABJ3YXJlaG91c2Vfb3BlcmF0b3IAAAAAABM=",
        "AAAAAQAAAcFPbmUgbWVtYmVyJ3MgZW50aXRsZW1lbnQsIGNvbXB1dGVkIGxpdmUgZnJvbSB0aGUgY29tbWl0bWVudCdzIHN0YXRlIGJ5CmBnZXRfbWVtYmVyX2VudGl0bGVtZW50YCAoIzM4NSkuCgpFdmVyeSBmaWd1cmUgaXMgdGhpcyBtZW1iZXIncyBzaGFyZSBvZiB3aGF0IHRoZSBjb29wZXJhdGl2ZSdzIHNpZGUgaXMKcGFpZCwgYnkgdGhlIHNhbWUgYXJpdGhtZXRpYyB0aGUgY29udHJhY3QgcGF5cyBtZW1iZXJzIHdpdGgKKGBkb2NzL3RyYW5zcGFyZW5jeS1sYWRkZXIubWRgIMKnNyk6IGBtZW1iZXJfc2hhcmVgIG9mIHRoZSBtZW1iZXJzJyBwYXJ0Cm9mIGVhY2ggcGF5bWVudC4gQXQgUnVuZyAxIG5vdGhpbmcgaXMgcGFpZCBvbiBjaGFpbiwgc28gdGhlIGZpZ3VyZXMgYXJlCndoYXQgdGhlIGNvb3BlcmF0aXZlIG93ZXMgdGhlIG1lbWJlciBvZmYgY2hhaW4gYW5kIGBjbGFpbWVkYCBzdGF5cyAwLgAAAAAAAAAAAAARTWVtYmVyRW50aXRsZW1lbnQAAAAAAAAGAAAATlRoZSBtZW1iZXIncyBzaGFyZSBvZiB0aGUgYWR2YW5jZSB0cmFuY2hlcyB0aGUgY29vcGVyYXRpdmUgaGFzCmNsYWltZWQgc28gZmFyLgAAAAAAEGFkdmFuY2VfcmVjZWl2ZWQAAAALAAAAbFdoYXQgdGhlIGNvbnRyYWN0IGhhcyBhbHJlYWR5IHBhaWQgdGhpcyBtZW1iZXI6IHRoZWlyIGNsYWltcyBhbmQKcHVzaGVzIChSdW5ncyAyIGFuZCAzKS4gQWx3YXlzIDAgYXQgUnVuZyAxLgAAAAdjbGFpbWVkAAAAAAsAAAAnSG93IHRoZSBjb21taXRtZW50IHBheXMgbWVtYmVycyAoIzM3OCkuAAAAAAtwYXlvdXRfcnVuZwAAAAfQAAAAClBheW91dFJ1bmcAAAAAAHVUaGUgbW9zdCwgb3IgYE5vbmVgIHdoaWxlIGFuIHVucmVzb2x2ZWQgRlggcmF0ZSBkZWNpZGVzIGl0ICh0aGUKc2FtZSBjYXNlcyB3aGVyZSBgZ2V0X3JlY2VpdmFibGVfdmlld2AgaGFzIG5vIGBtYXhgKS4AAAAAAAAYcHJvamVjdGVkX3NldHRsZW1lbnRfbWF4AAAD6AAAAAsAAADvVGhlIGxlYXN0IHRoZSBtZW1iZXIgaXMgc3RpbGwgcHJvamVjdGVkIHRvIGJlIG93ZWQgb24gdG9wIG9mCmBhZHZhbmNlX3JlY2VpdmVkYDogdGhlaXIgc2hhcmUgb2YgdGhlIHNldHRsZW1lbnQsIHBsdXMgYW55IGFkdmFuY2UKbm90IHlldCBjbGFpbWVkLiBFeGFjdCBvbmNlIGRlbGl2ZXJ5IGlzIGF0dGVzdGVkIGFuZCBldmVyeSB0cmFuY2hlIGlzCnJlc29sdmVkLCBhbmQgYWZ0ZXIgdGhlIGNvbW1pdG1lbnQgZW5kcy4AAAAAGHByb2plY3RlZF9zZXR0bGVtZW50X21pbgAAAAsAAAA0VGhlIG1lbWJlcidzIHNoYXJlLCBhcyByZWNvcmRlZCBieSBgc2V0X2FsbG9jYXRpb25gLgAAAAlzaGFyZV9icHMAAAAAAAAE",
        "AAAAAQAAAP9BIHBheW91dCB0aGUgZXNjcm93IG93ZXMgYnV0IGNvdWxkIG5vdCBtYWtlIGJlY2F1c2UgdGhlIGxlbmRpbmcgcG9vbApjb3VsZCBub3QgcmV0dXJuIHRoZSBmdW5kcyBpbiB0aW1lICgjNDMxKS4gUmVjb3JkZWQgaW5zdGVhZCBvZiBmYWlsaW5nIHRoZQp0cmFuc2FjdGlvbjsgcGFpZCwgb2xkZXN0IGZpcnN0LCBieSB0aGUgbmV4dCBjYWxsIHRoYXQgbW92ZXMgbW9uZXkgb3IgYnkKdGhlIHBlcm1pc3Npb25sZXNzIGByZXRyeV93aXRoZHJhd2FsYC4AAAAAAAAAABFQZW5kaW5nV2l0aGRyYXdhbAAAAAAAAAQAAAA7QW1vdW50IHN0aWxsIG93ZWQsIGluIHRoZSBzZXR0bGVtZW50IHRva2VuJ3Mgc21hbGxlc3QgdW5pdC4AAAAABmFtb3VudAAAAAAACwAAAB9XaGljaCBzaWRlIG9mIHRoZSBkZWFsIGlzIG93ZWQuAAAAAAVwYXJ0eQAAAAAAB9AAAAALUGF5b3V0UGFydHkAAAAAQ1RoZSBgUGF5b3V0YCByZWFzb24gb2YgdGhlIGNhbGwgdGhhdCByZWNvcmRlZCBpdCAoZS5nLiBgY29vcF9wYXlgKS4AAAAABnJlYXNvbgAAAAAAEQAAAB9UaGUgYWRkcmVzcyB0aGUgcGF5b3V0IGdvZXMgdG8uAAAAAAJ0bwAAAAAAEw==",
        "AAAABQAAAEZFbWl0dGVkIHdoZW4gdGhlIGNvb3BlcmF0aXZlIGNvbW1pdHMgdG8gaXRzIG1lbWJlciB3YWxsZXQgbGlzdCAoIzM4OCkuAAAAAAAAAAAAEUFsbG9jYXRpb25Sb290U2V0AAAAAAAAAQAAABNhbGxvY2F0aW9uX3Jvb3Rfc2V0AAAAAAMAAAAAAAAABHJvb3QAAAPuAAAAIAAAAAAAAAAAAAAADG1lbWJlcl9jb3VudAAAAAQAAAAAAAAAAAAAAA90b3RhbF9zaGFyZV9icHMAAAAABAAAAAAAAAAC",
        "AAAABQAAAHNFbWl0dGVkIGJ5IGBjb25maWd1cmVfYXJiaXRyYXRpb25gIHdoZW4gdGhlIGJ1eWVyIGFuZCBjb29wZXJhdGl2ZSBmaXggdGhlCmFyYml0cmF0aW9uIHBhcmFtZXRlcnMgaW4gYERyYWZ0YCAoIzQ0NikuAAAAAAAAAAARQXJiaXRlckNvbmZpZ3VyZWQAAAAAAAABAAAAEmFyYml0ZXJfY29uZmlndXJlZAAAAAAABQAAABtEZXNpZ25hdGVkIGFyYml0ZXIgYWRkcmVzcy4AAAAAB2FyYml0ZXIAAAAAEwAAAAEAAAAWVG90YWwgYXJiaXRyYXRpb24gZmVlLgAAAAAACmZlZV9hbW91bnQAAAAAAAsAAAAAAAAAOEJ1eWVyJ3Mgc2hhcmUgb2YgdGhlIGZlZSBpbiBiYXNpcyBwb2ludHMgKGAwLi49MTBfMDAwYCkuAAAADWJ1eWVyX2ZlZV9icHMAAAAAAAAEAAAAAAAAAB5BcmJpdGVyJ3Mgbm8tc2hvdyBib25kIGFtb3VudC4AAAAAAAtib25kX2Ftb3VudAAAAAALAAAAAAAAACNBcmJpdGVyJ3MgcnVsaW5nIHdpbmRvdyBpbiBzZWNvbmRzLgAAAAAScnVsaW5nX3dpbmRvd19zZWNzAAAAAAAGAAAAAAAAAAI=",
        "AAAABQAAAQFQdWJsaXNoZWQgb25jZSB3aGVuIGEgY29tbWl0bWVudCBpcyBjcmVhdGVkIGJ5IGBpbml0aWFsaXplYCwgY2FycnlpbmcKdGhlIGltbXV0YWJsZSBgQ29tbWl0bWVudE1ldGFgICgjNDU2KS4gVGhpcyBpcyBkZWxpYmVyYXRlbHkgc2VwYXJhdGUKZnJvbSBgU3RhdHVzQ2hhbmdlZGAg4oCUIGNyZWF0aW9uIGlzIG5vdCBhIHN0YXR1cyB0cmFuc2l0aW9uLCBidXQgaXQgaXMKc3RpbGwgd29ydGggYW4gb2ZmLWNoYWluIGNvbnN1bWVyJ3MgYXR0ZW50aW9uLgAAAAAAAAAAAAARQ29tbWl0bWVudENyZWF0ZWQAAAAAAAABAAAAEmNvbW1pdG1lbnRfY3JlYXRlZAAAAAAAAQAAAAAAAAAEbWV0YQAAB9AAAAAOQ29tbWl0bWVudE1ldGEAAAAAAAAAAAAC",
        "AAAABQAAAbdFbWl0dGVkIGJ5IGBjb25maXJtX2RlbGl2ZXJ5YCBhZnRlciB0aGUgb3BlcmF0b3IncyBhdHRlc3RhdGlvbiBpcyByZWNvcmRlZCAoIzIxMikuClRoZSB0aHJlZSBmaWVsZHMgdG9nZXRoZXIgYXJlIHRoZSB0cnVzdCBhbmNob3IgZm9yIGV2ZXJ5IGRvd25zdHJlYW0KY2FsY3VsYXRpb246IGBzZXR0bGVtZW50X2Jwc2AgaXMgZGVyaXZlZCBmcm9tIGBkZWxpdmVyZWRfcXVhbnRpdHlgIMOXCmBncmFkZV9wcmljZV9icHNbZ3JhZGVfaW5kZXhdYCAvIGBjb250cmFjdGVkX3F1YW50aXR5YCwgY29tcHV0ZWQgb25jZSBhbmQKbmV2ZXIgcmUtZGVyaXZlZC4gUGVyLW1lbWJlciBoYXNoZXMgc3RheSBvdXQgb2YgdGhpcyBldmVudCDigJQgc2VlCmBkb2NzL2FsbG9jYXRpb24tc2FsdC1hbmFseXNpcy5tZGAgZm9yIHdoeSBtZW1iZXIgaWRlbnRpdHkgYmVsb25ncwpvZmYtY2hhaW4uAAAAAAAAAAARRGVsaXZlcnlDb25maXJtZWQAAAAAAAABAAAAEmRlbGl2ZXJ5X2NvbmZpcm1lZAAAAAAAAwAAAAAAAAALZ3JhZGVfaW5kZXgAAAAABAAAAAEAAAAAAAAAEmRlbGl2ZXJlZF9xdWFudGl0eQAAAAAABAAAAAAAAAAAAAAADnNldHRsZW1lbnRfYnBzAAAAAAAEAAAAAAAAAAI=",
        "AAAABQAAAEhFbWl0dGVkIGJ5IGBmdW5kX2Z4X3Nob3J0ZmFsbGAgYWZ0ZXIgdGhlIGJ1eWVyJ3MgRlggdG9wLXVwIGxhbmRzICgjMjAyKS4AAAAAAAAAEUZ4U2hvcnRmYWxsRnVuZGVkAAAAAAAAAQAAABNmeF9zaG9ydGZhbGxfZnVuZGVkAAAAAAIAAAAAAAAABGZyb20AAAATAAAAAAAAAAAAAAAGYW1vdW50AAAAAAALAAAAAAAAAAI=",
        "AAAABQAAAH5FbWl0dGVkIHdoZW4gYSBtZW1iZXIncyB3YWxsZXQgaXMgYm91bmQgb3IgcmUtYm91bmQgZm9yIFJ1bmcgMyBwdXNoZXMKKCMzNzkpLiBPbmx5IHRoZSBzYWx0ZWQgaGFzaCBhbmQgdGhlIGFkZHJlc3M6IG5ldmVyIFBJSS4AAAAAAAAAAAARTWVtYmVyV2FsbGV0Qm91bmQAAAAAAAABAAAAE21lbWJlcl93YWxsZXRfYm91bmQAAAAAAgAAABlUaGUgbWVtYmVyJ3Mgc2FsdGVkIGhhc2guAAAAAAAAC21lbWJlcl9oYXNoAAAAA+4AAAAgAAAAAQAAABFUaGUgYm91bmQgd2FsbGV0LgAAAAAAAAZ3YWxsZXQAAAAAABMAAAAAAAAAAg==",
        "AAAABQAAAEJFbWl0dGVkIGJ5IGByZXZlYWxfcGFuZWxfdm90ZWA6IGFuIGFyYml0ZXIgb3BlbmVkIGl0cyB2b3RlICgjNDQyKS4AAAAAAAAAAAARUGFuZWxWb3RlUmV2ZWFsZWQAAAAAAAABAAAAE3BhbmVsX3ZvdGVfcmV2ZWFsZWQAAAAAAwAAABpUaGUgYXJiaXRlciB0aGF0IHJldmVhbGVkLgAAAAAAB2FyYml0ZXIAAAAAEwAAAAEAAAAWVGhlIG91dGNvbWUgdm90ZWQgZm9yLgAAAAAAB291dGNvbWUAAAAH0AAAAA1SdWxpbmdPdXRjb21lAAAAAAAAAAAAACpUaGUgY29vcGVyYXRpdmUncyBzaGFyZSwgZm9yIGBTcGxpdEZ1bmRzYC4AAAAAAAhjb29wX2JwcwAAAAQAAAAAAAAAAg==",
        "AAAABQAAACZFbWl0dGVkIGJ5IGByZXZva2VfcmVjZWl2YWJsZWAgKCM0MzIpLgAAAAAAAAAAABFSZWNlaXZhYmxlUmV2b2tlZAAAAAAAAAEAAAAScmVjZWl2YWJsZV9yZXZva2VkAAAAAAADAAAAAAAAAAtjb29wZXJhdGl2ZQAAAAATAAAAAQAAAAAAAAAGbGVuZGVyAAAAAAATAAAAAQAAAAAAAAAEcGFpZAAAAAsAAAAAAAAAAg==",
        "AAAABQAAAIxFbWl0dGVkIHdoZW4gYSBwYXlvdXQgY291bGQgbm90IGJlIG1hZGUgYmVjYXVzZSB0aGUgcG9vbCBjb3VsZCBub3QgcmV0dXJuCnRoZSBmdW5kcywgYW5kIHdhcyBxdWV1ZWQgYXMgYSBgUGVuZGluZ1dpdGhkcmF3YWxgIGluc3RlYWQgKCM0MzEpLgAAAAAAAAARV2l0aGRyYXdhbFBlbmRpbmcAAAAAAAABAAAAEndpdGhkcmF3YWxfcGVuZGluZwAAAAAAAwAAAAAAAAAGcmVhc29uAAAAAAARAAAAAQAAAAAAAAACdG8AAAAAABMAAAAAAAAAAAAAAAZhbW91bnQAAAAAAAsAAAAAAAAAAg==",
        "AAAABQAAAHpFbWl0dGVkIHdoZW4gcHJpbmNpcGFsIGlzIHdyaXR0ZW4gb2ZmIGJlY2F1c2UgdGhlIHBvb2wncyByZXBvcnRlZCBwb3NpdGlvbgpmZWxsIGJlbG93IHRoZSBwcmluY2lwYWwgc3VwcGxpZWQgdG8gaXQgKCM0MzEpLgAAAAAAAAAAABFZaWVsZExvc3NSZWFsaXplZAAAAAAAAAEAAAATeWllbGRfbG9zc19yZWFsaXplZAAAAAADAAAAAAAAAARsb3NzAAAACwAAAAAAAAAAAAAABmJlYXJlcgAAAAAH0AAAAApMb3NzQmVhcmVyAAAAAAAAAAAASVBhcnQgb2YgYGxvc3NgIG5vIG93ZWQgbGVnIGNvdWxkIGFic29yYiAoZXZlcnkgbGVnIGFscmVhZHkgd3JpdHRlbiB0byAwKS4AAAAAAAAKdW5hYnNvcmJlZAAAAAAACwAAAAAAAAAC",
        "AAAAAQAAAERUaGUgd2FyZWhvdXNlIG9wZXJhdG9yJ3MgZGVsaXZlcnkgYXR0ZXN0YXRpb24sIGNvbnN1bWVkIGJ5IGBzZXR0bGVgLgAAAAAAAAASQ29tbWl0bWVudERlbGl2ZXJ5AAAAAAADAAAAAAAAABJkZWxpdmVyZWRfcXVhbnRpdHkAAAAAAAQAAAAAAAAAC2dyYWRlX2luZGV4AAAAAAQAAAAAAAAADnNldHRsZW1lbnRfYnBzAAAAAAAE",
        "AAAAAQAAAAAAAAAAAAAAEkNvbW1pdG1lbnRUcmFuY2hlcwAAAAAAAwAAAAAAAAAIYWR2YW5jZTEAAAfQAAAAC1RyYW5jaGVWaWV3AAAAAAAAAAAIYWR2YW5jZTIAAAfQAAAAC1RyYW5jaGVWaWV3AAAAAGlBZGRpdGlvbmFsIGNvbnNlbnRlZCB0cmFuY2hlcywgaW4gdGhlIG9yZGVyIHRoZXkgd2VyZSBhZGRlZCBieQpgYWRkX3RyYW5jaGVgICh0cmFuY2hlIG51bWJlcnMgMywgNCwgLi4uKS4AAAAAAAAFZXh0cmEAAAAAAAPqAAAH0AAAABBFeHRyYVRyYW5jaGVWaWV3",
        "AAAABQAAARBFbWl0dGVkIGJ5IGBzZXRfYWxsb2NhdGlvbmAgYWZ0ZXIgdGhlIG1lbWJlciBlbnRpdGxlbWVudCBsZWRnZXIgaXMKcmVjb3JkZWQgKCMyMTIpLiBSZXBvcnRzIHRoZSBhZ2dyZWdhdGUgc2hhcGUgKG1lbWJlciBjb3VudCBhbmQgdG90YWwKc2hhcmUgYmFzaXMgcG9pbnRzKSB3aXRob3V0IGV4cG9zaW5nIGluZGl2aWR1YWwgaGFzaGVzLCBzbyBhbiBpbmRleGVyCmNhbiB2ZXJpZnkgY29tcGxldGVuZXNzIHdpdGhvdXQgZGVjb2RpbmcgdGhlIGZ1bGwgYWxsb2NhdGlvbiBsaXN0LgAAAAAAAAASQWxsb2NhdGlvblJlY29yZGVkAAAAAAABAAAAE2FsbG9jYXRpb25fcmVjb3JkZWQAAAAAAgAAAAAAAAAMbWVtYmVyX2NvdW50AAAABAAAAAAAAAAAAAAAD3RvdGFsX3NoYXJlX2JwcwAAAAAEAAAAAAAAAAI=",
        "AAAABQAAARtFbWl0dGVkIGJ5IGBzZXR0bGVgIHdoZW4gaXQgYXBwbGllcyB0aGUgZGVwZWcgbG9zcy1hbGxvY2F0aW9uIHJ1bGUgYWZ0ZXIgYQpwZWcgaG9sZCByYW4gb3V0IHdpdGggdGhlIHRva2VuIHN0aWxsIG9mZiBpdHMgcGVnICgjNDE3KS4gYHVuYWRqdXN0ZWRgIGlzCnRoZSBjb29wZXJhdGl2ZSdzIHRva2VuIHBheW1lbnQgYmVmb3JlIHRoZSBydWxlLCBgYWRqdXN0ZWRgIGFmdGVyIGl0OyB0aGUKZGlmZmVyZW5jZSBjYW1lIG91dCBvZiAob3Igd2VudCBiYWNrIHRvKSB0aGUgYnV5ZXIncyByZWZ1bmQuAAAAAAAAAAASRGVwZWdMb3NzQWxsb2NhdGVkAAAAAAABAAAAFGRlcGVnX2xvc3NfYWxsb2NhdGVkAAAAAwAAAAAAAAAFcHJpY2UAAAAAAAALAAAAAAAAAAAAAAAKdW5hZGp1c3RlZAAAAAAACwAAAAAAAAAAAAAACGFkanVzdGVkAAAACwAAAAAAAAAC",
        "AAAABQAAAOxFbWl0dGVkIGJ5IGBhZ3JlZV9mYWxsYmFja19yYXRlYCB3aGVuIGFsbCB0aHJlZSBwYXJ0aWVzIGFncmVlIGEgb25lLXRpbWUKbWFudWFsIGZhbGxiYWNrIEZYIHJhdGUgKCM0MjIpLiBSZWNvcmRzIHRoZSByYXRlIGFuZCB0aGUgb2ZmLWNoYWluCnJlZmVyZW5jZSBoYXNoIHNvIGluZGV4ZXJzIGNhbiByZWNvbmNpbGUgdGhlIGZhbGxiYWNrIGFnYWluc3QgdGhlIENCTiBvcgpvdGhlciBwdWJsaXNoZWQgc291cmNlLgAAAAAAAAASRmFsbGJhY2tSYXRlQWdyZWVkAAAAAAABAAAAFGZhbGxiYWNrX3JhdGVfYWdyZWVkAAAABAAAADxUaGUgYWdyZWVkIGZhbGxiYWNrIHJhdGUsIGluIHRoZSBvcmFjbGUncyByYXcgYHByaWNlYCB1bml0cy4AAAAEcmF0ZQAAAAsAAAAAAAAAQk9mZi1jaGFpbiByZWZlcmVuY2UgaGFzaCBmb3IgdGhlIGFncmVlZCByYXRlIChlLmcuIENCTiByYXRlIGhhc2gpLgAAAAAAD3NvdXJjZV9yZWZfaGFzaAAAAAPuAAAAIAAAAAEAAABFT25lIG9mIHRoZSB0aHJlZSBhZ3JlZWluZyBwYXJ0aWVzIChlbWl0dGVkIGFzIGEgdG9waWMgZm9yIGZpbHRlcmluZykuAAAAAAAACWFncmVlZF9ieQAAAAAAABMAAAABAAAAMUxlZGdlciB0aW1lc3RhbXAgd2hlbiB0aGUgYWdyZWVtZW50IHdhcyByZWNvcmRlZC4AAAAAAAAJYWdyZWVkX2F0AAAAAAAABgAAAAAAAAAC",
        "AAAABQAAAFxFbWl0dGVkIHdoZW4gYSBmbG9vci1wcmljZSBndWFyYW50ZWUgcmVxdWlyZXMgYSBidXllciB0b3AtdXAgYmVmb3JlCmBzZXR0bGVgIGNhbiBydW4gKCM0NTEpLgAAAAAAAAASRmxvb3JUb3B1cFJlcXVpcmVkAAAAAAABAAAAFGZsb29yX3RvcHVwX3JlcXVpcmVkAAAAAgAAADZBZGRpdGlvbmFsIGFtb3VudCB0aGUgYnV5ZXIgbXVzdCB0cmFuc2ZlciBpbnRvIGVzY3Jvdy4AAAAAAAZhbW91bnQAAAAAAAsAAAAAAAAATkluY2x1c2l2ZSBkZWFkbGluZSAoYG5vdyArIHJlbWFpbmRlcl93aW5kb3dfc2Vjc2ApIHRvIGNhbGwgYGZ1bmRfZmxvb3JfdG9wdXBgLgAAAAAACGRlYWRsaW5lAAAABgAAAAAAAAAC",
        "AAAABQAAAEpFbWl0dGVkIGJ5IGBjb21taXRfcGFuZWxfdm90ZWA6IGFuIGFyYml0ZXIgY29tbWl0dGVkIGEgaGlkZGVuIHZvdGUgKCM0NDIpLgAAAAAAAAAAABJQYW5lbFZvdGVDb21taXR0ZWQAAAAAAAEAAAAUcGFuZWxfdm90ZV9jb21taXR0ZWQAAAACAAAAG1RoZSBhcmJpdGVyIHRoYXQgY29tbWl0dGVkLgAAAAAHYXJiaXRlcgAAAAATAAAAAQAAABNUaGUgY29tbWl0dGVkIGhhc2guAAAAAApjb21taXRtZW50AAAAAAPuAAAAIAAAAAAAAAAC",
        "AAAABQAAAJNFbWl0dGVkIGJ5IGBhc3NpZ25fcmVjZWl2YWJsZWAgKCM0MzIpIOKAlCB0aGUgYnV5ZXIncyBvbi1jaGFpbiBub3RpY2UgdGhhdAp0aGUgY29vcGVyYXRpdmUncyBwYXlvdXQgbm93IGdvZXMgdG8gYGxlbmRlcmAgZmlyc3QsIHVwIHRvIGBhbW91bnRfY2FwYC4AAAAAAAAAABJSZWNlaXZhYmxlQXNzaWduZWQAAAAAAAEAAAATcmVjZWl2YWJsZV9hc3NpZ25lZAAAAAADAAAAAAAAAAtjb29wZXJhdGl2ZQAAAAATAAAAAQAAAAAAAAAGbGVuZGVyAAAAAAATAAAAAQAAAAAAAAAKYW1vdW50X2NhcAAAAAAACwAAAAAAAAAC",
        "AAAABQAAAMJFbWl0dGVkIHdoZW4gYHB1c2hfc2hhcmVzYCBwYXlzIGEgbWVtYmVyIHdobyBoYXMgbm8gd2FsbGV0IG9mIHRoZWlyIG93bgp0byB0aGUgY29vcGVyYXRpdmUgKCMzNzgpOiB0aGUgY29vcGVyYXRpdmUgY29tbWl0dGVkIGl0cyBvd24gYWRkcmVzcyBhcwp0aGF0IG1lbWJlcidzIHdhbGxldCwgYW5kIG5vdyBvd2VzIHRoZW0gb2ZmIGNoYWluLgAAAAAAAAAAABJTaGFyZVRvQ29vcGVyYXRpdmUAAAAAAAEAAAAUc2hhcmVfdG9fY29vcGVyYXRpdmUAAAACAAAAGVRoZSBtZW1iZXIncyBzYWx0ZWQgaGFzaC4AAAAAAAALbWVtYmVyX2hhc2gAAAAD7gAAACAAAAABAAAAJkFtb3VudCB0cmFuc2ZlcnJlZCB0byB0aGUgY29vcGVyYXRpdmUuAAAAAAAGYW1vdW50AAAAAAALAAAAAAAAAAI=",
        "AAAABQAAAP5FbWl0dGVkIGJ5IGBzd2VlcF9tZW1iZXJfcG9vbGAgKCMzNzcpOiB0aGUgcm91bmRpbmcgcmVtYWluZGVyIG9mIHRoZQptZW1iZXIgcG9vbCDigJQgd2hhdCBmbG9vcmluZyBldmVyeSBtZW1iZXIncyBzaGFyZSBsZWZ0IG92ZXIg4oCUIGFuZCB3aG8KcmVjZWl2ZWQgaXQuIFBhcnQgb2YgdGhlIHN3ZWVwJ3MgYW1vdW50LCBkaXNjbG9zZWQgb24gaXRzIG93biBzbyBhbgphdWRpdG9yIGNhbiB0ZWxsIGR1c3QgZnJvbSB1bmNsYWltZWQgc2hhcmVzLgAAAAAAAAAAABNBbGxvY2F0aW9uUmVtYWluZGVyAAAAAAEAAAAUYWxsb2NhdGlvbl9yZW1haW5kZXIAAAACAAAAN1RoZSByZW1haW5kZXIsIGluIHRoZSBzZXR0bGVtZW50IHRva2VuJ3Mgc21hbGxlc3QgdW5pdC4AAAAABmFtb3VudAAAAAAACwAAAAAAAAAhV2hvIHJlY2VpdmVkIGl0OiB0aGUgY29vcGVyYXRpdmUuAAAAAAAACXJlY2lwaWVudAAAAAAAABMAAAAAAAAAAg==",
        "AAAABQAAAMhFbWl0dGVkIGJ5IGBjYW5jZWxfd2l0aF91bndpbmRgIHdoZW4gYm90aCBwYXJ0aWVzIG11dHVhbGx5IGNhbmNlbCB3aXRoIHRoZQpQUkQgwqc3IGRlZmluZWQgdW53aW5kIHNjaGVkdWxlICgjNDUyKS4gT2ZmLWNoYWluIHJlcHV0YXRpb24gcmVwb3J0aW5nCnRyZWF0cyB0aGlzIG91dGNvbWUgYXMgKipubyBwZW5hbHR5KiogdG8gZWl0aGVyIHBhcnR5LgAAAAAAAAATQ2FuY2VsbGVkV2l0aFVud2luZAAAAAABAAAAFWNhbmNlbGxlZF93aXRoX3Vud2luZAAAAAAAAAMAAAAtQWdyZWVkIHRyZWF0bWVudCBvZiBhbHJlYWR5LWNsYWltZWQgYWR2YW5jZXMuAAAAAAAABnVud2luZAAAAAAH0AAAAAtVbndpbmRUZXJtcwAAAAAAAAAASFRvdGFsIGFkdmFuY2UgYW1vdW50IGFscmVhZHkgY2xhaW1lZCBieSB0aGUgY29vcGVyYXRpdmUgYXQgY2FuY2VsbGF0aW9uLgAAABBjbGFpbWVkX2FkdmFuY2VzAAAACwAAAAAAAAAxUmVtYWluaW5nIGVzY3Jvd2VkIGJhbGFuY2UgcmV0dXJuZWQgdG8gdGhlIGJ1eWVyLgAAAAAAAA9yZXR1cm5lZF9lc2Nyb3cAAAAACwAAAAAAAAAC",
        "AAAABQAAAJJFbWl0dGVkIGJ5IGByZXNvbHZlX2Rpc3B1dGVfc3BsaXRgIGFuZCBgYXJiaXRlcl9ydWxlX3NwbGl0YCB3aGVuIGEgZGlzcHV0ZWQKY29tbWl0bWVudCB0ZXJtaW5hdGVzIGJ5IGRpdmlkaW5nIHRoZSByZW1haW5pbmcgZXNjcm93IGJhbGFuY2UgKCM0NDMpLgAAAAAAAAAAABNEaXNwdXRlU3BsaXRTZXR0bGVkAAAAAAEAAAAVZGlzcHV0ZV9zcGxpdF9zZXR0bGVkAAAAAAAABAAAAFpXaGV0aGVyIHRoZSBzcGxpdCBjYW1lIGZyb20gcGFydHkgYWdyZWVtZW50IChgU3BsaXRgKSBvciBhbiBhcmJpdGVyIHJ1bGluZyAoYEFyYml0cmF0ZWRgKS4AAAAAAAdvdXRjb21lAAAAB9AAAAAORGlzcHV0ZU91dGNvbWUAAAAAAAEAAABDQ29vcGVyYXRpdmUncyBhZ3JlZWQgb3IgcnVsZWQgc2hhcmUgaW4gYmFzaXMgcG9pbnRzIChgMC4uPTEwXzAwMGApLgAAAAAPY29vcGVyYXRpdmVfYnBzAAAAAAQAAAAAAAAAW0Ftb3VudCB0cmFuc2ZlcnJlZCB0byB0aGUgY29vcGVyYXRpdmUgKGBmbG9vcihlc2Nyb3dfYmFsYW5jZSAqIGNvb3BlcmF0aXZlX2JwcyAvIDEwXzAwMClgKS4AAAAAEmNvb3BlcmF0aXZlX2Ftb3VudAAAAAAACwAAAAAAAABIQW1vdW50IHRyYW5zZmVycmVkIHRvIHRoZSBidXllciAoYGVzY3Jvd19iYWxhbmNlIC0gY29vcGVyYXRpdmVfYW1vdW50YCkuAAAADGJ1eWVyX2Ftb3VudAAAAAsAAAAAAAAAAg==",
        "AAAABQAAAOtFbWl0dGVkIGJ5IGByZWZyZXNoX2Z4X3F1b3RlX3N0YXR1c2Agd2hlbiBgZnhfcXVvdGVfc3RhbGVgIGNoYW5nZXMgKCMyMTApLgpgc2luZ2xlLXZhbHVlYCBpcyB0aGUgbWVhc3VyZWQtY2hlYXBlc3QgZW5jb2RpbmcgZm9yIGEgb25lLWZpZWxkIGV2ZW50CihubyBmaWVsZC1uYW1lIGtleXMgdG8gY2FycnkpOyBzZWUgYGRvY3MvZ2FzLWNvc3RzLm1kYCDCpyJFdmVudCBlbWlzc2lvbiBieQpkYXRhX2Zvcm1hdCIuAAAAAAAAAAATRnhRdW90ZVN0YWxlQ2hhbmdlZAAAAAABAAAAFmZ4X3F1b3RlX3N0YWxlX2NoYW5nZWQAAAAAAAEAAAAAAAAABXN0YWxlAAAAAAAAAQAAAAAAAAAA",
        "AAAABQAAAeRFbWl0dGVkIHdoZW4gYW4gYWR2YW5jZSB0cmFuY2hlIGlzIGNsYWltZWQgb24gYSBjb21taXRtZW50IHdpdGggYW4KYWxsb2NhdGlvbiByb290ICgjMzg0KTogdGhlIG1lbWJlcnMnIHBhcnQgb2YgdGhlIHRyYW5jaGUgc3RheXMgaW4gdGhlCmNvbnRyYWN0IGZvciB0aGVtIHRvIGNsYWltLCBhbmQgdGhlIGNvb3BlcmF0aXZlIHJlY2VpdmVzIHRoZSByZXN0LgoKRW1pdHRlZCBqdXN0IGJlZm9yZSB0aGUgdHJhbmNoZSdzIGBUcmFuY2hlQ2xhaW1lZGAsIHdob3NlIGBhbW91bnRgIGlzIHN0aWxsCnRoZSB3aG9sZSB0cmFuY2hlLiBUaGUgY29vcGVyYXRpdmUgcmVjZWl2ZWQgYFRyYW5jaGVDbGFpbWVkLmFtb3VudCAtCmFtb3VudGAuIEFuIEFQSSBpc3N1aW5nIHZvdWNoZXJzIG9uIG9ic2VydmVkIGNsYWltcyBzaXplcyB0aGUKY29vcGVyYXRpdmUncyB2b3VjaGVycyBmcm9tIHRoYXQgZGlmZmVyZW5jZSwgbm90IGZyb20gdGhlIHdob2xlIHRyYW5jaGUuAAAAAAAAABNNZW1iZXJBZHZhbmNlRnVuZGVkAAAAAAEAAAAVbWVtYmVyX2FkdmFuY2VfZnVuZGVkAAAAAAAAAwAAADRUaGUgdHJhbmNoZSdzIDEtYmFzZWQgaW5kZXgsIGFzIGluIGBUcmFuY2hlQ2xhaW1lZGAuAAAAB3RyYW5jaGUAAAAABAAAAAEAAAArV2hhdCB0aGlzIHRyYW5jaGUgYWRkZWQgdG8gdGhlIG1lbWJlciBwb29sLgAAAAAGYW1vdW50AAAAAAALAAAAAAAAAD5FdmVyeXRoaW5nIHBhaWQgaW50byB0aGUgcG9vbCBzbyBmYXIsIGFkdmFuY2VzIGFuZCBzZXR0bGVtZW50LgAAAAAAC3Bvb2xfZnVuZGVkAAAAAAsAAAAAAAAAAg==",
        "AAAABQAAAOlFbWl0dGVkIGJ5IGBzZXR0bGVgIHdoZW4gdGhlIHN3YXAgcGF0aCBpcyBza2lwcGVkIGFuZCB0aGUgY29vcGVyYXRpdmUgaXMKcGFpZCBpbiB0aGUgZXNjcm93IHRva2VuIGluc3RlYWQgKCM0MjMpLiBgcmVhc29uYCBpcyBgInNsaXBwYWdlImAgd2hlbgp0aGUgc3dhcCB3b3VsZCBicmVhY2ggYG1heF9zbGlwcGFnZV9icHNgLCBvciBgInJvdXRlciJgIHdoZW4gdGhlIHJvdXRlcgpjb3VsZCBub3QgYW5zd2VyLgAAAAAAAAAAAAATU3dhcEZlbGxCYWNrVG9Ub2tlbgAAAAABAAAAF3N3YXBfZmVsbF9iYWNrX3RvX3Rva2VuAAAAAAIAAAA6VGhlIGNvb3BlcmF0aXZlJ3Mgc2hhcmUgdGhhdCB3YXMgcGFpZCBpbiB0aGUgZXNjcm93IHRva2VuLgAAAAAADGNvb3BfcGF5bWVudAAAAAsAAAAAAAAAIFdoeSB0aGUgc3dhcCBwYXRoIHdhcyBub3QgdGFrZW4uAAAABnJlYXNvbgAAAAAAEQAAAAEAAAAC",
        "AAAAAQAAANJUaGUgY29vcGVyYXRpdmUncyBjb21taXRtZW50IHRvIGl0cyBtZW1iZXIgd2FsbGV0IGxpc3QgKFJ1bmcgMiwgIzM4OCDCpzUpLgoKU2V0IG9uY2UgaW4gYERyYWZ0YCBhbmQgaW1tdXRhYmxlIGFmdGVyOiBhIHJvb3QgdGhlIGJ1eWVyIGRpZCBub3QgYWdyZWUgdG8KaXMgYSByb290IHRoZSBjb29wZXJhdGl2ZSBjb3VsZCByZXBvaW50IHRvIGl0cyBvd24gd2FsbGV0cy4AAAAAAAAAAAAUQWxsb2NhdGlvbkNvbW1pdG1lbnQAAAADAAAAY0hvdyBtYW55IGxlYXZlcyB0aGUgdHJlZSBoYXMuIFJlY29yZGVkIHNvIGFuIGF1ZGl0b3IgY2FuIHRlbGwgYQpjb21wbGV0ZSBsaXN0IGZyb20gYSB0cnVuY2F0ZWQgb25lLgAAAAAMbWVtYmVyX2NvdW50AAAABAAAACpNZXJrbGUgcm9vdCBvdmVyIHRoZSBzb3J0ZWQgbWVtYmVyIGxlYXZlcy4AAAAAAARyb290AAAD7gAAACAAAAB2U3VtIG9mIHRoZSBhbGxvY2F0aW9uJ3MgYHNoYXJlX2Jwc2AsIGNvcGllZCBmcm9tIHRoZSByZWNvcmRlZAphbGxvY2F0aW9uIHNvIGBzZXR0bGVgIG5lZWQgbm90IHJlLXJlYWQgdGhlIG1lbWJlciBsaXN0LgAAAAAAD3RvdGFsX3NoYXJlX2JwcwAAAAAE",
        "AAAAAQAAAN9UaGUgY29vcGVyYXRpdmUncyBzZXR0bGVtZW50IHBheW91dCwgYXNzaWduZWQgdG8gYSBsZW5kZXIgKCM0MzIpIOKAlApyZWNlaXZhYmxlIGZpbmFuY2luZy4gQXQgZXZlcnkgdGVybWluYWwgcGF5b3V0IHRvIHRoZSBjb29wZXJhdGl2ZSB0aGUKbGVuZGVyIGlzIHBhaWQgZmlyc3QsIHVwIHRvIGBhbW91bnRfY2FwYCBpbiB0b3RhbDsgdGhlIHJlc3QgZ29lcyB0byB0aGUKY29vcGVyYXRpdmUuAAAAAAAAAAAUUmVjZWl2YWJsZUFzc2lnbm1lbnQAAAADAAAAbFRoZSBtb3N0IHRoZSBsZW5kZXIgY2FuIHJlY2VpdmUsIGluIHRvdGFsLCBpbiB0aGUgc2V0dGxlbWVudCB0b2tlbidzCnNtYWxsZXN0IHVuaXQgKGAxLi49TUFYX1RPVEFMX0FNT1VOVGApLgAAAAphbW91bnRfY2FwAAAAAAALAAAAM1RoZSBsZW5kZXIgdGhlIGNvb3BlcmF0aXZlJ3MgcGF5b3V0IGlzIGFzc2lnbmVkIHRvLgAAAAAGbGVuZGVyAAAAAAATAAAAa0hvdyBtdWNoIG9mIGBhbW91bnRfY2FwYCBoYXMgYmVlbiBhbGxvY2F0ZWQgdG8gdGhlIGxlbmRlciBzbyBmYXIKKHBhaWQsIG9yIHF1ZXVlZCBhcyBhIHBlbmRpbmcgd2l0aGRyYXdhbCkuAAAAAARwYWlkAAAACw==",
        "AAAABQAAAKxFbWl0dGVkIGJ5IGBmb3JmZWl0X2FyYml0ZXJfYm9uZGAgd2hlbiB0aGUgYXJiaXRlciBmYWlscyB0byBydWxlIHdpdGhpbgpgcnVsaW5nX2RlYWRsaW5lYDogZmVlcyBhcmUgcmVmdW5kZWQgYW5kIHRoZSBib25kIGlzIHNwbGl0IGJldHdlZW4gdGhlCmJ1eWVyIGFuZCBjb29wZXJhdGl2ZSAoIzQ0NikuAAAAAAAAABRBcmJpdGVyQm9uZEZvcmZlaXRlZAAAAAEAAAAWYXJiaXRlcl9ib25kX2ZvcmZlaXRlZAAAAAAABQAAACFBcmJpdGVyIHdob3NlIGJvbmQgd2FzIGZvcmZlaXRlZC4AAAAAAAAHYXJiaXRlcgAAAAATAAAAAQAAADBQb3J0aW9uIG9mIHRoZSBmb3JmZWl0ZWQgYm9uZCBwYWlkIHRvIHRoZSBidXllci4AAAAKYnV5ZXJfYm9uZAAAAAAACwAAAAAAAAA2UG9ydGlvbiBvZiB0aGUgZm9yZmVpdGVkIGJvbmQgcGFpZCB0byB0aGUgY29vcGVyYXRpdmUuAAAAAAAQY29vcGVyYXRpdmVfYm9uZAAAAAsAAAAAAAAAIUZlZSBhbW91bnQgcmVmdW5kZWQgdG8gdGhlIGJ1eWVyLgAAAAAAABBidXllcl9mZWVfcmVmdW5kAAAACwAAAAAAAAAnRmVlIGFtb3VudCByZWZ1bmRlZCB0byB0aGUgY29vcGVyYXRpdmUuAAAAABZjb29wZXJhdGl2ZV9mZWVfcmVmdW5kAAAAAAALAAAAAAAAAAI=",
        "AAAABQAAAQZFbWl0dGVkIGJ5IGByZXBsYWNlX29yYWNsZV9jb25maWdgIHdoZW4gYm90aCBwYXJ0aWVzIGNvbnNlbnQgdG8gc3dhcCB0aGUKb3JhY2xlIGFkZHJlc3MgKCMyMTUpLiBUaGUgb2xkIGNvbmZpZyBpcyBub3Qgc3RvcmVkIGFmdGVyIHJlcGxhY2VtZW50OwpzdWJzY3JpYmVycyB0aGF0IG5lZWQgaXQgY2FuIHJlYWQgaXQgZnJvbSB0aGlzIGV2ZW50J3MgY29udGV4dCwgdmlhIHRoZQpwcmV2aW91cyBgaW5pdGlhbGl6ZWAgdHJhbnNhY3Rpb24ncyBhcmd1bWVudHMuAAAAAAAAAAAAFE9yYWNsZUNvbmZpZ1JlcGxhY2VkAAAAAQAAABZvcmFjbGVfY29uZmlnX3JlcGxhY2VkAAAAAAABAAAAAAAAABNuZXdfb3JhY2xlX2NvbnRyYWN0AAAAABMAAAAAAAAAAg==",
        "AAAABQAAAEZFbWl0dGVkIGJ5IGBzZXR0bGVgIHdoZW4gYSBSdW5nIDIgY29tbWl0bWVudCBob2xkcyBiYWNrIGEgbWVtYmVyIHBvb2wuAAAAAAAAAAAAFU1lbWJlclBvb2xGdW5kZWRFdmVudAAAAAAAAAEAAAAYbWVtYmVyX3Bvb2xfZnVuZGVkX2V2ZW50AAAAAwAAAAAAAAAGYW1vdW50AAAAAAALAAAAAAAAAAAAAAAPdG90YWxfc2hhcmVfYnBzAAAAAAQAAAAAAAAAAAAAAA5jbGFpbV9kZWFkbGluZQAAAAAABgAAAAAAAAAC",
        "AAAABQAAAGlFbWl0dGVkIGJ5IGBjb25maWd1cmVfZGVwZWdfYnJlYWtlcmAgd2hlbiBib3RoIHBhcnRpZXMgYWdyZWUgdGhlIGRlcGVnCmNpcmN1aXQgYnJlYWtlciBpbiBgRHJhZnRgICgjNDE3KS4AAAAAAAAAAAAAFkRlcGVnQnJlYWtlckNvbmZpZ3VyZWQAAAAAAAEAAAAYZGVwZWdfYnJlYWtlcl9jb25maWd1cmVkAAAABQAAAAAAAAAPb3JhY2xlX2NvbnRyYWN0AAAAABMAAAAAAAAAAAAAAAlwZWdfcHJpY2UAAAAAAAALAAAAAAAAAAAAAAATZGVwZWdfdGhyZXNob2xkX2JwcwAAAAAEAAAAAAAAAAAAAAANbWF4X2hvbGRfc2VjcwAAAAAAAAYAAAAAAAAAAAAAABRidXllcl9sb3NzX3NoYXJlX2JwcwAAAAQAAAAAAAAAAg==",
        "AAAAAAAABABEcmFmdCAtPiBMb2NrZWQuIFB1bGxzIHRoZSBidXllcidzICoqZGVwb3NpdCoqIGludG8gdGhlIGNvbnRyYWN0IOKAlApgYWR2YW5jZTFfYnBzICsgYWR2YW5jZTJfYnBzYCBvZiBgdG90YWxfYW1vdW50YCwgbm90IHRoZSBmdWxsCmFtb3VudC4gU2VlIG1vZHVsZSBkb2NzIGZvciB3aHkgdGhpcyBjaGFuZ2VkIGZyb20gZWFybGllciB2ZXJzaW9ucwpvZiB0aGlzIGNvbnRyYWN0LCB3aGljaCBlc2Nyb3dlZCBldmVyeXRoaW5nIGhlcmUuCgpSZXF1aXJlcyBidXllciBhdXRoLgoKKipSZWZ1c2VkIG9uY2UgYGRlbGl2ZXJ5X2RlYWRsaW5lYCBoYXMgc3RyaWN0bHkgcGFzc2VkICgjMjc3KSoqOiB0aGUKZGVsaXZlcnkgd2luZG93IGNvdW50cyBmcm9tIGBpbml0aWFsaXplYCwgbm90IGZyb20gdGhpcyBjYWxsIChzZWUKYENvbW1pdG1lbnQ6OmRlbGl2ZXJ5X2RlYWRsaW5lYCBmb3Igd2h5KSwgc28gbG9ja2luZyBhZnRlciBpdCB3b3VsZApidXkgdGhlIGJ1eWVyIGEgc2FtZS1zZWNvbmQgYHJlY2xhaW1fb25fbm9uZGVsaXZlcnlgIGFuZCBhIGZyZWUKYEZvcmZlaXRlZGAgYWdhaW5zdCBhIGNvb3BlcmF0aXZlIHRoYXQgbmV2ZXIgaGFkIHRpbWUgdG8gZGVsaXZlci4KVGhlIGRlYWRsaW5lIHNlY29uZCBpdHNlbGYgaXMgc3RpbGwgaW4gdGltZSDigJQgYG5vdyA+IGRlbGl2ZXJ5X2RlYWRsaW5lYAppcyB0aGUgb25seSByZWplY3Rpb24gKGBSZW1haW5kZXJXaW5kb3dQYXNzZWRgL2BDbGFpbVdpbmRvd1Bhc3NlZGAKdXNlIHRoZSBzYW1lIGluY2x1c2l2ZSBjdXQtb2ZmKSwgc28KYGxvY2tfZXhhY3RseV9hdF90aGVfZGVsaXZlcnlfZGVhZGxpbmVfc3RpbGxfc3VjY2VlZHNgIHBpbnMgdGhlCmJvdW5kYXJ5IGZyb20gYm90aCBzaWRlcy4gUmVqZWN0aW5nIGhlcmUgaXMgdGhlIGd1YXJkIGhhbGYgb2YgdGhlCmZpeDsgdGhlIGFsdGVybmF0aXZlIGNvbnNpZGVyZWQgYW5kIG5vdCB0YWtlbiB3YXMgcmUtYW5jaG9yaW5nCmBkZWxpdmVyeV9kZWFkbGluZWAgdG8gYG1heChkZWxpdmVyeV9kZWFkbGluZSwgbG9jAAAABGxvY2sAAAAAAAAAAQAAA+kAAAACAAAH0AAAAAVFcnJvcgAAAA==",
        "AAAAAAAABABNdXR1YWwgY2FuY2VsbGF0aW9uIOKAlCBQUkQgwqc3OiAiRGVmaW5lZCB1bndpbmQ6IGFkdmFuY2Ugc2V0dGxlZCBwZXIKYWdyZWVkIHNjaGVkdWxlLCByZW1haW5pbmcgZXNjcm93IHJldHVybmVkLCBubyBwZW5hbHR5LCBsb2dnZWQuIgpBbGxvd2VkIGZyb20gYW55IHByZS1kZWxpdmVyeSBzdGF0ZSAoYERyYWZ0YCB0aHJvdWdoCmBSZWFkeUZvckRlbGl2ZXJ5YCkuIE5vdCBmcm9tIGBEZWxpdmVyZWRgIG9ud2FyZCDigJQgYXQgdGhhdCBwb2ludApgc2V0dGxlYCBpcyB0aGUgY29ycmVjdCBwYXRoLCBhbiB1bndpbmQgZG9lc24ndCBhcHBseSBhbnltb3JlLgoKUmVxdWlyZXMgKipib3RoKiogdGhlIGJ1eWVyJ3MgYW5kIHRoZSBjb29wZXJhdGl2ZSdzIGF1dGggaW4gdGhlIHNhbWUKY2FsbCwgc2luY2UgdGhpcyBpcyBtdXR1YWwsIG5vdCB1bmlsYXRlcmFsIOKAlCB1bmxpa2UgYHJlY2xhaW1fKmAsCndoaWNoIGlzIHRoZSBidXllcidzIHVuaWxhdGVyYWwgcmlnaHQgb25jZSBhIGNsYWltIHdpbmRvdyBsYXBzZXMgb24KaXRzIG93bi4KCiJBZHZhbmNlIHNldHRsZWQgcGVyIGFncmVlZCBzY2hlZHVsZSwgbm8gcGVuYWx0eSI6IHdoYXRldmVyJ3MKYWxyZWFkeSBiZWVuIGNsYWltZWQgc3RheXMgd2l0aCB0aGUgY29vcGVyYXRpdmUg4oCUIHRoaXMgZG9lc24ndCBjbGF3CmFueXRoaW5nIGJhY2suICJSZW1haW5pbmcgZXNjcm93IHJldHVybmVkIjogd2hhdGV2ZXIncyBzdGlsbCBpbiB0aGUKY29udHJhY3QgKHplcm8sIGlmIG5vdGhpbmcgd2FzIGV2ZXIgbG9ja2VkKSBnb2VzIGJhY2sgdG8gdGhlIGJ1eWVyLAp2aWEgdGhlIHNhbWUgYmFsYW5jZS1iYXNlZCB0cmFuc2ZlciBgc2V0dGxlYCB1c2VzLCBzbyBpdCdzIGNvcnJlY3QKcmVnYXJkbGVzcyBvZiBjbGFpbS9yZWNsYWltIGhpc3Rvcnkgb3IgaG93IG11Y2ggb2YgdGhlIGRlcG9zaXQgdnMuCnJlbWFpbmRlciBoYWQgYmVlbiBmdW5kZWQuICJMb2dnZWQiOiB0aGUgc3RhdGUgdHJhbnNpdGlvbiBhbmQgdGhlCnRyYW5zZmVyIGJvdGggbGFuZCBvbiB0AAAABmNhbmNlbAAAAAAAAAAAAAEAAAPpAAAAAgAAB9AAAAAFRXJyb3IAAAA=",
        "AAAAAAAABABEZWxpdmVyZWQgLT4gU2V0dGxlZC4gU3BsaXRzIHRoZSBjb250cmFjdCdzIHJlbWFpbmluZyB0b2tlbiBiYWxhbmNlCih0aGUgZnVuZGVkIHJlbWFpbmRlciDigJQgYWR2YW5jZXMgYWxyZWFkeSBsZWZ0IHRoZSBjb250cmFjdCB2aWEKYGNsYWltX3RyYW5jaGVgL2ByZWNsYWltX3RyYW5jaGVgIGJ5IHRoaXMgcG9pbnQpIGJldHdlZW4gdGhlCmNvb3BlcmF0aXZlIGFuZCBhIHNob3J0ZmFsbCByZWZ1bmQgdG8gdGhlIGJ1eWVyLCBwZXIKYGNvbmZpcm1fZGVsaXZlcnlgJ3MgYHNldHRsZW1lbnRfYnBzYC4KCiJBZHZhbmNlIG5vdCBjbGF3ZWQgYmFjayIgKFBSRCDCpzcsIHBhcnRpYWwgZGVsaXZlcnkpOiB3aGF0ZXZlciB0aGUKY29vcGVyYXRpdmUgYWxyZWFkeSBjbGFpbWVkIHZpYSBgY2xhaW1fYWR2YW5jZV8xYC9gY2xhaW1fYWR2YW5jZV8yYApzdGF5cyB0aGVpcnMgcmVnYXJkbGVzcyBvZiB0aGUgZmluYWwgYHNldHRsZW1lbnRfYnBzYCDigJQgdGhpcyBvbmx5CmFkanVzdHMgdGhlICpyZW1haW5kZXIqIHBheW1lbnQuIGBhZGp1c3RlZF90b3RhbCA9IHRvdGFsX2Ftb3VudCAqCnNldHRsZW1lbnRfYnBzIC8gMTBfMDAwYCBpcyB0aGUgZnVsbCBjb250cmFjdCB2YWx1ZSB0aGUgZGVsaXZlcnkKYWN0dWFsbHkgZWFybmVkOyBzdWJ0cmFjdGluZyB3aGF0IHRoZSBjb29wZXJhdGl2ZSBhbHJlYWR5IGNsYWltZWQKZ2l2ZXMgd2hhdCdzIHN0aWxsIG93ZWQgdG8gdGhlbSBmcm9tIHRoZSByZW1haW5kZXIgKGZsb29yZWQgYXQKemVybywgc2luY2UgY2xhaW1lZCBhZHZhbmNlcyBhcmUgbmV2ZXIgY2xhd2VkIGJhY2sgZXZlbiBpZiBhIHNldmVyZQpzaG9ydGZhbGwgbWVhbnMgdGhleSB0ZWNobmljYWxseSBvdmVyLWVhcm5lZCBhbHJlYWR5KS4gV2hhdGV2ZXIgb2YKdGhlIHJlbWFpbmRlciBiYWxhbmNlIGlzbid0IG93ZWQgZ29lcyBiYWNrIHRvIHRoZSBidXllciBhcyBhCnNob3J0ZmFsbCByZWZ1bmQuCgoqKlJlcXVpcmVzIGJvdGggYWR2YW5jZSB0cmFuY2hlcyBhbHJlYWR5IHJlc29sdmVkKiogKGVhY2ggAAAABnNldHRsZQAAAAAAAAAAAAEAAAPpAAAAAgAAB9AAAAAFRXJyb3IAAAA=",
        "AAAAAAAAA+9SZWFkcyB0aGUgc2V0dGxlbWVudCB0b2tlbidzIHByaWNlIGFuZCBvcGVucyBvciBjbG9zZXMgdGhlIHBlZyBob2xkCigjNDE3KS4gUGVybWlzc2lvbmxlc3Mg4oCUIG5vIGF1dGggcmVxdWlyZWQ6IGl0IHJlY29yZHMgYW4gb3JhY2xlIGZhY3QKYW5kIG1vdmVzIG5vdGhpbmcsIHRoZSBzYW1lIHJlYXNvbmluZyBhcyBgcmVmcmVzaF9meF9xdW90ZV9zdGF0dXNgLgoKLSBObyBob2xkIHlldCwgdG9rZW4gb2ZmIGl0cyBwZWcg4oCUIG9yIHRoZSBvcmFjbGUgY2Fubm90IGJlIHJlYWQgYXQKYWxsIOKAlCBvcGVucyB0aGUgaG9sZCB1bnRpbCBgbm93ICsgbWF4X2hvbGRfc2Vjc2AgKGBQZWdIb2xkRW50ZXJlZGApLgpBbiB1bnJlYWRhYmxlIG9yYWNsZSBvcGVucyBvbmUgdG9vLCBzbyBhIGRlYWQgZmVlZCBkZWxheXMKc2V0dGxlbWVudCBieSBhdCBtb3N0IHRoZSBob2xkIHJhdGhlciB0aGFuIGZvcmV2ZXIuCi0gSG9sZCBvcGVuLCBmcmVzaCBxdW90ZSBiYWNrIGluc2lkZSB0aGUgYmFuZDogY2xvc2VzIGl0CihgUGVnSG9sZFJlY292ZXJlZGApIOKAlCB0aGUgb3JhY2xlLWRyaXZlbiBleGl0LgotIEhvbGQgb3Blbiwgc3RpbGwgb2ZmIGl0cyBwZWc6IHJlY29yZHMgdGhlIGxhdGVzdCBwcmljZSBmb3IgdGhlCmxvc3MtYWxsb2NhdGlvbiBydWxlLiBUaGUgZXhwaXJ5IG5ldmVyIG1vdmVzLgotIEFueXRoaW5nIGVsc2UgY2hhbmdlcyBub3RoaW5nLiBBIGNvbW1pdG1lbnQgZ2V0cyBvbmUgaG9sZCBvbmx5LCBzbwp0aGUgdG90YWwgZGVsYXkgYSBkZXBlZyBjYW4gYWRkIHRvIHNldHRsZW1lbnQgaXMgYG1heF9ob2xkX3NlY3NgLgoKVGhlIGhvbGQgaXMgYSByZWNvcmQgYmVzaWRlIHRoZSBzdGF0dXMsIG5vdCBhIGBTdGF0dXNgIHZhcmlhbnQsIGZvcgp0aGUgcmVhc29uIGByZWZyZXNoX2Z4X3F1b3RlX3N0YXR1c2AgZ2l2ZXM6IGl0IGdhdGVzIG9uZSBzdGVwIG9mCnNldHRsZW1lbnQsIGFuZCB0aGUgY29tbWl0bWVudCBpcyBzdGlsbCBgRGVsaXZlcmVkYCB0aHJvdWdob3V0LgAAAAAJY2hlY2tfcGVnAAAAAAAAAAAAAAEAAAPpAAAAAgAAB9AAAAAFRXJyb3IAAAA=",
        "AAAAAAAAAEtObyBhdXRoIHJlcXVpcmVkIOKAlCByZWFkLW9ubHkgdmlldzogdGhlIGF0dGFjaGVkIHBhcmFtZXRyaWMgY292ZXIsIGlmIGFueS4AAAAACWdldF9jb3ZlcgAAAAAAAAAAAAABAAAD6AAAABM=",
        "AAAAAAAAAZBBdHRhY2hlcyBhIHBhcmFtZXRyaWMgY292ZXIgdG8gdGhpcyBjb21taXRtZW50LCByZXBsYWNlcyBpdCwgb3IKZGV0YWNoZXMgaXQgd2l0aCBgTm9uZWAgKCM0MzUpLgoKKipBdXRoKio6IGJ1eWVyIGFuZCBjb29wZXJhdGl2ZSwgZGVkdXBsaWNhdGVkLgoqKlByZWNvbmRpdGlvbioqOiBjb21taXRtZW50IG11c3QgYmUgaW4gYERyYWZ0YC4KKipTdGF0ZSBjaGFuZ2VzKio6IHJlY29yZHMgdGhlIGFkZHJlc3MuIEVtaXRzIFtgQ292ZXJTZXRgXS4gTm8gZnVuZHMgbW92ZS4KCiMgRXJyb3JzCgotIFtgRXJyb3I6Ok5vdEluaXRpYWxpemVkYF0g4oCUIGBpbml0aWFsaXplYCBoYXMgbm90IHJ1biB5ZXQuCi0gW2BFcnJvcjo6SW52YWxpZFN0YXRlYF0g4oCUIGNvbW1pdG1lbnQgaXMgbm90IGluIGBEcmFmdGAuAAAACXNldF9jb3ZlcgAAAAAAAAEAAAAAAAAABWNvdmVyAAAAAAAD6AAAABMAAAABAAAD6QAAAAIAAAfQAAAABUVycm9yAAAA",
        "AAAAAAAAADhObyBhdXRoIHJlcXVpcmVkIOKAlCByZWFkLW9ubHkgdmlldywgY2FsbGFibGUgYnkgYW55b25lLgAAAApnZXRfc3RhdHVzAAAAAAAAAAAAAQAAA+kAAAfQAAAABlN0YXR1cwAAAAAH0AAAAAVFcnJvcgAAAA==",
        "AAAAAAAABABDcmVhdGVzIHRoZSBjb21taXRtZW50IGluIGBEcmFmdGAuIE5vIGZ1bmRzIG1vdmUgeWV0LgoKUmVxdWlyZXMgdGhlIGJ1eWVyJ3MgYXV0aCBiZWNhdXNlIHRoZXkncmUgdGhlIG9uZSBjb21taXR0aW5nIHRvIGEKZnV0dXJlIGRlcG9zaXQg4oCUIHRoZSBjb29wZXJhdGl2ZSBhbmQgd2FyZWhvdXNlIG9wZXJhdG9yIGRvbid0IG5lZWQKdG8gY28tc2lnbiBjb250cmFjdCBjcmVhdGlvbiBpdHNlbGYsIG9ubHkgdGhlIHN0YXRlIHRyYW5zaXRpb25zCnRoYXQgbWF0dGVyIHRvIHRoZW0gKGBtYXJrX2NoZWNrcG9pbnRgLCBgY29uZmlybV9kZWxpdmVyeWApLgoKVGhlIHRocmVlIHBhcnR5IGFkZHJlc3NlcyBhcmUgKm5vdCogcmVxdWlyZWQgdG8gYmUgZGlzdGluY3QsIG9uCnB1cnBvc2UuIFJvbGUgc2VwYXJhdGlvbiBpcyBlbmZvcmNlZCB3aGVyZSBpdCBtYXR0ZXJzIOKAlCBhdCBlYWNoCnN0YXRlIHRyYW5zaXRpb24sIGJ5IHRoYXQgcm9sZSdzIG93biBgcmVxdWlyZV9hdXRoKClgIOKAlCByYXRoZXIgdGhhbgpieSBhIGRpc3RpbmN0bmVzcyBjaGVjayBoZXJlLiBDb2xsYXBzaW5nIGJ1eWVyLCBjb29wZXJhdGl2ZSBhbmQKd2FyZWhvdXNlIG9udG8gb25lIHByaW5jaXBhbCBpcyBhIGxlZ2l0aW1hdGUgZGVwbG95bWVudCBjaG9pY2UgKGEKY29vcGVyYXRpdmUgdGhhdCBhbHNvIHJ1bnMgdGhlIHdhcmVob3VzZSwgb3IgYSBtaW5pbWFsIHNpbmdsZS1zaWduZXIKdmFsaWRhdGlvbiBkZXBsb3ltZW50KTsgYGluaXRpYWxpemVgIHJlY29yZHMgdGhlIHBhcnRpZXMgaXQgaXMgaGFuZGVkCmFuZCBkb2VzIG5vdCBzZWNvbmQtZ3Vlc3MgdGhlbS4gVGhlIGNvbnNlcXVlbmNlIGlzIGFjY2VwdGVkLCBub3QKaGlkZGVuOiB3aXRoIG9uZSBwcmluY2lwYWwgaW4gYWxsIHRocmVlIHJvbGVzIGV2ZXJ5IG11bHRpLXBhcnR5CmNvbnNlbnQgZ2F0ZSByZWR1Y2VzIHRvIHRoYXQgc2luZ2xlIHNpZ25lci4gU2VlIHRoZSB0ZXN0cwpgaW5pdGlhbGl6ZV9hbGxvd3NfYnV5ZXJfY29vcGVyYXRpdmVfYW5kX3dhcmVob3VzZV90AAAACmluaXRpYWxpemUAAAAAAAgAAAAAAAAABWJ1eWVyAAAAAAAAEwAAAAAAAAALY29vcGVyYXRpdmUAAAAAEwAAAAAAAAASd2FyZWhvdXNlX29wZXJhdG9yAAAAAAATAAAAAAAAAAV0b2tlbgAAAAAAABMAAAAAAAAABXRlcm1zAAAAAAAH0AAAAA9Db21taXRtZW50VGVybXMAAAAAAAAAAARtZXRhAAAH0AAAAA5Db21taXRtZW50TWV0YQAAAAAAAAAAAA1vcmFjbGVfY29uZmlnAAAAAAAD6AAAB9AAAAAMT3JhY2xlQ29uZmlnAAAAAAAAABJwcmljZV9pbmRleF9jb25maWcAAAAAA+gAAAfQAAAAEFByaWNlSW5kZXhDb25maWcAAAABAAAD6QAAAAIAAAfQAAAABUVycm9yAAAA",
        "AAAAAAAABABBZGRzIGEgY29uc2VudGVkIG1pZC1zZWFzb24gYWR2YW5jZSB0cmFuY2hlIGFuZCBmdW5kcyBpdCBpbiB0aGUgc2FtZQpjYWxsICgjNDQwKS4gVGhlIGJ1eWVyIGFuZCB0aGUgY29vcGVyYXRpdmUgbXVzdCBib3RoIGF1dGhvcml6ZSB0aGUKYWRkaXRpb247IHRoZSBidXllcidzIHRva2VucyBtb3ZlIGludG8gZXNjcm93IGltbWVkaWF0ZWx5IGFuZCB0aGUgbmV3CnRyYW5jaGUncyBjbGFpbSB3aW5kb3cgb3BlbnMgZm9yIGBjbGFpbV93aW5kb3dfc2Vjc2Agc3RhcnRpbmcgbm93LgoKKipBdXRoKio6IGByZXF1aXJlX29uY2VfZWFjaGAgb2YgYnV5ZXIgKyBjb29wZXJhdGl2ZSDigJQgYm90aCBwYXJ0aWVzCm11c3QgY29uc2VudCB0byB0aGUgZXh0cmEgYWR2YW5jZSBhbmQgdGhlIGJ1eWVyIHBheXMgZm9yIGl0LgoqKlByZWNvbmRpdGlvbioqOiBjb21taXRtZW50IGlzIGFjdGl2ZSB3aXRoIGZ1bmRzIGF0IHN0YWtlIGFuZCBub3QgeWV0CmRlbGl2ZXJlZCAoYExvY2tlZGAgdGhyb3VnaCBgUmVhZHlGb3JEZWxpdmVyeWApLCBhbmQgZmV3ZXIgdGhhbgpbYE1BWF9UUkFOQ0hFU2BdIHRyYW5jaGVzIGV4aXN0LgoqKlN0YXRlIGNoYW5nZXMqKjogYXBwZW5kcyBhIHRyYW5jaGUgYXQgaW5kZXggYDMsIDQsIC4uLmAsIHJlY29yZHMKaXRzIGRlYWRsaW5lIGFzIGBub3cgKyBjbGFpbV93aW5kb3dfc2Vjc2AsIHRyYW5zZmVycwpgYnBzICogdG90YWxfYW1vdW50IC8gMTBfMDAwYCBmcm9tIHRoZSBidXllciB0byB0aGUgY29udHJhY3QsIGFuZApsZWF2ZXMgYHN0YXR1c2AgdW5jaGFuZ2VkLiBSZXR1cm5zIHRoZSBuZXcgMS1iYXNlZCB0cmFuY2hlIGluZGV4LgoKIyBFcnJvcnMKCi0gW2BFcnJvcjo6Tm90SW5pdGlhbGl6ZWRgXSDigJQgYGluaXRpYWxpemVgIGhhcyBub3QgcnVuIHlldC4KLSBbYEVycm9yOjpJbnZhbGlkU3RhdGVgXSDigJQgc3RhdHVzIGlzIG5vdCBgTG9ja2VkYCB0aHJvdWdoIGBSZWFkeUZvckRlbGl2ZXJ5YC4KLSBbYEVycm9yOjpUcmFuY2hlQ2FwUmVhY2hlZGBdIOKAlCB0aGUgY29tbWl0AAAAC2FkZF90cmFuY2hlAAAAAAIAAAAAAAAAA2JwcwAAAAAEAAAAAAAAABFjbGFpbV93aW5kb3dfc2VjcwAAAAAAAAYAAAABAAAD6QAAAAQAAAfQAAAABUVycm9yAAAA",
        "AAAAAAAABABDbGFpbSBvbmUgbWVtYmVyJ3Mgc2hhcmUgb2YgdGhlIG1lbWJlciBwb29sIChSdW5nIDIpLgoKYHByb29mYCBpcyB0aGUgYm90dG9tLXVwIHNpYmxpbmcgcGF0aCBmb3IgdGhpcyBtZW1iZXIncyBsZWFmLiBUaGUKY29udHJhY3QgcmVidWlsZHMgdGhlIGxlYWYgZnJvbSB0aGUgYXJndW1lbnRzLCByZWNvbXB1dGVzIHRoZSByb290IGFuZApyZWZ1c2VzIGFueXRoaW5nIHRoYXQgZG9lcyBub3QgbWF0Y2ggdGhlIGNvbW1pdHRlZCBvbmUg4oCUIHNvIHRoZSBjbGFpbQppcyBjaGVja2FibGUgYnkgYW55b25lIGFnYWluc3QgdGhlIGNvb3BlcmF0aXZlJ3MgcHVibGlzaGVkIGxpc3QsIGFuZCBhCm1lbWJlciBjYW5ub3QgY2xhaW0gbW9yZSB0aGFuIHRoZSBzaGFyZSB0aGUgYnV5ZXIgYWdyZWVkIHRvLgoKVGhlIHBvb2wgaXMgZnVuZGVkIGJ5IGV2ZXJ5IGFkdmFuY2UgdGhlIGNvb3BlcmF0aXZlIGNsYWltcyBhcyB3ZWxsIGFzCmJ5IGBzZXR0bGVgICgjMzg0KS4gQmVmb3JlIHRoZSBjb21taXRtZW50IGVuZHMgYSBtZW1iZXIgbWF5IGNsYWltCnRoZWlyIHNoYXJlIG9mIHRoZSBhZHZhbmNlcyBmdW5kZWQgc28gZmFyLCBhbmQgY2xhaW0gYWdhaW4gbGF0ZXIgZm9yCndoYXQgaGFzIGJlZW4gYWRkZWQgc2luY2U7IGVhY2ggY2xhaW0gcGF5cyB0aGUgbWVtYmVyJ3Mgc2hhcmUgb2YKZXZlcnl0aGluZyBmdW5kZWQsIGxlc3Mgd2hhdCB0aGV5IGhhdmUgYWxyZWFkeSBiZWVuIHBhaWQuIE9uY2UgdGhlCmNvbW1pdG1lbnQgaGFzIGVuZGVkIChub3JtYWxseSBgU2V0dGxlZGApLCB0aGUgbmV4dCBjbGFpbSBpcyB0aGUKbWVtYmVyJ3MgbGFzdDogaXQgcGF5cyB0aGUgcmVzdCBhbmQgbWFya3MgdGhlbSBjbGFpbWVkLgoKQXV0aDogYHdhbGxldGAsIHRoZSBhZGRyZXNzIGluIHRoZSBsZWFmLiBBIGNvcnJlY3QgcHJvb2Ygc2lnbmVkIGJ5CmFueW9uZSBlbHNlIGlzIHJlZnVzZWQ6IHRoZSB3YWxsZXQgaXMgcGFydCBvZiB3aGF0IHRoZSByb290IGNvbW1pdHMgdG8uCgpSZXR1cm5zIHRoZSBhbW91bnQgdHJhbnNmZXJyAAAAC2NsYWltX3NoYXJlAAAAAAQAAAAAAAAAC21lbWJlcl9oYXNoAAAAA+4AAAAgAAAAAAAAAAlzaGFyZV9icHMAAAAAAAAEAAAAAAAAAAZ3YWxsZXQAAAAAABMAAAAAAAAABXByb29mAAAAAAAD6gAAA+4AAAAgAAAAAQAAA+kAAAALAAAH0AAAAAVFcnJvcgAAAA==",
        "AAAAAAAAAE5XaGV0aGVyIHRoaXMgbWVtYmVyIGhhcyBhbHJlYWR5IGNsYWltZWQuCgpObyBhdXRoIHJlcXVpcmVkIOKAlCByZWFkLW9ubHkgdmlldy4AAAAAAAtoYXNfY2xhaW1lZAAAAAABAAAAAAAAAAttZW1iZXJfaGFzaAAAAAPuAAAAIAAAAAEAAAAB",
        "AAAAAAAAARFSZWFkcyB0aGUgY3VycmVudCByYXRlIGZvciB0aGlzIGNvbW1pdG1lbnQncyBjb25maWd1cmVkIG9yYWNsZQphc3NldCwgZW5mb3JjaW5nIHRoZSBzdGFsZW5lc3MgYm91bmQuIEEgcHVyZSByZWFkIGFnYWluc3QKUmVmbGVjdG9yJ3Mgb3duIHN0b3JlZCBoaXN0b3J5LCBub3QgYSBzdGF0ZSB0cmFuc2l0aW9uIOKAlCBjYWxsYWJsZQppbiBhbnkgc3RhdHVzLCBpbmNsdWRpbmcgYWZ0ZXIgYFNldHRsZWRgLgoKTm8gYXV0aCByZXF1aXJlZCDigJQgcGVybWlzc2lvbmxlc3MgcmVhZC4AAAAAAAALb3JhY2xlX3JhdGUAAAAAAAAAAAEAAAPpAAAH0AAAAApPcmFjbGVSYXRlAAAAAAfQAAAABUVycm9yAAAA",
        "AAAAAAAABABQZXJtaXNzaW9ubGVzcyDigJQgUnVuZyAzJ3MgcHVzaCBjcmFuayAoIzM3OCwgYGRvY3MvdHJhbnNwYXJlbmN5LWxhZGRlci5tZGAKwqczKTogcGF5cyBhIHBhZ2Ugb2YgbWVtYmVycyB0aGVpciBzaGFyZXMgd2l0aG91dCB0aGVtIGhhdmluZyB0byBjbGFpbS4KCkVhY2ggZW50cnkgaXMgYSBsZWFmIG9mIHRoZSBhbGxvY2F0aW9uIHJvb3Qgd2l0aCBpdHMgcHJvb2Yg4oCUIHRoZSBzYW1lCnZhbHVlcyBgY2xhaW1fc2hhcmVgIHRha2VzIOKAlCBzbyB0aGUgY2FsbGVyIGNob29zZXMgd2hvIGlzIHBhaWQgbmV4dApidXQgbmV2ZXIgd2hlcmUgdG8gb3IgaG93IG11Y2g6IHRoZSBkZXN0aW5hdGlvbiBhbmQgdGhlIHNoYXJlIGFyZSB0aGUKb25lcyB0aGUgcm9vdCBjb21taXRzIHRvLiBBbiBlbnRyeSBpcyBwYWlkIHdoZW4gaXRzIHByb29mIGNoZWNrcywgdGhlCm1lbWJlciBoYXMgbm90IGJlZW4gcGFpZCB5ZXQsIGFuZCBlaXRoZXIKLSBpdHMgd2FsbGV0IGlzIHRoZSBvbmUgdGhlIG1lbWJlciBib3VuZCB3aXRoIGBiaW5kX21lbWJlcl93YWxsZXRgCihgU2hhcmVQdXNoZWRgKSwgb3IKLSBpdHMgd2FsbGV0IGlzIHRoZSBjb29wZXJhdGl2ZSdzIG93biBhZGRyZXNzIOKAlCB0aGUgY29vcGVyYXRpdmUKY29tbWl0dGVkIGl0c2VsZiBhcyB0aGUgd2FsbGV0IG9mIGEgbWVtYmVyIHdobyBoYXMgbm9uZSwgc28gdGhlIHNoYXJlCmZhbGxzIGJhY2sgdG8gaXQgKGBTaGFyZVRvQ29vcGVyYXRpdmVgKS4KCkFueSBvdGhlciBlbnRyeSBpcyBza2lwcGVkLCBub3QgZmFpbGVkLCBhbmQgc3RheXMgY2xhaW1hYmxlIHdpdGgKYGNsYWltX3NoYXJlYDogYSBwdXNoIHRoYXQgY2Fubm90IHJlYWNoIG9uZSBtZW1iZXIgbXVzdCBub3QgYmxvY2sgdGhlCnBhZ2UsIGFuZCBhIHRyYW5zZmVyIHRoYXQgZmFpbHMgKGEgbWlzc2luZyB0cnVzdGxpbmUpIGlzIHNraXBwZWQgdGhlCnNhbWUgd2F5LiBgU2V0dGxlZGAsIFJ1bmcgMyBhbmQgYW4gb3BlbiBjbGFpbSB3aW5kb3cgb25seTsgYXQgbW9zdApgTUFYX1BVU0hfU0hBUkVTAAAAC3B1c2hfc2hhcmVzAAAAAAEAAAAAAAAAB2VudHJpZXMAAAAD6gAAB9AAAAALTWVtYmVyU2hhcmUAAAAAAQAAA+kAAAAEAAAH0AAAAAVFcnJvcgAAAA==",
        "AAAAAAAAAY5XaGF0IHRoaXMgbWVtYmVyJ3Mgc2hhcmUgb2YgdGhlIGZ1bmRlZCBwb29sIGNvbWVzIHRvLCB3aXRob3V0IGNsYWltaW5nCml0IChgZG9jcy90cmFuc3BhcmVuY3ktbGFkZGVyLm1kYCDCpzcpLgoKUmV0dXJucyAwIHdoZW4gbm8gcG9vbCBpcyBmdW5kZWQuIE5vdGUgdGhpcyBpcyB0aGUgc2hhcmUgb2YgZXZlcnl0aGluZwpmdW5kZWQgc28gZmFyIChhZHZhbmNlcyBhbmQgc2V0dGxlbWVudCwgIzM4NCksIHNvIGl0IGRvZXMgbm90IGNoYW5nZQphcyBvdGhlcnMgY2xhaW07IGl0IGRvZXMgbm90IHN1YnRyYWN0IHdoYXQgdGhpcyBtZW1iZXIgaGFzIGFscmVhZHkKYmVlbiBwYWlkLiBgZ2V0X21lbWJlcl9lbnRpdGxlbWVudGAgZG9lcy4KCk5vIGF1dGggcmVxdWlyZWQg4oCUIHJlYWQtb25seSB2aWV3LgAAAAAAC3F1b3RlX3NoYXJlAAAAAAEAAAAAAAAACXNoYXJlX2JwcwAAAAAAAAQAAAABAAAD6QAAAAsAAAfQAAAABUVycm9yAAAA",
        "AAAAAAAAA8RDb3VudHMgdGhlIHJldmVhbGVkIHZvdGVzIGFuZCBhcHBsaWVzIHRoZSBwYW5lbCdzIHJ1bGluZyAoIzQ0MikuCgpDYWxsYWJsZSBhZnRlciBgcmV2ZWFsX2RlYWRsaW5lYCwgb3IgYXMgc29vbiBhcyB0aGUgY29tbWl0IHdpbmRvdyBpcwpvdmVyIGFuZCBldmVyeSBjb21taXR0ZWQgdm90ZSBpcyByZXZlYWxlZC4gQW4gb3V0Y29tZSB3aW5zIHdpdGggYXQKbGVhc3QgYHRocmVzaG9sZGAgbWF0Y2hpbmcgdm90ZXMgYW5kIHN0cmljdGx5IG1vcmUgdGhhbiBhbnkgb3RoZXIuCldpdGhvdXQgYSB3aW5uZXIgbm90aGluZyBjaGFuZ2VzOiB0aGUgdGltZW91dAooW2BTZWxmOjpleHBpcmVfZGlzcHV0ZV93aW5kb3dgXSkgZW5kcyB0aGUgZGlzcHV0ZSBhcyBpZiB0aGVyZSB3ZXJlIG5vCnBhbmVsLiBXaXRoIG9uZSwgdGhlIHRpbWVvdXQgaXMgcmVmdXNlZCB1bnRpbCB0aGlzIGNhbGwgaGFzIHJ1bi4KCioqQXV0aCoqOiBwZXJtaXNzaW9ubGVzcyDigJQgbm8gYXV0aCByZXF1aXJlZDogdGhlIHJlc3VsdCBpcyBmaXhlZCBieSB0aGUKcmV2ZWFsZWQgdm90ZXMsIHdob2V2ZXIgc3VibWl0cyBpdC4KCiMgRXJyb3JzCgotIFtgRXJyb3I6Ok5vdEluaXRpYWxpemVkYF0g4oCUIGBpbml0aWFsaXplYCBoYXMgbm90IHJ1biB5ZXQuCi0gW2BFcnJvcjo6SW52YWxpZFN0YXRlYF0g4oCUIGNvbW1pdG1lbnQgaXMgbm90IGluIGBEaXNwdXRlZGAuCi0gW2BFcnJvcjo6QXJiaXRlck5vdENvbmZpZ3VyZWRgXSDigJQgbm8gcGFuZWwgaXMgY29uZmlndXJlZC4KLSBbYEVycm9yOjpQYW5lbFZvdGluZ09wZW5gXSDigJQgYSB2b3RlIGNhbiBzdGlsbCBiZSBjYXN0IG9yIHJldmVhbGVkLgotIFtgRXJyb3I6OlBhbmVsTm9SdWxpbmdgXSDigJQgbm8gb3V0Y29tZSB3b24sIG9yIHRoZSB3aW5uaW5nCmBTZXR0bGVBc0F0dGVzdGVkYCBjYW5ub3QgYmUgYXBwbGllZCBiZWNhdXNlIGBzZXR0bGVgIHdvdWxkIGJlIHJlZnVzZWQuAAAAC3RhbGx5X3BhbmVsAAAAAAAAAAABAAAD6QAAAAIAAAfQAAAABUVycm9yAAAA",
        "AAAAAAAAA6hBbmNob3JzIGFuIGFkZGl0aW9uYWwgMzItYnl0ZSBldmlkZW5jZSBkaWdlc3Qgb24gY2hhaW4gd2hpbGUgdGhlCmNvbW1pdG1lbnQgaXMgaW4gYFN0YXR1czo6RGlzcHV0ZWRgICgjNDQ1KS4KCk9ubHkgdGhlIDMyLWJ5dGUgaGFzaCAoZS5nLiBTSEEtMjU2IG9mIGFuIG9mZi1jaGFpbiBldmlkZW5jZSBidW5kbGUpIGlzCnJlY29yZGVkIG9uIGNoYWluOyByYXcgZG9jdW1lbnRzIHN0YXkgb2ZmLWNoYWluIHNvIFBJSSByZW1haW5zIGVyYXNhYmxlCnVuZGVyIE5EUEEuIFRvdGFsIGFuY2hvcmVkIGRpZ2VzdHMgYWNyb3NzIHRoZSBjb21taXRtZW50IGFyZSBjYXBwZWQgYXQKYE1BWF9ESVNQVVRFX0VWSURFTkNFYC4KCioqQXV0aCoqOiBhbnkgb25lIG5hbWVkIHBhcnR5IChgY2FsbGVyLnJlcXVpcmVfYXV0aCgpYDsgYGNhbGxlcmAgbXVzdAplcXVhbCBgYnV5ZXJgLCBgY29vcGVyYXRpdmVgLCBvciBgd2FyZWhvdXNlX29wZXJhdG9yYCkuCioqUHJlY29uZGl0aW9uKio6IGNvbW1pdG1lbnQgbXVzdCBiZSBpbiBgRGlzcHV0ZWRgLCBgY2FsbGVyYCBtdXN0IGJlIGEKbmFtZWQgcGFydHksIGFuZCBmZXdlciB0aGFuIGBNQVhfRElTUFVURV9FVklERU5DRWAgZGlnZXN0cyBhbmNob3JlZC4KCiMgRXJyb3JzCgotIFtgRXJyb3I6Ok5vdEluaXRpYWxpemVkYF0g4oCUIGBpbml0aWFsaXplYCBoYXMgbm90IHJ1biB5ZXQuCi0gW2BFcnJvcjo6SW52YWxpZFN0YXRlYF0g4oCUIGNvbW1pdG1lbnQgaXMgbm90IGluIGBEaXNwdXRlZGAuCi0gW2BFcnJvcjo6Tm90QVBhcnR5YF0g4oCUIGBjYWxsZXJgIGlzIG5vdCB0aGUgYnV5ZXIsIGNvb3BlcmF0aXZlLCBvciB3YXJlaG91c2Ugb3BlcmF0b3IuCi0gW2BFcnJvcjo6RXZpZGVuY2VDYXBSZWFjaGVkYF0g4oCUIGBNQVhfRElTUFVURV9FVklERU5DRWAgZGlnZXN0cyBoYXZlIGFscmVhZHkgYmVlbiBhbmNob3JlZC4AAAAMYWRkX2V2aWRlbmNlAAAAAgAAAAAAAAAGY2FsbGVyAAAAAAATAAAAAAAAAA1ldmlkZW5jZV9oYXNoAAAAAAAD7gAAACAAAAABAAAD6QAAAAIAAAfQAAAABUVycm9yAAAA",
        "AAAAAAAABABJc3N1ZXMgYSBiaW5kaW5nIGFyYml0ZXIgcnVsaW5nIG9uIGFuIGFjdGl2ZSBkaXNwdXRlIG9uY2UgdGhlCm5lZ290aWF0aW9uIHdpbmRvdyBoYXMgc3RyaWN0bHkgcGFzc2VkIChgbm93ID4gZXNjYWxhdGlvbl9kZWFkbGluZWApCigjNDQ0LCAjNDQ5KS4KCkVuZm9yY2VzIHRoZSBwZXItcmVhc29uIGFsbG93ZWQgb3V0Y29tZSBtYXRyaXgKKFtgRGlzcHV0ZVJlYXNvbjo6YWxsb3dzX291dGNvbWVgXSkgYW5kIGNvbnNlcnZlcyBlc2Nyb3dlZCBmdW5kcyBzdHJpY3RseQp3aXRoaW4gdGhlIG5hbWVkIHBhcnRpZXMgKGBidXllcmAgYW5kIGBjb29wZXJhdGl2ZWApOgotIGBSZXN1bWVgOiByZXN0b3JlcyBgZGlzcHV0ZV9wcmVfc3RhdHVzYCwgdHJhbnNmZXJzIDAgdG9rZW5zLgotIGBDYW5jZWxBbmRSZWZ1bmRgOiB0cmFuc2l0aW9ucyB0byBgQ2FuY2VsbGVkYCwgcmVmdW5kcyBmdWxsIGVzY3JvdwpiYWxhbmNlIHRvIGBidXllcmAuCi0gYEZvcmZlaXRUb0J1eWVyYDogdHJhbnNpdGlvbnMgdG8gYEZvcmZlaXRlZGAsIHJlZnVuZHMgZnVsbCBlc2Nyb3cKYmFsYW5jZSB0byBgYnV5ZXJgLgotIGBEZWZhdWx0VG9Db29wZXJhdGl2ZWA6IHRyYW5zaXRpb25zIHRvIGBEZWZhdWx0ZWRgLCBzd2VlcHMgZnVsbCBlc2Nyb3cKYmFsYW5jZSB0byBgY29vcGVyYXRpdmVgLgotIGBTcGxpdEZ1bmRzYDogdHJhbnNpdGlvbnMgdG8gYFNldHRsZWRgLCB0cmFuc2ZlcnMgYGNvb3BfYnBzIC8gMTBfMDAwYApvZiB0aGUgY3VycmVudCBlc2Nyb3cgYmFsYW5jZSB0byBgY29vcGVyYXRpdmVgIGFuZCB0aGUgcmVtYWluZGVyIHRvCmBidXllcmAgKGBjb29wX2Ftb3VudCArIGJ1eWVyX2Ftb3VudCA9PSBiYWxhbmNlYCkuCi0gYFNldHRsZUFzQXR0ZXN0ZWRgOiB0cmFuc2l0aW9ucyB0byBgU2V0dGxlZGAsIHBheWluZyBleGFjdGx5IHdoYXQKYHNldHRsZWAgd291bGQgcGF5IG9uIHRoZSBvcGVyYXRvcidzIGF0dGVzdGF0aW9uICgjNDQxKS4KClRoZSBlc2Nyb3cgYmFsYW5jZSBpcyB0aGUgZGVhbCdzIHByaW5jaXBhbCBvbmx5AAAADGFyYml0ZXJfcnVsZQAAAAIAAAAAAAAAB291dGNvbWUAAAAH0AAAAA1SdWxpbmdPdXRjb21lAAAAAAAAAAAAAAhjb29wX2JwcwAAAAQAAAABAAAD6QAAAAIAAAfQAAAABUVycm9yAAAA",
        "AAAAAAAAA7FEcmFmdCAtPiBDYW5jZWxsZWQuIFBlcm1pc3Npb25sZXNzIGV4cGlyeSBwYXRoIHRoYXQgY2xvc2VzIGFuIHVubG9ja2VkCmBEcmFmdGAgY29tbWl0bWVudCBzdHJpY3RseSBhZnRlciBgZHJhZnRfZGVhZGxpbmVgICgjNDU0KS4KCk5vIGF1dGggcmVxdWlyZWQg4oCUIHBlcm1pc3Npb25sZXNzOiBubyBmdW5kcyB3ZXJlIGV2ZXIgZXNjcm93ZWQgaW4KYERyYWZ0YCwgYW5kIHRoZSBvdXRjb21lIGRlcGVuZHMgc29sZWx5IG9uIHdoZXRoZXIgYGRyYWZ0X2RlYWRsaW5lYCBoYXMKc3RyaWN0bHkgcGFzc2VkIChgbm93ID4gZHJhZnRfZGVhZGxpbmVgKS4gQXQgYG5vdyA9PSBkcmFmdF9kZWFkbGluZWAsCnRoaXMgcmVmdXNlcyB3aXRoIGBEcmFmdE5vdEV4cGlyZWRgIHdoaWxlIGBsb2NrYCByZW1haW5zIGxlZ2FsLgoKSWYgdGhlIGNvb3BlcmF0aXZlIHByZXZpb3VzbHkgcmVjb3JkZWQgYSBwcmUtbG9jayBhbGxvY2F0aW9uIGxlZGdlciB2aWEKYHNldF9hbGxvY2F0aW9uYCwgdGhpcyByZW1vdmVzIGBEYXRhS2V5OjpBbGxvY2F0aW9uYCBmcm9tIHBlcnNpc3RlbnQKc3RvcmFnZSBzbyBubyBhYmFuZG9uZWQgYWxsb2NhdGlvbiByZXNlcnZhdGlvbiBsaW5nZXJzIG9uLWNoYWluLgpFbWl0cyBgU3RhdHVzQ2hhbmdlZGAgKGBEcmFmdCAtPiBDYW5jZWxsZWRgKSBhbmQgYERyYWZ0RXhwaXJlZGAuCgojIEVycm9ycwoKLSBbYEVycm9yOjpOb3RJbml0aWFsaXplZGBdIOKAlCBgaW5pdGlhbGl6ZWAgaGFzIG5vdCBydW4geWV0LgotIFtgRXJyb3I6OkludmFsaWRTdGF0ZWBdIOKAlCBjb21taXRtZW50IGlzIG5vdCBpbiBgRHJhZnRgLgotIFtgRXJyb3I6OkRyYWZ0RXhwaXJ5Tm90U2V0YF0g4oCUIGluaXRpYWxpemVkIHdpdGggYGRyYWZ0X2V4cGlyeV9zZWNzID09IDBgLgotIFtgRXJyb3I6OkRyYWZ0Tm90RXhwaXJlZGBdIOKAlCBgbm93IDw9IGRyYWZ0X2RlYWRsaW5lYC4AAAAAAAAMZXhwaXJlX2RyYWZ0AAAAAAAAAAEAAAPpAAAAAgAAB9AAAAAFRXJyb3IAAAA=",
        "AAAAAAAABABEaXNwdXRlIGZsYWdnaW5nIChQUkQncyBtdXN0LWhhdmUgImRpc3B1dGUgZmxhZ2dpbmcgd2l0aCBkZWZpbmVkCmVzY2FsYXRpb24iKS4gQW55ICoqb25lKiogb2YgdGhlIHRocmVlIG5hbWVkIHBhcnRpZXMg4oCUIGBmbGFnZ2VyYAptdXN0IGVxdWFsIGBidXllcmAsIGBjb29wZXJhdGl2ZWAsIG9yIGB3YXJlaG91c2Vfb3BlcmF0b3JgIOKAlCBjYW4KZnJlZXplIHRoZSBjb21taXRtZW50IGJ5IG1vdmluZyBpdCB0byBgU3RhdHVzOjpEaXNwdXRlZGAsIHdoaWNoCmJsb2NrcyBldmVyeSBvdGhlciBzdGF0ZS1jaGFuZ2luZyBjYWxsIGJ5IGNvbnN0cnVjdGlvbjogZXZlcnkgb25lCm9mIHRoZW0gbWF0Y2hlcyBhIHNwZWNpZmljIHJlcXVpcmVkIHN0YXR1cyAob3Igc2V0IG9mIHN0YXR1c2VzKQphbmQgYERpc3B1dGVkYCBpcyBuZXZlciBhbW9uZyB0aGVtLgoKVGhpcyBjb250cmFjdCBzdGlsbCBkb2Vzbid0IGFyYml0cmF0ZSAqd2hhdCogdGhlIGRpc3B1dGUgaXMgYWJvdXQK4oCUIHNlZSB0aGUgbW9kdWxlIGRvYydzIGV4cGxhbmF0aW9uIG9mIHdoeSB0aGF0J3MgYSBkZWxpYmVyYXRlCm5vbi1nb2FsLCBub3QgYW4gb3ZlcnNpZ2h0LiBXaGF0IHRoaXMgYnV5cyBpcyB0aGUgImZsYWdnaW5nIiBoYWxmCm9ubHk6IGEgdW5pbGF0ZXJhbCBwYXVzZSwgc28gYSBjb250ZXN0ZWQgc2l0dWF0aW9uIGRvZXNuJ3QgbGV0CnNvbWUgb3RoZXIgZGVhZGxpbmUtdHJpZ2dlcmVkIGZ1bmN0aW9uIChlLmcuIGBzZXR0bGVgLApgZXhwaXJlX3JlbWFpbmRlcl93aW5kb3dgKSBydW4gdG8gYSBjb25jbHVzaW9uIHdoaWxlIGl0J3MgYmVpbmcKc29ydGVkIG91dCBvZmYtY2hhaW4uIFJlYWNoYWJsZSBmcm9tIGFueSBzdGF0ZSB3aXRoIGZ1bmRzIGFscmVhZHkKYXQgc3Rha2Ugb3IgYSBjbGFpbSBvdXRzdGFuZGluZyAoYExvY2tlZGAgdGhyb3VnaCBgRGVsaXZlcmVkYCkg4oCUCm5vdCBgRHJhZnRgIChub3RoaW5nIGVzY3Jvd2VkIHlldCB0byBmcmVlemUpIGFuZCBub3QgYW55IHRlcm1pbmFsCnN0YXR1cyBvciBgRGlzcHV0AAAADGZsYWdfZGlzcHV0ZQAAAAMAAAAAAAAAB2ZsYWdnZXIAAAAAEwAAAAAAAAALcmVhc29uX2NvZGUAAAAD6AAAAAQAAAAAAAAADWV2aWRlbmNlX2hhc2gAAAAAAAPoAAAD7gAAACAAAAABAAAD6QAAAAIAAAfQAAAABUVycm9yAAAA",
        "AAAAAAAAAKFUaGUgY29tbWl0bWVudCdzIGltbXV0YWJsZSBtZXRhZGF0YSAoY3JvcCwgcmVnaW9uLCBzZWFzb24sIGFncmVlbWVudApoYXNoKSwgc2V0IGF0IGBpbml0aWFsaXplYCAoIzQ1NikuCgpObyBhdXRoIHJlcXVpcmVkIOKAlCByZWFkLW9ubHkgdmlldywgY2FsbGFibGUgYnkgYW55b25lLgAAAAAAAAxnZXRfbWV0YWRhdGEAAAAAAAAAAQAAA+kAAAfQAAAADkNvbW1pdG1lbnRNZXRhAAAAAAfQAAAABUVycm9yAAAA",
        "AAAAAAAAAF9UaGUgY29tbWl0bWVudCdzIHBlZyBob2xkLCBpZiBgY2hlY2tfcGVnYCBldmVyIG9wZW5lZCBvbmUuIE5vIGF1dGgKcmVxdWlyZWQg4oCUIHJlYWQtb25seSB2aWV3LgAAAAAMZ2V0X3BlZ19ob2xkAAAAAAAAAAEAAAPpAAAD6AAAB9AAAAAHUGVnSG9sZAAAAAfQAAAABUVycm9yAAAA",
        "AAAAAAAAAmxDb29wZXJhdGl2ZSBjbGFpbXMgYW55IGFkdmFuY2UgdHJhbmNoZSBieSBpdHMgMS1iYXNlZCBpbmRleDogMSBhbmQgMgphcmUgdGhlIGZpeGVkIHRyYW5jaGVzLCAzKyBhcmUgY29uc2VudGVkIHRyYW5jaGVzIGFkZGVkIGJ5CmBhZGRfdHJhbmNoZWAuIFJlcXVpcmVzIGNvb3BlcmF0aXZlIGF1dGguIFRoZSBkZWFkbGluZSBib3VuZGFyeSBpcwppbmNsdXNpdmUgZm9yIGV2ZXJ5IHRyYW5jaGUuCgojIEVycm9ycwoKLSBbYEVycm9yOjpOb3RJbml0aWFsaXplZGBdIOKAlCBgaW5pdGlhbGl6ZWAgaGFzIG5vdCBydW4geWV0LgotIFtgRXJyb3I6OkludmFsaWRUcmFuY2hlYF0g4oCUIG5vIHRyYW5jaGUgZXhpc3RzIGF0IGB0cmFuY2hlYC4KLSBbYEVycm9yOjpOb3RZZXRPcGVuZWRgXSDigJQgYSBmaXhlZCB0cmFuY2hlIGhhcyBub3QgYmVlbiByZWxlYXNlZCB5ZXQuCi0gW2BFcnJvcjo6QWxyZWFkeUNsYWltZWRgXSDigJQgdGhpcyB0cmFuY2hlIHdhcyBhbHJlYWR5IGNsYWltZWQuCi0gW2BFcnJvcjo6QWxyZWFkeUV4cGlyZWRgXSDigJQgdGhpcyB0cmFuY2hlIHdhcyBhbHJlYWR5IHJlY2xhaW1lZC4KLSBbYEVycm9yOjpDbGFpbVdpbmRvd1Bhc3NlZGBdIOKAlCBgbm93ID4gZGVhZGxpbmVgLgAAAA1jbGFpbV9hZHZhbmNlAAAAAAAAAQAAAAAAAAAHdHJhbmNoZQAAAAAEAAAAAQAAA+kAAAACAAAH0AAAAAVFcnJvcgAAAA==",
        "AAAAAAAAAS9SZWFkLW9ubHkgRlggaGVhbHRoIHZpZXcgKCM0MjQpOiByZXBvcnRzIHRoZSBsaXZlIG9yYWNsZSByYXRlJ3MKZnJlc2huZXNzLCBkaXZlcmdlbmNlIGZyb20gdGhlIGRlbGl2ZXJ5LWF0dGVzdGVkIHBlZywgYW5kIHdoZXRoZXIgdGhlCnJhdGUgc2l0cyBpbnNpZGUgdGhlIGNvbGxhci4gWmVybyBzaWRlIGVmZmVjdHMg4oCUIG5vIHN0b3JhZ2Ugd3JpdGVzLApubyBldmVudHMsIG5vIHBhbmljcyBvbiBtaXNzaW5nIG9yIGZhdWx0aW5nIG9yYWNsZSBkYXRhLgoKTm8gYXV0aCByZXF1aXJlZCDigJQgcGVybWlzc2lvbmxlc3MgcmVhZC4AAAAADWdldF9meF9oZWFsdGgAAAAAAAAAAAAAAQAAA+kAAAfQAAAACEZ4SGVhbHRoAAAH0AAAAAVFcnJvcgAAAA==",
        "AAAAAAAABABCdXllciBlc2Nyb3dzIGB0b3RhbF9hbW91bnQgLSBkZXBvc2l0YCDigJQgdGhlIHNlY29uZCBoYWxmIG9mCnR3by1waGFzZSBmdW5kaW5nLiBNdXN0IGhhcHBlbiB3aXRoaW4gdGhlIHdpbmRvdwpgcmVhZHlfZm9yX2RlbGl2ZXJ5YCBvcGVuZWQsIG9yIGl0J3MgYSBkZWZhdWx0IChzZWUKYGV4cGlyZV9yZW1haW5kZXJfd2luZG93YCkuIFJlcXVpcmVzIGJ1eWVyIGF1dGgg4oCUIHRoaXMgaXMgbmV3Cm1vbmV5IHRoZSBidXllciBzcGVjaWZpY2FsbHkgb3dlcy4KClRoZSB3aW5kb3cncyBlbmQgaXMgKippbmNsdXNpdmUgb2YgYHJlbWFpbmRlcl9kZWFkbGluZWAgaXRzZWxmKio6CmBub3cgPiByZW1haW5kZXJfZGVhZGxpbmVgIGlzIHRoZSBvbmx5IHJlamVjdGlvbiwgc28gYSBwYXltZW50CmxhbmRpbmcgaW4gdGhlIGRlYWRsaW5lIHNlY29uZCBzdGlsbCBjb3VudHMuCmBleHBpcmVfcmVtYWluZGVyX3dpbmRvd2AgbmVlZHMgc3RyaWN0bHkgbW9yZSB0aGFuIHRoZSBkZWFkbGluZSwKd2hpY2ggaXMgd2hhdCBrZWVwcyB0aGUgYm91bmRhcnkgZnJvbSBiZWluZyBhbWJpZ3VvdXMg4oCUIHRoZSB0d28KY2FsbHMgYXJlIG5ldmVyIGJvdGggbGVnYWwgYXQgdGhlIHNhbWUgdGltZXN0YW1wLgoKKipBIHplcm8gcmVtYWluZGVyIGlzIGFscmVhZHkgZnVuZGVkICgjMjc1KSoqOiB3aGVuCmBhZHZhbmNlMV9icHMgKyBhZHZhbmNlMl9icHMgPT0gMTBfMDAwYCwgYGxvY2tgIGhhcyBlc2Nyb3dlZCB0aGUKd2hvbGUgYHRvdGFsX2Ftb3VudGAsIGByZWFkeV9mb3JfZGVsaXZlcnlgIG1hcmtlZCB0aGUgcmVtYWluZGVyCmZ1bmRlZCBvbiB0aGUgYnV5ZXIncyBiZWhhbGYsIGFuZCB0aGlzIGNhbGwgcmVmdXNlcyB3aXRoCmBSZW1haW5kZXJBbHJlYWR5RnVuZGVkYCBpbnN0ZWFkIG9mIHRyYW5zZmVycmluZyB6ZXJvIHRva2Vucy4gVGhlCmRlYWwgY2FuIGdvIHN0cmFpZ2h0IHRvIGBjb25maXJtX2RlbGl2ZXJ5YCDigJQgbm8gbm8tb3AgY2FsbCBpcwpyZXF1aXJlZCwgYW5kIG5vbmUgY2FuIGJlIGhlbGQgYWdhaW5zAAAADmZ1bmRfcmVtYWluZGVyAAAAAAAAAAAAAQAAA+kAAAACAAAH0AAAAAVFcnJvcgAAAA==",
        "AAAAAAAAAHZUaGUgcmVjb3JkZWQgYWxsb2NhdGlvbiBsZWRnZXIsIGlmIGBzZXRfYWxsb2NhdGlvbmAgaGFzIHJ1bi4KCk5vIGF1dGggcmVxdWlyZWQg4oCUIHJlYWQtb25seSB2aWV3LCBjYWxsYWJsZSBieSBhbnlvbmUuAAAAAAAOZ2V0X2FsbG9jYXRpb24AAAAAAAAAAAABAAAD6QAAA+oAAAfQAAAAEEFsbG9jYXRpb25NZW1iZXIAAAfQAAAABUVycm9yAAAA",
        "AAAAAAAAAUJObyBhdXRoIHJlcXVpcmVkIOKAlCByZWFkLW9ubHkgdmlldywgcmV0dXJucyB0aGUgZnVsbCBjb21taXRtZW50IHN0YXRlLgoKS2VwdCBmb3IgYmFja3dhcmQgY29tcGF0aWJpbGl0eTogZXhpc3RpbmcgY2xpZW50cyByZWFkIHRoaXMgc3RvcmFnZQpzdHJ1Y3QgZGlyZWN0bHksIGFuZCBpdCByZW1haW5zIHRoZSBjYW5vbmljYWwgb24tY2hhaW4gcmVjb3JkLiBOZXcKY2xpZW50cyBzaG91bGQgcHJlZmVyIFtgU2VsZjo6Z2V0X2NvbW1pdG1lbnRfdmlld2BdLCB3aG9zZSBzaGFwZSBpcwp2ZXJzaW9uZWQgaW5kZXBlbmRlbnRseSBvZiB0aGUgc3RvcmFnZSBsYXlvdXQuAAAAAAAOZ2V0X2NvbW1pdG1lbnQAAAAAAAAAAAABAAAD6QAAB9AAAAAKQ29tbWl0bWVudAAAAAAH0AAAAAVFcnJvcgAAAA==",
        "AAAAAAAAAFhUaGUgcmVjZWl2YWJsZSBhc3NpZ25tZW50IG9uIHJlY29yZCwgaWYgYW55ICgjNDMyKS4gTm8gYXV0aCByZXF1aXJlZArigJQgcmVhZC1vbmx5IHZpZXcuAAAADmdldF9yZWNlaXZhYmxlAAAAAAAAAAAAAQAAA+kAAAPoAAAH0AAAABRSZWNlaXZhYmxlQXNzaWdubWVudAAAB9AAAAAFRXJyb3IAAAA=",
        "AAAAAAAABABCdXllci1wb3NpdGlvbiBhc3NpZ25hYmlsaXR5IChQUkQgwqc0LjgpOiB0cmFuc2ZlcnMgYGJ1eWVyYCB0bwpgbmV3X2J1eWVyYC4gRGVsaWJlcmF0ZWx5ICoqbm90KiogYSBtYXJrZXQg4oCUIHRoZXJlJ3Mgbm8gb3JkZXIgYm9vaywKbm8gbGlzdGluZywgbm8gb24tY2hhaW4gcHJpY2UgZGlzY292ZXJ5IGhlcmUsIGp1c3QgYSBub3ZhdGlvbiBvZgp3aG8gaG9sZHMgdGhlIHBvc2l0aW9uLiBObyBmdW5kcyBtb3ZlOyB0aGlzIG9ubHkgZXZlciByZXdyaXRlcyB3aG8KYGJ1eWVyYCByZWZlcnMgdG8gZm9yIGV2ZXJ5IGZ1dHVyZSBgcmVjbGFpbV8qYC9gY2FuY2VsYC8KYGZ1bmRfcmVtYWluZGVyYCBhdXRoIGNoZWNrLgoKUmVxdWlyZXMgKip0aHJlZSoqIHNpZ25hdHVyZXMgaW4gdGhlIHNhbWUgY2FsbCwgbm90IHR3bzogdGhlCmN1cnJlbnQgYnV5ZXIncyAodGhleSdyZSBnaXZpbmcgdXAgdGhlIHBvc2l0aW9uKSwgdGhlCmNvb3BlcmF0aXZlJ3MgKFBSRCdzIGV4cGxpY2l0ICJ3aXRoIGNvb3BlcmF0aXZlIGNvbnNlbnQiKSwgYW5kIHRoZQpuZXcgYnV5ZXIncy4gVGhhdCB0aGlyZCBvbmUgaXNuJ3QgbmFtZWQgaW4gdGhlIFBSRCBsaW5lIHRoaXMKaW1wbGVtZW50cywgYnV0IGxlYXZpbmcgaXQgb3V0IHdvdWxkIGxldCB0aGUgY3VycmVudCBidXllciBhbmQKY29vcGVyYXRpdmUgc2FkZGxlIGEgdGhpcmQgcGFydHkgd2l0aCBhIHBvc2l0aW9uIOKAlCBpbmNsdWRpbmcgaXRzCm9ibGlnYXRpb25zIOKAlCB3aXRob3V0IHRoYXQgcGFydHkgZXZlciBhZ3JlZWluZyB0byB0YWtlIGl0IG9uLiBUd28KY29uc2VudHMgd2hlcmUgdGhlIFBSRCBhc2tlZCBmb3IgdHdvIHdvdWxkIGJlIHRoZSBzbWFsbGVyIGNoYW5nZTsKdGhyZWUgaXMgdGhlIHNhZmVyIG9uZSwgYW5kIHNhZmV0eSB3aW5zIGhlcmUuCgpSZWFjaGFibGUgZnJvbSB0aGUgc2FtZSBzdGF0ZXMgYXMgYGNhbmNlbGAgKGBEcmFmdGAgdGhyb3VnaApgUmVhZHlGb3JEZWxpdmVyeWApIGFuZCBmb3IgdGhlIHNhbWUgcmVhc29uOiBwYXN0IGBEZWxpdmVyAAAADnJlYXNzaWduX2J1eWVyAAAAAAABAAAAAAAAAAluZXdfYnV5ZXIAAAAAAAATAAAAAQAAA+kAAAACAAAH0AAAAAVFcnJvcgAAAA==",
        "AAAAAAAABABDb29wZXJhdGl2ZS1hdXRob3JlZCByZWNvcmQgb2YgbWVtYmVyIGZhcm1lcnMnIGVudGl0bGVtZW50IHNoYXJlcwrigJQgUFJEJ3MgIm1lbWJlciBhbGxvY2F0aW9uIGxlZGdlciBjYXB0dXJlIGF0IGxvY2staW4uIiAqKlJlY29yZC0Kb25seSBpbiB2MSoqOiBgc2V0dGxlYCBzdGlsbCBwYXlzIHRoZSBjb29wZXJhdGl2ZSB3YWxsZXQgYSBsdW1wCnN1bTsgdGhpcyBkb2Vzbid0IHByby1yYXRlIGFuIG9uLWNoYWluIHBheW91dCBhY3Jvc3MgbWVtYmVycy4gVGhhdAptYXRjaGVzIFBSRCDCpzQuOSdzIG93biBzdGF0ZWQgdjEgZGVmYXVsdCAoVHJhbnNwYXJlbmN5IExhZGRlcgpSdW5nIDEg4oCUICJQYXltZW50IHNldHRsZXMgdG8gdGhlIGNvb3BlcmF0aXZlIHdhbGxldC4gRWFjaAptZW1iZXIncyBlbnRpdGxlbWVudCBpcyBvbiBjaGFpbiBhbmQgcmVhZGFibGU7IG1lbWJlcnMgcmVjZWl2ZSBhbgpTTVMgc3RhdGluZyB0aGVpciBzaGFyZSIpIOKAlCBub3QgYW4gb3BlbiBxdWVzdGlvbiB0aGlzIGNvbnRyYWN0CmRlZmVycmVkLCBidXQgdGhlIGRvY3VtZW50ZWQgZGVmYXVsdC4gUHJvLXJhdGVkIG9uLWNoYWluIHBheW91dAooUnVuZyAyKykgd291bGQgbmVlZCByZWFsIGRlc2lnbiB3b3JrIChOIHRva2VuIHRyYW5zZmVycyBpbnN0ZWFkCm9mIG9uZSwgcm91bmRpbmctcmVtYWluZGVyIGhhbmRsaW5nKSBhbmQgaXNuJ3QgYnVpbHQuCgpPbmUtdGltZSBhbmQgaW1tdXRhYmxlIG9uY2Ugc2V0IOKAlCBubyBhbWVuZCBmdW5jdGlvbiBleGlzdHMuCmBtZW1iZXJzYCBtdXN0IGJlIG5vbi1lbXB0eSwgbWF5IGhvbGQgYXQgbW9zdApgTUFYX0FMTE9DQVRJT05fTUVNQkVSU2AgZW50cmllcywgYW5kIHRoZSBzaGFyZXMgbXVzdCBzdW0gdG8gYXQKbW9zdCAxMF8wMDAgYnBzLgpEZWxpYmVyYXRlbHkgKipub3QqKiByZXF1aXJlZCBiZWZvcmUgYGxvY2tgOiBhIHNvbG8tZmFybWVyCmNvbW1pdG1lbnQgd2l0aCBubyBjb29wZXJhdGl2ZSBwb29saW5nIHNob3VsZG4ndCBiZSBmb3JjZWQgdGhyb3VnaAphIGxlZGdlAAAADnNldF9hbGxvY2F0aW9uAAAAAAABAAAAAAAAAAdtZW1iZXJzAAAAA+oAAAfQAAAAEEFsbG9jYXRpb25NZW1iZXIAAAABAAAD6QAAAAIAAAfQAAAABUVycm9yAAAA",
        "AAAAAAAAAzBUcmFuc2ZlcnMgdGhlIGJ1eWVyIHBvc2l0aW9uIHRvIGFuIGFkZHJlc3MgdGhlIGNvb3BlcmF0aXZlIGFwcHJvdmVkCmJlZm9yZWhhbmQgKCM0MzQpLiBTYW1lIGVmZmVjdCwgc3RhdHVzZXMgYW5kIFtgQnV5ZXJSZWFzc2lnbmVkYF0gZXZlbnQKYXMgYHJlYXNzaWduX2J1eWVyYDsgdGhlIG9ubHkgZGlmZmVyZW5jZSBpcyB0aGF0IHRoZSByZWNvcmRlZCBhcHByb3ZhbApzdGFuZHMgaW4gZm9yIHRoZSBjb29wZXJhdGl2ZSdzIGxpdmUgc2lnbmF0dXJlLiBUaGlzIGlzIHRoZSBjYWxsIHRoZQpwb3NpdGlvbiB0b2tlbiBpbiBgY29udHJhY3RzL3Bvc2l0aW9uYCBtYWtlcyBvbiBldmVyeSB0cmFuc2Zlci4KCioqQXV0aCoqOiBjdXJyZW50IGJ1eWVyIGFuZCBgbmV3X2J1eWVyYCwgZGVkdXBsaWNhdGVkLgoqKlByZWNvbmRpdGlvbioqOiBgRHJhZnRgIHRocm91Z2ggYFJlYWR5Rm9yRGVsaXZlcnlgLgoqKlN0YXRlIGNoYW5nZXMqKjogcmV3cml0ZXMgYENvbW1pdG1lbnQ6OmJ1eWVyYC4gTm8gZnVuZHMgbW92ZS4KCiMgRXJyb3JzCgotIFtgRXJyb3I6Ok5vdEluaXRpYWxpemVkYF0g4oCUIGBpbml0aWFsaXplYCBoYXMgbm90IHJ1biB5ZXQuCi0gW2BFcnJvcjo6SW52YWxpZFN0YXRlYF0g4oCUIHRoZSBwb3NpdGlvbiBjYW4gbm8gbG9uZ2VyIG1vdmUuCi0gW2BFcnJvcjo6QnV5ZXJOb3RBcHByb3ZlZGBdIOKAlCB0aGUgY29vcGVyYXRpdmUgaGFzIG5vdCBhcHByb3ZlZCBgbmV3X2J1eWVyYC4KLSBbYEVycm9yOjpJbnZhbGlkQXJiaXRlckNvbmZpZ2BdIOKAlCBgbmV3X2J1eWVyYCBpcyBhbiBhcmJpdGVyIG9mIHRoaXMgY29tbWl0bWVudC4AAAAOdHJhbnNmZXJfYnV5ZXIAAAAAAAEAAAAAAAAACW5ld19idXllcgAAAAAAABMAAAABAAAD6QAAAAIAAAfQAAAABUVycm9yAAAA",
        "AAAAAAAAA4VDb29wZXJhdGl2ZSBjbGFpbXMgdHJhbmNoZSAxLCBpZiB3aXRoaW4gdGhlIHdpbmRvdy4gUmVxdWlyZXMKY29vcGVyYXRpdmUgYXV0aC4KCkJvdW5kYXJ5ICgjMTExKTogIndpdGhpbiIgaXMgaW5jbHVzaXZlIG9mIHRoZSBkZWFkbGluZSBpbnN0YW50IOKAlApgY2xhaW1fdHJhbmNoZWAgcmVqZWN0cyBvbmx5IHdoZW4gYHRpbWVzdGFtcCA+IGFkdmFuY2UxX2RlYWRsaW5lYCwgc28KYGFkdmFuY2UxX2RlYWRsaW5lYCBpdHNlbGYgaXMgc3RpbGwgY2xhaW1hYmxlLCBhbmQgaXQgaXMgdGhlIGxhc3QKaW5zdGFudCB0aGF0IGlzLiBQaW5uZWQgYnkgYHRlc3RzL2RlYWRsaW5lX2JvdW5kYXJ5LnJzYC4KCioqV2hhdCBpdCBjaGFuZ2VzKio6IHNldHMgYENvbW1pdG1lbnQ6OmFkdmFuY2UxX2NsYWltZWQgPSB0cnVlYCwKdHJhbnNmZXJzIGBhZHZhbmNlMV9icHMgKiB0b3RhbF9hbW91bnQgLyAxMF8wMDBgIGZyb20gZXNjcm93IHRvCnRoZSBjb29wZXJhdGl2ZS4gU3RhdHVzIGRvZXMgbm90IGNoYW5nZS4KCiMgRXJyb3JzCgotIGBOb3RJbml0aWFsaXplZGAg4oCUIGBpbml0aWFsaXplYCBoYXMgbm90IHJ1biB5ZXQuCi0gYE5vdFlldE9wZW5lZGAg4oCUIGByZWxlYXNlX2FkdmFuY2VfMWAgaGFzIG5vdCBiZWVuIGNhbGxlZDsgdGhlCndpbmRvdyBoYXMgbmV2ZXIgb3BlbmVkIChgYWR2YW5jZTFfZGVhZGxpbmUgPT0gMGApLgotIGBBbHJlYWR5Q2xhaW1lZGAg4oCUIHRyYW5jaGUgMSBoYXMgYWxyZWFkeSBiZWVuIGNsYWltZWQuCi0gYEFscmVhZHlFeHBpcmVkYCDigJQgdHJhbmNoZSAxIGhhcyBhbHJlYWR5IGJlZW4gcmVjbGFpbWVkIGJ5IHRoZSBidXllci4KLSBgQ2xhaW1XaW5kb3dQYXNzZWRgIOKAlCBgbm93ID4gYWR2YW5jZTFfZGVhZGxpbmVgOyB0aGUgd2luZG93IGhhcyBjbG9zZWQuAAAAAAAAD2NsYWltX2FkdmFuY2VfMQAAAAAAAAAAAQAAA+kAAAACAAAH0AAAAAVFcnJvcgAAAA==",
        "AAAAAAAAAq1Db29wZXJhdGl2ZSBjbGFpbXMgdHJhbmNoZSAyLCBpZiB3aXRoaW4gdGhlIHdpbmRvdy4gUmVxdWlyZXMKY29vcGVyYXRpdmUgYXV0aCDigJQgc2FtZSBtZWNoYW5pY3MgYXMgYGNsYWltX2FkdmFuY2VfMWAsIGluY2x1ZGluZyBpdHMKaW5jbHVzaXZlIGBhZHZhbmNlMl9kZWFkbGluZWAgYm91bmRhcnkgKCMxMTEpLgoKKipXaGF0IGl0IGNoYW5nZXMqKjogc2V0cyBgQ29tbWl0bWVudDo6YWR2YW5jZTJfY2xhaW1lZCA9IHRydWVgLAp0cmFuc2ZlcnMgYGFkdmFuY2UyX2JwcyAqIHRvdGFsX2Ftb3VudCAvIDEwXzAwMGAgZnJvbSBlc2Nyb3cgdG8gdGhlCmNvb3BlcmF0aXZlLiBTdGF0dXMgZG9lcyBub3QgY2hhbmdlLgoKIyBFcnJvcnMKCi0gYE5vdEluaXRpYWxpemVkYCDigJQgYGluaXRpYWxpemVgIGhhcyBub3QgcnVuIHlldC4KLSBgTm90WWV0T3BlbmVkYCDigJQgYHJlbGVhc2VfYWR2YW5jZV8yYCBoYXMgbm90IGJlZW4gY2FsbGVkLgotIGBBbHJlYWR5Q2xhaW1lZGAg4oCUIHRyYW5jaGUgMiBoYXMgYWxyZWFkeSBiZWVuIGNsYWltZWQuCi0gYEFscmVhZHlFeHBpcmVkYCDigJQgdHJhbmNoZSAyIGhhcyBhbHJlYWR5IGJlZW4gcmVjbGFpbWVkIGJ5IHRoZSBidXllci4KLSBgQ2xhaW1XaW5kb3dQYXNzZWRgIOKAlCBgbm93ID4gYWR2YW5jZTJfZGVhZGxpbmVgOyB0aGUgd2luZG93IGhhcyBjbG9zZWQuAAAAAAAAD2NsYWltX2FkdmFuY2VfMgAAAAAAAAAAAQAAA+kAAAACAAAH0AAAAAVFcnJvcgAAAA==",
        "AAAAAAAAAPVGaXhlcyB0aGUgb3B0aW9uYWwgeWllbGQgc3RyYXRlZ3kgZm9yIHRoZSBpZGxlIGRlcG9zaXQgKCM0MjkpLCB0aGUKeWllbGQgZGlzdHJpYnV0aW9uIHBvbGljeSAoIzQzMCkgYW5kIHRoZSBwb29sLWluc29sdmVuY3kgbG9zcy1iZWFyZXIKcnVsZSAoIzQzMSkuIFJlcXVpcmVzIGJvdGggdGhlIGJ1eWVyJ3MgYW5kIHRoZSBjb29wZXJhdGl2ZSdzIGF1dGgKKHR3by1wYXJ0eSBjb25zZW50KSwgaW4gYERyYWZ0YCBvbmx5LCBvbmNlLgAAAAAAAA9jb25maWd1cmVfeWllbGQAAAAAAQAAAAAAAAAGY29uZmlnAAAAAAfQAAAAC1lpZWxkQ29uZmlnAAAAAAEAAAPpAAAAAgAAB9AAAAAFRXJyb3IAAAA=",
        "AAAAAAAAAF5UaGUgY2xhaW1hYmxlIG1lbWJlciBwb29sLCBpZiBzZXR0bGVtZW50IGhhcyBmdW5kZWQgb25lLgoKTm8gYXV0aCByZXF1aXJlZCDigJQgcmVhZC1vbmx5IHZpZXcuAAAAAAAPZ2V0X21lbWJlcl9wb29sAAAAAAAAAAABAAAD6QAAA+gAAAfQAAAACk1lbWJlclBvb2wAAAAAB9AAAAAFRXJyb3IAAAA=",
        "AAAAAAAAALFSZXR1cm5zIHRoZSBhY3RpdmUgZGlzcHV0ZSdzIHBhbmVsIHdpbmRvd3MgYW5kIGJhbGxvdHMsIG9yIGBOb25lYCB3aGVuCm5vdCBgRGlzcHV0ZWRgIG9yIG5vIHBhbmVsIGlzIGNvbmZpZ3VyZWQgKCM0NDIpLgoKTm8gYXV0aCByZXF1aXJlZCDigJQgcmVhZC1vbmx5IHZpZXcsIGNhbGxhYmxlIGJ5IGFueW9uZS4AAAAAAAAPZ2V0X3BhbmVsX3N0YXRlAAAAAAAAAAABAAAD6QAAA+gAAAfQAAAAClBhbmVsU3RhdGUAAAAAB9AAAAAFRXJyb3IAAAA=",
        "AAAAAAAAAKVUaGUgeWllbGQgYWNjb3VudGluZzogcHJpbmNpcGFsIGluIHRoZSBwb29sLCB1bmRpc3RyaWJ1dGVkIHlpZWxkLCB0aGUKcGVuZGluZy13aXRoZHJhd2FsIHF1ZXVlLCBhbmQgcnVubmluZyB0b3RhbHMgKCM0MjksICM0MzEpLiBObyBhdXRoCnJlcXVpcmVkIOKAlCByZWFkLW9ubHkgdmlldy4AAAAAAAAPZ2V0X3lpZWxkX3N0YXRlAAAAAAAAAAABAAAD6QAAB9AAAAAKWWllbGRTdGF0ZQAAAAAH0AAAAAVFcnJvcgAAAA==",
        "AAAAAAAAAnxBZHZhbmNlMVJlbGVhc2VkIC0+IENoZWNrcG9pbnRQYXNzZWQuIFJlcXVpcmVzIHRoZSB3YXJlaG91c2UKb3BlcmF0b3IncyBhdHRlc3RhdGlvbiDigJQgdGhpcyBpcyBhIGp1ZGdtZW50IGNhbGwsIG5vdCBhIG1lY2hhbmljYWwKc3RhdGUgYWR2YW5jZSwgc28gdW5saWtlIG9wZW5pbmcgYW4gYWR2YW5jZSB0cmFuY2hlIGl0ICppcyoKYXV0aC1nYXRlZC4gSW5kZXBlbmRlbnQgb2Ygd2hldGhlciB0cmFuY2hlIDEgaGFzIGFjdHVhbGx5IGJlZW4KY2xhaW1lZCB5ZXQg4oCUIGNyb3AgcHJvZ3Jlc3MgZG9lc24ndCB3YWl0IG9uIHBhcGVyd29yay4KCioqQXV0aCoqOiB3YXJlaG91c2Ugb3BlcmF0b3IgKGB3YXJlaG91c2Vfb3BlcmF0b3IucmVxdWlyZV9hdXRoKClgKS4KKipQcmVjb25kaXRpb24qKjogY29tbWl0bWVudCBtdXN0IGJlIGluIGBBZHZhbmNlMVJlbGVhc2VkYC4KKipTdGF0ZSBjaGFuZ2VzKio6IHRyYW5zaXRpb25zIHRvIGBDaGVja3BvaW50UGFzc2VkYC4KCiMgRXJyb3JzCgotIFtgRXJyb3I6Ok5vdEluaXRpYWxpemVkYF0g4oCUIGBpbml0aWFsaXplYCBoYXMgbm90IHJ1biB5ZXQuCi0gW2BFcnJvcjo6SW52YWxpZFN0YXRlYF0g4oCUIGNvbW1pdG1lbnQgaXMgbm90IGluIGBBZHZhbmNlMVJlbGVhc2VkYC4AAAAPbWFya19jaGVja3BvaW50AAAAAAAAAAABAAAD6QAAAAIAAAfQAAAABUVycm9yAAAA",
        "AAAAAAAAAlFCdXllciByZWNsYWltcyBhbnkgYWR2YW5jZSB0cmFuY2hlIGJ5IGl0cyAxLWJhc2VkIGluZGV4IGFmdGVyIGl0cwpjbGFpbSB3aW5kb3cgaGFzIHBhc3NlZCB1bmNsYWltZWQuIFJlcXVpcmVzIGJ1eWVyIGF1dGguIFRoZSBib3VuZGFyeQppcyBleGNsdXNpdmU6IHJlY2xhaW0gc3RhcnRzIHN0cmljdGx5IGFmdGVyIHRoZSBkZWFkbGluZS4KCiMgRXJyb3JzCgotIFtgRXJyb3I6Ok5vdEluaXRpYWxpemVkYF0g4oCUIGBpbml0aWFsaXplYCBoYXMgbm90IHJ1biB5ZXQuCi0gW2BFcnJvcjo6SW52YWxpZFRyYW5jaGVgXSDigJQgbm8gdHJhbmNoZSBleGlzdHMgYXQgYHRyYW5jaGVgLgotIFtgRXJyb3I6Ok5vdFlldE9wZW5lZGBdIOKAlCBhIGZpeGVkIHRyYW5jaGUgaGFzIG5vdCBiZWVuIHJlbGVhc2VkIHlldC4KLSBbYEVycm9yOjpBbHJlYWR5Q2xhaW1lZGBdIOKAlCB0aGlzIHRyYW5jaGUgd2FzIGFscmVhZHkgY2xhaW1lZC4KLSBbYEVycm9yOjpBbHJlYWR5RXhwaXJlZGBdIOKAlCB0aGlzIHRyYW5jaGUgd2FzIGFscmVhZHkgcmVjbGFpbWVkLgotIFtgRXJyb3I6OkNsYWltV2luZG93Tm90UGFzc2VkYF0g4oCUIGBub3cgPD0gZGVhZGxpbmVgLgAAAAAAAA9yZWNsYWltX2FkdmFuY2UAAAAAAQAAAAAAAAAHdHJhbmNoZQAAAAAEAAAAAQAAA+kAAAACAAAH0AAAAAVFcnJvcgAAAA==",
        "AAAAAAAAA6JSZWxlYXNlIGEgcGFnZSBvZiB0aGlzIGNvbW1pdG1lbnQncyBtZW1iZXJzIGZyb20gdGhlIHJlZ2lzdHJ5IG9uY2UgdGhlCmNvbW1pdG1lbnQgaGFzIHJlYWNoZWQgYSB0ZXJtaW5hbCBzdGF0dXMgKCMzOTEpLgoKUGVybWlzc2lvbmxlc3M6IGEgZmluaXNoZWQgY29tbWl0bWVudCBoYXMgbm8gaW50ZXJlc3QgbGVmdCB0byBwcm90ZWN0LAphbmQgdGhlIGVudHJpZXMgYXJlIHB1cmUgc3RvcmFnZSByZW50IG9uY2UgaXQgY2FuIG5ldmVyIGNvdW50IGEgbWVtYmVyCmFnYWluLiBQYWdlZCBiZWNhdXNlIGFuIGFsbG9jYXRpb24gbWF5IGhvbGQgdXAgdG8KYE1BWF9BTExPQ0FUSU9OX01FTUJFUlNgIG1lbWJlcnMgYW5kIGVhY2ggcmVsZWFzZSBpcyBhIGxlZGdlciB3cml0ZSDigJQKcmVsZWFzaW5nIGFsbCBvZiB0aGVtIGluc2lkZSBgc2V0dGxlYCB3b3VsZCBwdXQgc2V0dGxlbWVudCBvbmUKYWxsb2NhdGlvbi1zaXplIGNoYW5nZSBhd2F5IGZyb20gZXhjZWVkaW5nIHRoZSBwZXItdHJhbnNhY3Rpb24gd3JpdGUKbGltaXQsIGZvciBib29ra2VlcGluZyB0aGF0IGRvZXMgbm90IGFmZmVjdCBzZXR0bGVtZW50IGF0IGFsbC4KClJldHVybnMgaG93IG1hbnkgZW50cmllcyB0aGlzIHBhZ2UgYWN0dWFsbHkgcmVtb3ZlZC4gUmUtcnVubmluZyBhIHBhZ2UKaXMgaGFybWxlc3MgYW5kIHJldHVybnMgMCwgc28gYSBjcmFuayBuZWVkcyBubyBjdXJzb3Igb2YgaXRzIG93bi4KCk5vdGUgdGhhdCBhIG1pc3NlZCByZWxlYXNlIGlzIG5vdCBhIHN0dWNrIG1lbWJlcjogdGhlIHJlZ2lzdHJ5IHRyZWF0cyBhCnNsb3QgaGVsZCBieSBhIHRlcm1pbmFsIGNvbW1pdG1lbnQgYXMgZnJlZSBhbmQgbGV0cyB0aGUgbmV4dApjb21taXRtZW50IHRha2UgaXQgb3Zlci4gVGhpcyByZWNsYWltcyBzdG9yYWdlOyBpdCBkb2VzIG5vdCBndWFyZApjb3JyZWN0bmVzcy4AAAAAAA9yZWxlYXNlX21lbWJlcnMAAAAAAgAAAAAAAAAGb2Zmc2V0AAAAAAAEAAAAAAAAAAVsaW1pdAAAAAAAAAQAAAABAAAD6QAAAAQAAAfQAAAABUVycm9yAAAA",
        "AAAAAAAABABSZXNvbHZlcyBhIGRpc3B1dGUgYnkgdW5hbmltb3VzIGNvbnNlbnQg4oCUICoqYWxsIHRocmVlKiogbmFtZWQKcGFydGllcycgYXV0aCwgbm90IGEgbWFqb3JpdHkgb3IgYW55IHNpbmdsZSBvbmUsIHNpbmNlIHJlc3VtaW5nCmlzIHRoZSBtaXJyb3Igb2YgYGZsYWdfZGlzcHV0ZWAncyB1bmlsYXRlcmFsIGZyZWV6ZSBhbmQgc2hvdWxkbid0Cml0c2VsZiBiZSB1bmlsYXRlcmFsLiBSZXN0b3JlcyBgc3RhdHVzYCB0byBleGFjdGx5IHdoYXRldmVyIGl0CndhcyB0aGUgbW9tZW50IGBmbGFnX2Rpc3B1dGVgIHJhbi4gSWYgYXJiaXRyYXRpb24gd2FzIGluaXRpYXRlZCBvcgphY2NlcHRlZCBiZWZvcmUgdGhpcyBlYXJseSBzZXR0bGVtZW50LCBlc2Nyb3dlZCBhcmJpdHJhdGlvbiBmZWVzIGFyZQpyZWZ1bmRlZCB0byB0aGUgcGFydGllcyB3aG8gcGFpZCB0aGVtIGFuZCBhbnkgcG9zdGVkIGFyYml0ZXIgYm9uZCBpcwpyZXR1cm5lZCB0byB0aGUgYXJiaXRlciAoIzQ0NikuCgoqKkRlYWRsaW5lLWZyZWUgb24gcHVycG9zZSoqOiB1bmxpa2UgYGV4cGlyZV9kaXNwdXRlX3dpbmRvd2AsIHRoaXMKY2FycmllcyBubyBgZGlzcHV0ZV9kZWFkbGluZWAgY2hlY2sgYXQgYWxsLCBzbyBpdCBzdGF5cyBjYWxsYWJsZSBpbgp0aGUgZGVhZGxpbmUgc2Vjb25kIGl0c2VsZiBhbmQgYWZ0ZXIgaXQuIFVuYW5pbW91cyBjb25zZW50IGlzIHRoZQpvbmx5IGdhdGUg4oCUIHRoZSB0aW1lb3V0IGV4aXN0cyB0byBicmVhayBhIGRlYWRsb2NrLCBuZXZlciB0byB0YWtlCnRoZSBkZWNpc2lvbiBhd2F5IGZyb20gdGhyZWUgcGFydGllcyB3aG8gaGF2ZSBhbHJlYWR5IGFncmVlZC4KCioqQXV0aCoqOiBhbGwgdGhyZWUgbmFtZWQgcGFydGllcyAoYGJ1eWVyYCwgYGNvb3BlcmF0aXZlYCwgYHdhcmVob3VzZV9vcGVyYXRvcmApLApkZWR1cGxpY2F0ZWQg4oCUIGEgc2luZ2xlIGFkZHJlc3MgaG9sZGluZyBtdWx0aXBsZSByb2xlcyBvbmx5IHNpZ25zIG9uY2UuCioqUHJlY29uZGl0aW9uKio6IGNvbW1pdG1lbnQgbXVzdCBiZSBpbiBgAAAAD3Jlc29sdmVfZGlzcHV0ZQAAAAAAAAAAAQAAA+kAAAACAAAH0AAAAAVFcnJvcgAAAA==",
        "AAAAAAAABABSZWFkeUZvckRlbGl2ZXJ5IC0+IERlbGl2ZXJlZC4gV2FyZWhvdXNlLW9wZXJhdG9yLWF0dGVzdGVkLCBzYW1lCnJlYXNvbmluZyBhcyBgbWFya19jaGVja3BvaW50YC4gUmVxdWlyZXMgdGhlIHJlbWFpbmRlciB0byBhbHJlYWR5CmJlIGZ1bmRlZCDigJQgZGVsaXZlcnkgc2hvdWxkbid0IGJlIGNvbmZpcm1hYmxlIHdoaWxlIHRoZSBidXllcgpzdGlsbCBvd2VzIG1vbmV5IG9uIHRoZSBkZWFsLgoKQXBwbGllcyB0aGUgUFJEIMKnNyBzaG9ydGZhbGwvZ3JhZGUgYWRqdXN0bWVudCBzY2hlZHVsZTogYGRlbGl2ZXJlZF9xdWFudGl0eWAKaXMgY29tcGFyZWQgYWdhaW5zdCBgY29udHJhY3RlZF9xdWFudGl0eWAgKHByb3BvcnRpb25hbCwgY2FwcGVkIGF0CjEwMCUg4oCUIG92ZXItZGVsaXZlcnkgaXNuJ3QgcGFpZCBleHRyYSBpbiB2MSwgbWF0Y2hpbmcgImV4Y2VzcwpvdGhlcndpc2UgcmVsZWFzZWQgdG8gY29vcGVyYXRpdmUiIG9mZi1jaGFpbiksIGBncmFkZV9pbmRleGAgc2VsZWN0cwphbiBlbnRyeSBmcm9tIHRoZSBwcmUtYWdyZWVkIGBncmFkZV9wcmljZV9icHNgIHRhYmxlLCBhbmQgdGhlIHR3bwptdWx0aXBseSB0b2dldGhlciBpbnRvIGBzZXR0bGVtZW50X2Jwc2AsIHdoaWNoIGBzZXR0bGVgIHBheXMgb3V0CmFnYWluc3QuIFRoZSB3YXJlaG91c2Ugb3BlcmF0b3IncyBhdHRlc3RhdGlvbiBpcyBhdXRob3JpdGF0aXZlIGhlcmUK4oCUIGEgZ3JhZGUgb3IgcXVhbnRpdHkgZGlzcHV0ZSBpcyB0aGUgb3BlcmF0b3IncyBvd24gYXBwZWFscwpwcm9jZXNzLCBub3QgYSBIYXJ2ZXN0TG9jayBkaXNwdXRlIChQUkQncyBlZGdlLWNhc2UgdGFibGUpLgoKKipTdG9yYWdlIGFjY2VzcyBwYXR0ZXJuKio6ClJlYWRzIHRoZSBgQ29tbWl0bWVudGAgc3RydWN0IGV4YWN0bHkgb25jZSBmcm9tIGluc3RhbmNlIHN0b3JhZ2UgdXBvbgplbnRyeSB2aWEgYFNlbGY6OmxvYWRgLiBBbGwgdmFsaWRhdGlvbiBjaGVja3MsIHNob3J0ZmFsbCBzY2FsaW5nLCBhbmQKYHNldHRsZW1lbnRfYnBzYCBtdWx0aXBsaWVyIGNhAAAAEGNvbmZpcm1fZGVsaXZlcnkAAAACAAAAAAAAABJkZWxpdmVyZWRfcXVhbnRpdHkAAAAAAAQAAAAAAAAAC2dyYWRlX2luZGV4AAAAAAQAAAABAAAD6QAAAAIAAAfQAAAABUVycm9yAAAA",
        "AAAAAAAABABNYXJrcyBhbiBhY3RpdmUgZGlzcHV0ZSBhcyBlc2NhbGF0ZWQgdG8gdGhlIGNvbmZpZ3VyZWQgYXJiaXRlciBvbmNlIHRoZQpuZWdvdGlhdGlvbiB3aW5kb3cgaGFzIHN0cmljdGx5IHBhc3NlZCAoYG5vdyA+IGVzY2FsYXRpb25fZGVhZGxpbmVgKQphbmQgZW1pdHMgW2BEaXNwdXRlRXNjYWxhdGVkYF0gKCM0NDQpLgoKQm91bmRhcnkgcnVsZTogYXQgYG5vdyA9PSBlc2NhbGF0aW9uX2RlYWRsaW5lYCB0aGUgbmVnb3RpYXRpb24gd2luZG93CmlzIHN0aWxsIG9wZW4gYW5kIHRoaXMgY2FsbCByZWZ1c2VzIHdpdGgKW2BFcnJvcjo6TmVnb3RpYXRpb25XaW5kb3dOb3RQYXNzZWRgXTsgZXNjYWxhdGlvbiBvcGVucyBzdHJpY3RseSBhZnRlcgppdCAoYGVzY2FsYXRpb25fZGVhZGxpbmUgKyAxYCkuIFVuYW5pbW91cyBwYXJ0eSByZXNvbHV0aW9uIHZpYQpbYFNlbGY6OnJlc29sdmVfZGlzcHV0ZWBdIHJlbWFpbnMgYWxsb3dlZCBldmVuIGFmdGVyIGVzY2FsYXRpb24uCgoqKkF1dGgqKjogcGVybWlzc2lvbmxlc3Mg4oCUIG5vIGF1dGggcmVxdWlyZWQ6IGVzY2FsYXRpb24gaXMgYSBtZWNoYW5pY2FsCmNsb2NrIHRyYW5zaXRpb24gdGhhdCBtb3ZlcyBubyBmdW5kcyBhbmQgY2hhbmdlcyBubyBwYXJ0eSByaWdodHMgYmV5b25kCnJlY29yZGluZyB0aGF0IHRoZSBuZWdvdGlhdGlvbiB3aW5kb3cgbGFwc2VkLgoKIyBFcnJvcnMKCi0gW2BFcnJvcjo6Tm90SW5pdGlhbGl6ZWRgXSDigJQgYGluaXRpYWxpemVgIGhhcyBub3QgcnVuIHlldC4KLSBbYEVycm9yOjpJbnZhbGlkU3RhdGVgXSDigJQgY29tbWl0bWVudCBpcyBub3QgaW4gYERpc3B1dGVkYC4KLSBbYEVycm9yOjpBcmJpdGVyTm90Q29uZmlndXJlZGBdIOKAlCBubyBhcmJpdGVyIGVzY2FsYXRpb24gY29uZmlnIGlzIHNldC4KLSBbYEVycm9yOjpOZWdvdGlhdGlvbldpbmRvd05vdFBhc3NlZGBdIOKAlCBgbm93IDw9IGVzY2FsYXRpb25fZGVhZGxpbmVgLgotIFtgRXJyb3I6OkRpc3B1dGVBbHJlYWR5RXNjYWxhdGVkYF0g4oCUIGVzY2FsYXRpb24gd2FzAAAAEGVzY2FsYXRlX2Rpc3B1dGUAAAAAAAAAAQAAA+kAAAACAAAH0AAAAAVFcnJvcgAAAA==",
        "AAAAAAAABABGdW5kcyBgcGF5ZXJgJ3MgYWdyZWVkIHNoYXJlIG9mIHRoZSBhcmJpdGVyIGZlZSB3aGlsZSBgRGlzcHV0ZWRgICgjNDQ2KS4KCkJ1eWVyJ3Mgc2hhcmUgaXMgYGZsb29yKGZlZV9hbW91bnQgKiBidXllcl9mZWVfYnBzIC8gMTBfMDAwKWAgYW5kCmNvb3BlcmF0aXZlJ3Mgc2hhcmUgaXMgYGZlZV9hbW91bnQgLSBidXllcl9zaGFyZWAsIHNvIHRoZSB0d28gc2hhcmVzCnN1bSB0byBgZmVlX2Ftb3VudGAgd2l0aCB6ZXJvIHJvdW5kaW5nIGR1c3QuIElmIG9uZSBwYXJ0eSdzIHNoYXJlIGlzIDAsCmZ1bmRpbmcgdGhlIG5vbi16ZXJvIHNoYXJlIHNhdGlzZmllcyB0aGUgZnVsbCBmZWUgaW1tZWRpYXRlbHk7IGlmIGJvdGgKc2hhcmVzIGFyZSAwLCBlaXRoZXIgcGFydHkgY2FsbGluZyB0aGlzIG9wZW5zIHRoZSBjYXNlIGZvciBhcmJpdGVyCmFjY2VwdGFuY2UuIE9uY2UgYm90aCBzaGFyZXMgYXJlIGZ1bmRlZCwgYHBoYXNlYCB0cmFuc2l0aW9ucyB0bwpgQXJiaXRyYXRpb25QaGFzZTo6RmVlRnVuZGVkYC4KCioqQXV0aCoqOiBgcGF5ZXIucmVxdWlyZV9hdXRoKClgIChgcGF5ZXJgIG11c3QgYmUgYGJ1eWVyYCBvciBgY29vcGVyYXRpdmVgKS4KKipQcmVjb25kaXRpb24qKjogY29tbWl0bWVudCBtdXN0IGJlIGluIGBEaXNwdXRlZGAsIGBBcmJpdGVyQ29uZmlnYCBzZXQsCmBwYXllcmAgaXMgYGJ1eWVyYCBvciBgY29vcGVyYXRpdmVgLCBhbmQgYHBheWVyYCdzIHNoYXJlIGlzIG5vdCBhbHJlYWR5IGZ1bmRlZC4KCiMgRXJyb3JzCgotIFtgRXJyb3I6Ok5vdEluaXRpYWxpemVkYF0g4oCUIGBpbml0aWFsaXplYCBoYXMgbm90IHJ1biB5ZXQuCi0gW2BFcnJvcjo6SW52YWxpZFN0YXRlYF0g4oCUIGNvbW1pdG1lbnQgaXMgbm90IGluIGBEaXNwdXRlZGAuCi0gW2BFcnJvcjo6QXJiaXRlck5vdENvbmZpZ3VyZWRgXSDigJQgbm8gYEFyYml0ZXJDb25maWdgIHdhcyBzZXQuCi0gW2BFcnJvcjo6Tm90QVBhcnR5YF0g4oCUIGBwYXllcmAgaXMgbmVpdGhlciBgYnV5ZXJgIG5vciBgY29vcGVyYXRpdmVgLgotIFtgAAAAEGZ1bmRfYXJiaXRlcl9mZWUAAAABAAAAAAAAAAVwYXllcgAAAAAAABMAAAABAAAD6QAAAAIAAAfQAAAABUVycm9yAAAA",
        "AAAAAAAAAi9CdXllciBmdW5kcyB0aGUgZmxvb3ItcHJpY2UgdG9wLXVwIG93ZWQgYmVmb3JlIGBzZXR0bGVgIGNhbiBydW4gKCM0NTEpLgoKUmVxdWlyZXMgYnV5ZXIgYXV0aCAoYGMuYnV5ZXIucmVxdWlyZV9hdXRoKClgKS4gRGVhZGxpbmUtaW5jbHVzaXZlCihgbm93IDw9IGZsb29yX3RvcHVwX2RlYWRsaW5lYCksIG1hdGNoaW5nIGBmdW5kX3JlbWFpbmRlcmAgYW5kCmBmdW5kX2Z4X3Nob3J0ZmFsbGAuCgojIEVycm9ycwoKLSBbYEVycm9yOjpOb3RJbml0aWFsaXplZGBdIOKAlCBgaW5pdGlhbGl6ZWAgaGFzIG5vdCBydW4geWV0LgotIFtgRXJyb3I6OkludmFsaWRTdGF0ZWBdIOKAlCBjb21taXRtZW50IGlzIG5vdCBpbiBgRGVsaXZlcmVkYC4KLSBbYEVycm9yOjpOb0Zsb29yVG9wdXBgXSDigJQgbm8gZmxvb3IgdG9wLXVwIGlzIG93ZWQuCi0gW2BFcnJvcjo6Rmxvb3JUb3B1cEFscmVhZHlGdW5kZWRgXSDigJQgZmxvb3IgdG9wLXVwIHdhcyBhbHJlYWR5IGZ1bmRlZC4KLSBbYEVycm9yOjpGbG9vclRvcHVwV2luZG93UGFzc2VkYF0g4oCUIGBub3cgPiBmbG9vcl90b3B1cF9kZWFkbGluZWAuAAAAABBmdW5kX2Zsb29yX3RvcHVwAAAAAAAAAAEAAAPpAAAAAgAAB9AAAAAFRXJyb3IAAAA=",
        "AAAAAAAAAGVUaGUgZGVwZWcgY2lyY3VpdCBicmVha2VyLCBpZiBgY29uZmlndXJlX2RlcGVnX2JyZWFrZXJgIHNldCBvbmUuIE5vCmF1dGggcmVxdWlyZWQg4oCUIHJlYWQtb25seSB2aWV3LgAAAAAAABBnZXRfZGVwZWdfY29uZmlnAAAAAAAAAAEAAAPpAAAD6AAAB9AAAAALRGVwZWdDb25maWcAAAAH0AAAAAVFcnJvcgAAAA==",
        "AAAAAAAAAG5SZXR1cm5zIHRoZSBjb25maWd1cmVkIGFyYml0ZXIgcGFuZWwsIGlmIGFueSAoIzQ0MikuCgpObyBhdXRoIHJlcXVpcmVkIOKAlCByZWFkLW9ubHkgdmlldywgY2FsbGFibGUgYnkgYW55b25lLgAAAAAAEGdldF9wYW5lbF9jb25maWcAAAAAAAAAAQAAA+kAAAPoAAAH0AAAAAtQYW5lbENvbmZpZwAAAAfQAAAABUVycm9yAAAA",
        "AAAAAAAAAIZSZXR1cm5zIHRoZSB1bndpbmQgc2NoZWR1bGUgcmVjb3JkZWQgYnkgYGNhbmNlbF93aXRoX3Vud2luZGAsIGlmIGFueQooIzQ1MikuCgpObyBhdXRoIHJlcXVpcmVkIOKAlCByZWFkLW9ubHkgdmlldywgY2FsbGFibGUgYnkgYW55b25lLgAAAAAAEGdldF91bndpbmRfdGVybXMAAAAAAAAAAQAAA+kAAAPoAAAH0AAAAAtVbndpbmRUZXJtcwAAAAfQAAAABUVycm9yAAAA",
        "AAAAAAAAAFZUaGUgeWllbGQgc3RyYXRlZ3ksIGlmIGBjb25maWd1cmVfeWllbGRgIHNldCBvbmUuIE5vIGF1dGggcmVxdWlyZWQg4oCUCnJlYWQtb25seSB2aWV3LgAAAAAAEGdldF95aWVsZF9jb25maWcAAAAAAAAAAQAAA+kAAAPoAAAH0AAAAAtZaWVsZENvbmZpZwAAAAfQAAAABUVycm9yAAAA",
        "AAAAAAAAAVhSZXRyaWVzIGV2ZXJ5IHBheW91dCBxdWV1ZWQgYmVjYXVzZSB0aGUgbGVuZGluZyBwb29sIGNvdWxkIG5vdCByZXR1cm4KZnVuZHMgaW4gdGltZSAoIzQzMSkuIFBlcm1pc3Npb25sZXNzIOKAlCBubyBhdXRoIHJlcXVpcmVkOiBpdCBvbmx5IGV2ZXIKcGF5cyBwYXJ0aWVzIHdoYXQgd2FzIGFscmVhZHkgcmVjb3JkZWQgYXMgb3dlZCB0byB0aGVtLCBzbyBhbnlvbmUgKGEKa2VlcGVyLCB0aGUgQVBJLCB0aGUgcGF5ZWUpIG1heSBwdXNoIGl0IHRocm91Z2guIE5vIHN0YXR1cyBnYXRlOgpwZW5kaW5nIHBheW91dHMgc3RheSBjb2xsZWN0YWJsZSBpbiBldmVyeSBzdGF0dXMsIHRlcm1pbmFsIGluY2x1ZGVkLgAAABByZXRyeV93aXRoZHJhd2FsAAAAAAAAAAEAAAPpAAAAAgAAB9AAAAAFRXJyb3IAAAA=",
        "AAAAAAAAATxBc3NpZ25zIHRoZSBjb29wZXJhdGl2ZSdzIHRlcm1pbmFsIHBheW91dCB0byBgbGVuZGVyYCAoIzQzMikg4oCUCnJlY2VpdmFibGUgZmluYW5jaW5nLCBtaXJyb3JpbmcgYHJlYXNzaWduX2J1eWVyYCdzIGNvbnNlbnQgc2hhcGUuClJlcXVpcmVzIGJvdGggdGhlIGNvb3BlcmF0aXZlJ3MgYW5kIHRoZSBsZW5kZXIncyBhdXRoOyB0aGUgYnV5ZXIgaXMgbm90CmEgc2lnbmVyIGJ1dCBnZXRzIG9uLWNoYWluIG5vdGljZSB0aHJvdWdoIHRoZSBgUmVjZWl2YWJsZUFzc2lnbmVkYApldmVudCAodGhlIGJ1eWVyJ3Mgb3duIHBheW91dHMgYXJlIHVudG91Y2hlZCkuAAAAEWFzc2lnbl9yZWNlaXZhYmxlAAAAAAAAAgAAAAAAAAAGbGVuZGVyAAAAAAATAAAAAAAAAAphbW91bnRfY2FwAAAAAAALAAAAAQAAA+kAAAACAAAH0AAAAAVFcnJvcgAAAA==",
        "AAAAAAAABABObyBhdXRoIHJlcXVpcmVkIOKAlCByZWFkLW9ubHkgdmlldywgY2FsbGFibGUgYnkgYW55b25lLgoKUmV0dXJucyBldmVyeSAqc3RhdGUtY2hhbmdpbmcqIGNhbGwgdGhlIGN1cnJlbnQgY29tbWl0bWVudCBwZXJtaXRzLAplYWNoIHdpdGggdGhlIGF1dGggaXQgbmVlZHMgYW5kIHRoZSB0aW1lc3RhbXAgdGhhdCBib3VuZHMgaXQgKGlmCmFueSkuIFRoaXMgaXMgdGhlIGNvbnRyYWN0J3MgYW5zd2VyIHRvIHRoZSBoYW5kLXdyaXR0ZW4gIndobyBjYW4KY2FsbCB3aGF0LCB3aGVuIiB0YWJsZSBpbiBgZG9jcy9ncmllZmluZy1hbmQtaW5hY3Rpb24ubWRgIMKnMTogYQpjbGllbnQgY2FuIHJlbmRlciBleGFjdGx5IHRoZSBsZWdhbCBidXR0b25zIGluc3RlYWQgb2YgcmVidWlsZGluZwp0aGUgc3RhdGUgbWFjaGluZS4KCkV2ZXJ5IGVudHJ5IGlzIHByb2R1Y2VkIGJ5IHRoZSBzYW1lIHByaXZhdGUgcHJlZGljYXRlIHRoZSByZWFsCmd1YXJkIGNhbGxzIChgY2FuX2xvY2tgLCBgY2FuX2NsYWltX3RyYW5jaGVgLCBgY2FuX3NldHRsZWAsIC4uLiksIHNvCnRoZSB2aWV3IGNhbm5vdCBkcmlmdCBmcm9tIHRoZSBjaGVja3MgdGhhdCBhY3R1YWxseSBhdXRob3JpemUgdGhlCmNhbGwuIEEgcHJlZGljYXRlIGlzIGBPa2Agb25seSB3aGVuIGV2ZXJ5IHN0YXRlLWRlcml2ZWQgZ3VhcmQgd291bGQKcGFzczsgYXJndW1lbnQtc3BlY2lmaWMgdmFsaWRhdGlvbiAoYSB2YWxpZCBgZ3JhZGVfaW5kZXhgLCBhCm5vbi1lbXB0eSBhbGxvY2F0aW9uIGxpc3QsIGEgYG5ld19idXllcmAgYWRkcmVzcywgYSBgZmxhZ2dlcmAgdGhhdAppcyBvbmUgb2YgdGhlIG5hbWVkIHBhcnRpZXMpIHJlbWFpbnMgYXQgdGhlIGNhbGwgc2l0ZSBiZWNhdXNlIGl0Cmlzbid0IGtub3dhYmxlIGZyb20gdGhlIGNvbW1pdG1lbnQuCgpUd28gZGVsaWJlcmF0ZSBleGNsdXNpb25zOiBgaW5pdGlhbGl6ZWAgKHRoZXJlIGlzIG5vIGNvbW1pdG1lbnQgdG8KZGVyaXZlIGFjdGlvbnMgZnJvbSBiZWZvcmUgaXQgcnVucyDigJQgdGhlIHZpZXcgcmV0dXJuAAAAEWF2YWlsYWJsZV9hY3Rpb25zAAAAAAAAAAAAAAEAAAPqAAAH0AAAAAZBY3Rpb24AAA==",
        "AAAAAAAAAtpDb21taXRzIG9uZSBhcmJpdGVyJ3MgaGlkZGVuIHZvdGUgZm9yIHRoZSBhY3RpdmUgZGlzcHV0ZSAoIzQ0MikuIEEKY29tbWl0bWVudCBpcyBmaW5hbDogaXQgY2Fubm90IGJlIHJlcGxhY2VkLgoKYGNvbW1pdG1lbnRgIG11c3QgYmUgW2BwYW5lbF9jb21taXRtZW50YF0gb2YgdGhlIHZvdGUsIG9yIGl0IGNhbiBuZXZlcgpiZSByZXZlYWxlZC4KCioqQXV0aCoqOiBgYXJiaXRlcmAsIHdoaWNoIG11c3QgYmUgb24gdGhlIHBhbmVsLgoKIyBFcnJvcnMKCi0gW2BFcnJvcjo6Tm90SW5pdGlhbGl6ZWRgXSDigJQgYGluaXRpYWxpemVgIGhhcyBub3QgcnVuIHlldC4KLSBbYEVycm9yOjpJbnZhbGlkU3RhdGVgXSDigJQgY29tbWl0bWVudCBpcyBub3QgaW4gYERpc3B1dGVkYC4KLSBbYEVycm9yOjpBcmJpdGVyTm90Q29uZmlndXJlZGBdIOKAlCBubyBwYW5lbCBpcyBjb25maWd1cmVkLgotIFtgRXJyb3I6Ok5lZ290aWF0aW9uV2luZG93Tm90UGFzc2VkYF0g4oCUIGBub3cgPD0gY29tbWl0X29wZW5zYC4KLSBbYEVycm9yOjpQYW5lbENvbW1pdENsb3NlZGBdIOKAlCBgbm93ID4gY29tbWl0X2RlYWRsaW5lYC4KLSBbYEVycm9yOjpQYW5lbFZvdGVBbHJlYWR5Q2FzdGBdIOKAlCB0aGlzIGFyYml0ZXIgKG9yIHRoZSB3aG9sZSBwYW5lbCkgaGFzIGFscmVhZHkgY29tbWl0dGVkLgotIFtgRXJyb3I6Ok5vdEFQYW5lbEFyYml0ZXJgXSDigJQgYGFyYml0ZXJgIGlzIG5vdCBvbiB0aGUgcGFuZWwuAAAAAAARY29tbWl0X3BhbmVsX3ZvdGUAAAAAAAACAAAAAAAAAAdhcmJpdGVyAAAAABMAAAAAAAAACmNvbW1pdG1lbnQAAAAAA+4AAAAgAAAAAQAAA+kAAAACAAAH0AAAAAVFcnJvcgAAAA==",
        "AAAAAAAAA8NDb25maWd1cmVzIGFuIG9wdGlvbmFsIGFyYml0ZXIgYW5kIG5lZ290aWF0aW9uIHdpbmRvdyBmb3IgdGhpcwpjb21taXRtZW50ICgjNDQ0KS4KCk9uZS10aW1lIGFuZCBpbW11dGFibGUgb25jZSBzZXQsIGNhbGxhYmxlIGZyb20gYW55IGFjdGl2ZSBwcmUtZGlzcHV0ZQpzdGF0ZSAoYERyYWZ0YCB0aHJvdWdoIGBEZWxpdmVyZWRgKS4gT25jZSBjb25maWd1cmVkLCBmbGFnZ2luZyBhIGRpc3B1dGUKc3RhcnRzIGEgbmVnb3RpYXRpb24gd2luZG93IG9mIGBjb25maWcubmVnb3RpYXRpb25fd2luZG93X3NlY3NgOyBhcmJpdGVyCmNhbGxzIChgZXNjYWxhdGVfZGlzcHV0ZWAgLyBgYXJiaXRlcl9ydWxlYCkgYXJlIHJlamVjdGVkIHdoaWxlCmBub3cgPD0gZXNjYWxhdGlvbl9kZWFkbGluZWAgYW5kIG9wZW4gc3RyaWN0bHkgYWZ0ZXIgaXQKKGBub3cgPiBlc2NhbGF0aW9uX2RlYWRsaW5lYCkuCgoqKkF1dGgqKjogcmVxdWlyZXMgYm90aCBgYnV5ZXJgIGFuZCBgY29vcGVyYXRpdmVgIGNvbnNlbnQKKGByZXF1aXJlX29uY2VfZWFjaCgmWyZjLmJ1eWVyLCAmYy5jb29wZXJhdGl2ZV0pYCkuCgojIEVycm9ycwoKLSBbYEVycm9yOjpOb3RJbml0aWFsaXplZGBdIOKAlCBgaW5pdGlhbGl6ZWAgaGFzIG5vdCBydW4geWV0LgotIFtgRXJyb3I6OkludmFsaWRTdGF0ZWBdIOKAlCBjb21taXRtZW50IGlzIGBEaXNwdXRlZGAgb3IgaW4gYSB0ZXJtaW5hbCBzdGF0ZS4KLSBbYEVycm9yOjpBcmJpdGVyQWxyZWFkeUNvbmZpZ3VyZWRgXSDigJQgYW4gYXJiaXRlciBvciBhcmJpdGVyIHBhbmVsIHdhcyBhbHJlYWR5IGNvbmZpZ3VyZWQuCi0gW2BFcnJvcjo6SW52YWxpZFdpbmRvd2BdIOKAlCBgY29uZmlnLm5lZ290aWF0aW9uX3dpbmRvd19zZWNzID09IDBgLgotIFtgRXJyb3I6OkludmFsaWRBcmJpdGVyQ29uZmlnYF0g4oCUIGBjb25maWcuYXJiaXRlcmAgaXMgdGhlIGJ1eWVyIG9yIHRoZSBjb29wZXJhdGl2ZS4AAAAAEWNvbmZpZ3VyZV9hcmJpdGVyAAAAAAAAAQAAAAAAAAAGY29uZmlnAAAAAAfQAAAAEEVzY2FsYXRpb25Db25maWcAAAABAAAD6QAAAAIAAAfQAAAABUVycm9yAAAA",
        "AAAAAAAAAXpCdXllciBwYXlzIGluIHRoZSBzaG9ydGZhbGwgYHJlc29sdmVfZnhfc2hvcnRmYWxsYCBjb21wdXRlZC4KQnV5ZXItZ2F0ZWQsIG1hdGNoaW5nIGBmdW5kX3JlbWFpbmRlcmAncyBvd24gcmVhc29uaW5nOiB0aGlzIGlzCm5ldyBtb25leSB0aGUgYnV5ZXIgc3BlY2lmaWNhbGx5IG93ZXMsIG5vdCBhIG1lY2hhbmljYWwgc3RlcAphbnlvbmUgY291bGQgdHJpZ2dlci4KCkRlYWRsaW5lLSoqaW5jbHVzaXZlKiosIGV4YWN0bHkgbGlrZSBgZnVuZF9yZW1haW5kZXJgOgpgbm93ID4gZnhfc2hvcnRmYWxsX2RlYWRsaW5lYCBpcyB0aGUgb25seSByZWplY3Rpb24sIHNvIHRoZQpkZWFkbGluZSBzZWNvbmQgaXRzZWxmIGlzIHN0aWxsIHRoZSBidXllcidzIHRvIHBheSBpbi4AAAAAABFmdW5kX2Z4X3Nob3J0ZmFsbAAAAAAAAAAAAAABAAAD6QAAAAIAAAfQAAAABUVycm9yAAAA",
        "AAAAAAAAAGFUaGUgd2FsbGV0IGEgbWVtYmVyIGJvdW5kIGZvciBSdW5nIDMgcHVzaGVzICgjMzc5KSwgaWYgYW55LgoKTm8gYXV0aCByZXF1aXJlZCDigJQgcmVhZC1vbmx5IHZpZXcuAAAAAAAAEWdldF9tZW1iZXJfd2FsbGV0AAAAAAAAAQAAAAAAAAALbWVtYmVyX2hhc2gAAAAD7gAAACAAAAABAAAD6AAAB9AAAAAMTWVtYmVyV2FsbGV0",
        "AAAAAAAAAGlUaGUgY29uZmlndXJlZCBvcmFjbGUsIGlmIGBpbml0aWFsaXplYCBzZXQgb25lLgoKTm8gYXV0aCByZXF1aXJlZCDigJQgcmVhZC1vbmx5IHZpZXcsIGNhbGxhYmxlIGJ5IGFueW9uZS4AAAAAAAARZ2V0X29yYWNsZV9jb25maWcAAAAAAAAAAAAAAQAAA+kAAAPoAAAH0AAAAAxPcmFjbGVDb25maWcAAAfQAAAABUVycm9yAAAA",
        "AAAAAAAAAPxObyBhdXRoIHJlcXVpcmVkIOKAlCByZWFkLW9ubHkgdmlldywgY2FsbGFibGUgYnkgYW55b25lLgoKV2hldGhlciB0aGUgY29vcGVyYXRpdmUgY3VycmVudGx5IGFwcHJvdmVzIGBjYW5kaWRhdGVgIGFzIGEgYnV5ZXIgZm9yCmB0cmFuc2Zlcl9idXllcmAuIFRoZSBjdXJyZW50IGJ1eWVyIGlzIG5vdCBsaXN0ZWQgdW5sZXNzIGl0IHdhcwphcHByb3ZlZCwgYW5kIGFuIGFkZHJlc3MgYHJlYXNzaWduX2J1eWVyYCBpbnN0YWxscyBuZXZlciBpcy4AAAARaXNfYnV5ZXJfYXBwcm92ZWQAAAAAAAABAAAAAAAAAAljYW5kaWRhdGUAAAAAAAATAAAAAQAAAAE=",
        "AAAAAAAAAxtUcmFuc2ZlcnMgdGhlIGB3YXJlaG91c2Vfb3BlcmF0b3JgIHBvc2l0aW9uIHRvIGBuZXdfb3BlcmF0b3JgLiBUaGUKY3VycmVudCBvcGVyYXRvciByZWxpbnF1aXNoZXMgYWxsIGZ1dHVyZSBgY29uZmlybV9kZWxpdmVyeWAgcmlnaHRzOwpgbmV3X29wZXJhdG9yYCBhY3F1aXJlcyB0aGVtLiBObyBmdW5kcyBtb3ZlLgoKYXV0aDogY3VycmVudCBidXllciArIGNvb3BlcmF0aXZlICsgaW5jb21pbmcgb3BlcmF0b3IgKHRocmVlLXBhcnR5CmNvbnNlbnQsIGBCdXllckNvb3BlcmF0aXZlQW5kTmV3T3BlcmF0b3JgKS4gUmVxdWlyaW5nIGFsbCB0aHJlZQpwcmV2ZW50czogdGhlIGN1cnJlbnQgYnV5ZXIgKyBjb29wZXJhdGl2ZSBmcm9tIHNpbGVudGx5IHNhZGRsaW5nIGFuCnVud2lsbGluZyB0aGlyZCBwYXJ0eSB3aXRoIHRoZSBhdHRlc3RhdGlvbiBvYmxpZ2F0aW9uICgjMjAzKSwgYW5kIHRoZQpjdXJyZW50IG9wZXJhdG9yIGZyb20ganVtcGluZyBzaGlwIHdpdGhvdXQgdGhlIGJ1eWVyJ3Mga25vd2xlZGdlLgoKUmVhY2hhYmxlIGZyb20gYERyYWZ0YCB0aHJvdWdoIGBSZWFkeUZvckRlbGl2ZXJ5YCAodGhlIHNhbWUgd2luZG93IGFzCmByZWFzc2lnbl9idXllcmApOiBwYXN0IGBEZWxpdmVyZWRgLCBgd2FyZWhvdXNlX29wZXJhdG9yYCBnYXRlcyBubwpyZW1haW5pbmcgYWN0aW9uLCBzbyBhIG5vdmF0aW9uIHRoZXJlIHdvdWxkIGJlIGEgbm8tb3AuIEEgbWVtYmVyIG9mIHRoZQphcmJpdGVyIHBhbmVsIGlzIHJlZnVzZWQgd2l0aCBbYEVycm9yOjpJbnZhbGlkQXJiaXRlckNvbmZpZ2BdICgjNDQyKS4AAAAAEXJlYXNzaWduX29wZXJhdG9yAAAAAAAAAQAAAAAAAAAMbmV3X29wZXJhdG9yAAAAEwAAAAEAAAPpAAAAAgAAB9AAAAAFRXJyb3IAAAA=",
        "AAAAAAAAA7NCdXllciByZWNsYWltcyB0cmFuY2hlIDEsIGlmIHRoZSB3aW5kb3cgaGFzIHBhc3NlZCB1bmNsYWltZWQuClJlcXVpcmVzIGJ1eWVyIGF1dGguCgpCb3VuZGFyeSAoIzExMSk6IHRoZSBleGFjdCBjb21wbGVtZW50IG9mIGBjbGFpbV9hZHZhbmNlXzFgIOKAlApgcmVjbGFpbV90cmFuY2hlYCByZWplY3RzIHdoaWxlIGB0aW1lc3RhbXAgPD0gYWR2YW5jZTFfZGVhZGxpbmVgLCBzbwp0aGUgZGVhZGxpbmUgaW5zdGFudCBiZWxvbmdzIHRvIHRoZSBjb29wZXJhdGl2ZSdzIGNsYWltIGFuZCB0aGUgYnV5ZXIncwpyZWNsYWltIGZpcnN0IGJlY29tZXMgcG9zc2libGUgYXQgYGFkdmFuY2UxX2RlYWRsaW5lICsgMWAuIE5vIHRpbWVzdGFtcApldmVyIGFkbWl0cyBib3RoLCBhbmQgbm9uZSBhZG1pdHMgbmVpdGhlci4KCioqV2hhdCBpdCBjaGFuZ2VzKio6IHNldHMgYENvbW1pdG1lbnQ6OmFkdmFuY2UxX2V4cGlyZWQgPSB0cnVlYCwKdHJhbnNmZXJzIGBhZHZhbmNlMV9icHMgKiB0b3RhbF9hbW91bnQgLyAxMF8wMDBgIGZyb20gZXNjcm93IGJhY2sgdG8KdGhlIGJ1eWVyLiBTdGF0dXMgZG9lcyBub3QgY2hhbmdlLgoKIyBFcnJvcnMKCi0gYE5vdEluaXRpYWxpemVkYCDigJQgYGluaXRpYWxpemVgIGhhcyBub3QgcnVuIHlldC4KLSBgTm90WWV0T3BlbmVkYCDigJQgYHJlbGVhc2VfYWR2YW5jZV8xYCBoYXMgbm90IGJlZW4gY2FsbGVkLgotIGBBbHJlYWR5Q2xhaW1lZGAg4oCUIHRyYW5jaGUgMSBoYXMgYWxyZWFkeSBiZWVuIGNsYWltZWQgYnkgdGhlIGNvb3BlcmF0aXZlLgotIGBBbHJlYWR5RXhwaXJlZGAg4oCUIGByZWNsYWltX2FkdmFuY2VfMWAgaGFzIGFscmVhZHkgYmVlbiBjYWxsZWQuCi0gYENsYWltV2luZG93Tm90UGFzc2VkYCDigJQgYG5vdyA8PSBhZHZhbmNlMV9kZWFkbGluZWA7IHRoZSBjb29wZXJhdGl2ZSdzCmNsYWltIHdpbmRvdyBpcyBzdGlsbCBvcGVuLgAAAAARcmVjbGFpbV9hZHZhbmNlXzEAAAAAAAAAAAAAAQAAA+kAAAACAAAH0AAAAAVFcnJvcgAAAA==",
        "AAAAAAAAAtpCdXllciByZWNsYWltcyB0cmFuY2hlIDIsIGlmIHRoZSB3aW5kb3cgaGFzIHBhc3NlZCB1bmNsYWltZWQuClJlcXVpcmVzIGJ1eWVyIGF1dGgg4oCUIHNhbWUgbWVjaGFuaWNzIGFzIGByZWNsYWltX2FkdmFuY2VfMWAsIGluY2x1ZGluZwp0aGUgZXhjbHVzaXZlIGBhZHZhbmNlMl9kZWFkbGluZWAgYm91bmRhcnkgKCMxMTEpLgoKKipXaGF0IGl0IGNoYW5nZXMqKjogc2V0cyBgQ29tbWl0bWVudDo6YWR2YW5jZTJfZXhwaXJlZCA9IHRydWVgLAp0cmFuc2ZlcnMgYGFkdmFuY2UyX2JwcyAqIHRvdGFsX2Ftb3VudCAvIDEwXzAwMGAgZnJvbSBlc2Nyb3cgYmFjayB0bwp0aGUgYnV5ZXIuIFN0YXR1cyBkb2VzIG5vdCBjaGFuZ2UuCgojIEVycm9ycwoKLSBgTm90SW5pdGlhbGl6ZWRgIOKAlCBgaW5pdGlhbGl6ZWAgaGFzIG5vdCBydW4geWV0LgotIGBOb3RZZXRPcGVuZWRgIOKAlCBgcmVsZWFzZV9hZHZhbmNlXzJgIGhhcyBub3QgYmVlbiBjYWxsZWQuCi0gYEFscmVhZHlDbGFpbWVkYCDigJQgdHJhbmNoZSAyIGhhcyBhbHJlYWR5IGJlZW4gY2xhaW1lZCBieSB0aGUgY29vcGVyYXRpdmUuCi0gYEFscmVhZHlFeHBpcmVkYCDigJQgYHJlY2xhaW1fYWR2YW5jZV8yYCBoYXMgYWxyZWFkeSBiZWVuIGNhbGxlZC4KLSBgQ2xhaW1XaW5kb3dOb3RQYXNzZWRgIOKAlCBgbm93IDw9IGFkdmFuY2UyX2RlYWRsaW5lYDsgdGhlIGNvb3BlcmF0aXZlJ3MKY2xhaW0gd2luZG93IGlzIHN0aWxsIG9wZW4uAAAAAAARcmVjbGFpbV9hZHZhbmNlXzIAAAAAAAAAAAAAAQAAA+kAAAACAAAH0AAAAAVFcnJvcgAAAA==",
        "AAAAAAAABABMb2NrZWQgLT4gQWR2YW5jZTFSZWxlYXNlZC4gT3BlbnMgdHJhbmNoZSAxJ3MgY2xhaW0gd2luZG93IOKAlCBkb2VzCioqbm90KiogbW92ZSBmdW5kcy4gVGhlIGNvb3BlcmF0aXZlIGNsYWltcyB2aWEgYGNsYWltX2FkdmFuY2VfMWAsCm9yIHRoZSBidXllciByZWNsYWltcyB2aWEgYHJlY2xhaW1fYWR2YW5jZV8xYCBhZnRlciB0aGUgd2luZG93CnBhc3NlcyB1bmNsYWltZWQuCgpEZWxpYmVyYXRlbHkgbm90IGF1dGgtZ2F0ZWQ6IGl0IHN0YXJ0cyBhIGNsb2NrLCBpdCBkb2Vzbid0IG1vdmUKbW9uZXkgb3IgZ3JhbnQgYW55b25lIGFueXRoaW5nIHRoZXkgd2VyZW4ndCBhbHJlYWR5IGVudGl0bGVkIHRvCnVuZGVyIHRoZSBhZ3JlZWQgdGVybXMuCgpTZWN1cml0eS1yZXZpZXdlZCBvbiB0aGUgcmVjb3JkICgjMik6IHRoYXQgcmVhc29uaW5nIGhvbGRzIHVuZGVyCmFkdmVyc2FyaWFsIHRpbWluZyDigJQgYSB0aGlyZCBwYXJ0eSBjYW4gcGljayB0aGUgaW5zdGFudCB0aGUgd2luZG93Cm9wZW5zIGJ1dCBnYWlucyBub3RoaW5nIGJ5IGl0IChubyBmdW5kcyBtb3ZlLCB0aGUgZGVhZGxpbmUgaXMKd3JpdHRlbiBleGFjdGx5IG9uY2Ugc28gdGhlIGNsb2NrIGNhbiBuZXZlciBiZSByZXN0YXJ0ZWQgb3IKZXh0ZW5kZWQsIHRoZSBsYXBzZSBiZW5lZmljaWFyeSBzdGF5cyB0aGUgYnV5ZXIsIGFuZCB0aGUKY29vcGVyYXRpdmUgYWx3YXlzIGdldHMgdGhlIGZ1bGwgYGNsYWltX3dpbmRvd19zZWNzYCBmcm9tIHdoZW5ldmVyCnRoZSB3aW5kb3cgb3BlbmVkKS4gVGhlIGZ1bGwgcmVhZGVyIGF1ZGl0IGFuZCB0aGUgcGlubmVkIHNjZW5hcmlvcwpsaXZlIGluIGBkb2NzL3Blcm1pc3Npb25sZXNzLXJlbGVhc2UtcmV2aWV3Lm1kYCBhbmQKYGNvbnRyYWN0cy9lc2Nyb3cvdGVzdHMvcGVybWlzc2lvbmxlc3NfcmVsZWFzZV9yZXZpZXcucnNgLgpBdXRoLWdhdGluZyB3b3VsZCBhZGQgYSB0aW1pbmcgdmV0byB0aGUgbm9uLWN1c3RvZGlhbCBkZXNpZ24KZGVsaWJlcmF0ZWx5IGdpdmVzIG5vYm9keSAoUFJEIMKnNC41AAAAEXJlbGVhc2VfYWR2YW5jZV8xAAAAAAAAAAAAAAEAAAPpAAAAAgAAB9AAAAAFRXJyb3IAAAA=",
        "AAAAAAAAAxNDaGVja3BvaW50UGFzc2VkIC0+IEFkdmFuY2UyUmVsZWFzZWQuIFNhbWUgbWVjaGFuaWNzIGFzCmByZWxlYXNlX2FkdmFuY2VfMWAsIGZvciB0cmFuY2hlIDIuIFBlcm1pc3Npb25sZXNzIGxpa2UKYHJlbGVhc2VfYWR2YW5jZV8xYCDigJQgZGVsaWJlcmF0ZWx5IG5vdCBhdXRoLWdhdGVkLCBpdCBvbmx5IHN0YXJ0cwphIGNsb2NrLiBUaGUgIzIgc2VjdXJpdHkgcmV2aWV3IGNvdmVycyBib3RoIGNhbGxzIHRvZ2V0aGVyICh0aGV5CnNoYXJlIGBvcGVuX3RyYW5jaGVgKTsgc2VlIGByZWxlYXNlX2FkdmFuY2VfMWAncyBkb2MgY29tbWVudCBhbmQKYGRvY3MvcGVybWlzc2lvbmxlc3MtcmVsZWFzZS1yZXZpZXcubWRgLiBOb3RlIHRoYXQgdHJhbmNoZSAyJ3MKY2xvY2sgYWRkaXRpb25hbGx5IGNhbm5vdCBiZSBwdWxsZWQgZWFybHkgYXQgYWxsOiByZWFjaGluZwpgQ2hlY2twb2ludFBhc3NlZGAgcmVxdWlyZXMgdGhlIHdhcmVob3VzZSBvcGVyYXRvcidzIGF1dGgtZ2F0ZWQKYG1hcmtfY2hlY2twb2ludGAgZmlyc3QuCgoqKldoYXQgaXQgY2hhbmdlcyoqOiBhZHZhbmNlcyBzdGF0dXMgdG8gYEFkdmFuY2UyUmVsZWFzZWRgLCBzZXRzCmBDb21taXRtZW50OjphZHZhbmNlMl9kZWFkbGluZWAgdG8gYG5vdyArIGNsYWltX3dpbmRvd19zZWNzYC4gTm8KdG9rZW4gdHJhbnNmZXJzLgoKIyBFcnJvcnMKCi0gYE5vdEluaXRpYWxpemVkYCDigJQgYGluaXRpYWxpemVgIGhhcyBub3QgcnVuIHlldC4KLSBgSW52YWxpZFN0YXRlYCDigJQgc3RhdHVzIGlzIG5vdCBgQ2hlY2twb2ludFBhc3NlZGAuAAAAABFyZWxlYXNlX2FkdmFuY2VfMgAAAAAAAAAAAAABAAAD6QAAAAIAAAfQAAAABUVycm9yAAAA",
        "AAAAAAAAA9RPcGVucyBvbmUgYXJiaXRlcidzIGNvbW1pdHRlZCB2b3RlICgjNDQyKS4gVGhlIHZvdGUgbXVzdCBiZSBvbmUgdGhlCmRpc3B1dGUncyByZWFzb24gYWxsb3dzOyBhbiBpbnZhbGlkIHZvdGUgY2Fubm90IGJlIHJldmVhbGVkIGFuZCBzbwpuZXZlciBjb3VudHMuCgoqKkF1dGgqKjogYGFyYml0ZXJgLCB3aGljaCBtdXN0IGJlIG9uIHRoZSBwYW5lbC4KCiMgRXJyb3JzCgotIFtgRXJyb3I6Ok5vdEluaXRpYWxpemVkYF0g4oCUIGBpbml0aWFsaXplYCBoYXMgbm90IHJ1biB5ZXQuCi0gW2BFcnJvcjo6SW52YWxpZFN0YXRlYF0g4oCUIGNvbW1pdG1lbnQgaXMgbm90IGluIGBEaXNwdXRlZGAuCi0gW2BFcnJvcjo6QXJiaXRlck5vdENvbmZpZ3VyZWRgXSDigJQgbm8gcGFuZWwgaXMgY29uZmlndXJlZC4KLSBbYEVycm9yOjpQYW5lbFJldmVhbE5vdE9wZW5gXSDigJQgYG5vdyA8PSBjb21taXRfZGVhZGxpbmVgLgotIFtgRXJyb3I6OlBhbmVsUmV2ZWFsQ2xvc2VkYF0g4oCUIGBub3cgPiByZXZlYWxfZGVhZGxpbmVgLgotIFtgRXJyb3I6Ok5vdEFQYW5lbEFyYml0ZXJgXSDigJQgYGFyYml0ZXJgIGlzIG5vdCBvbiB0aGUgcGFuZWwuCi0gW2BFcnJvcjo6UGFuZWxWb3RlTm90Q29tbWl0dGVkYF0g4oCUIGBhcmJpdGVyYCBuZXZlciBjb21taXR0ZWQuCi0gW2BFcnJvcjo6UGFuZWxWb3RlQWxyZWFkeUNhc3RgXSDigJQgdGhpcyB2b3RlIChvciBldmVyeSB2b3RlKSBpcyBhbHJlYWR5IHJldmVhbGVkLgotIFtgRXJyb3I6OlBhbmVsQ29tbWl0bWVudE1pc21hdGNoYF0g4oCUIHZvdGUgYW5kIHNhbHQgZG8gbm90IG1hdGNoIHRoZSBjb21taXRtZW50LgotIFtgRXJyb3I6OkRpc2FsbG93ZWREaXNwdXRlT3V0Y29tZWBdLCBbYEVycm9yOjpJbnZhbGlkQnBzYF0sCltgRXJyb3I6OkRlbGl2ZXJ5Tm90QXR0ZXN0ZWRgXSDigJQgdGhlIHZvdGUgaXMgbm90IGEgdmFsaWQgcnVsaW5nIGhlcmU7CnNlZSBbYFNlbGY6OmFyYml0ZXJfcnVsZWBdLgAAABFyZXZlYWxfcGFuZWxfdm90ZQAAAAAAAAMAAAAAAAAAB2FyYml0ZXIAAAAAEwAAAAAAAAAEdm90ZQAAB9AAAAAJUGFuZWxWb3RlAAAAAAAAAAAAAARzYWx0AAAD7gAAACAAAAABAAAD6QAAAAIAAAfQAAAABUVycm9yAAAA",
        "AAAAAAAAAQlSZWxlYXNlcyB0aGUgcmVjZWl2YWJsZSBhc3NpZ25tZW50ICgjNDMyKS4gUmVxdWlyZXMgYm90aCB0aGUKY29vcGVyYXRpdmUncyBhbmQgdGhlIGxlbmRlcidzIGF1dGgg4oCUIHJldm9jYXRpb24gb25seSB3aXRoIHRoZQpsZW5kZXIncyBjb25zZW50LCBzbyBhIGNvb3BlcmF0aXZlIGNhbm5vdCBzdHJpcCBhIGxlbmRlcidzIHNlY3VyaXR5CmFmdGVyIGRyYXdpbmcgb24gdGhlIGZpbmFuY2luZy4gTGVnYWwgZnJvbSBgRHJhZnRgIHRocm91Z2ggYERlbGl2ZXJlZGAuAAAAAAAAEXJldm9rZV9yZWNlaXZhYmxlAAAAAAAAAAAAAAEAAAPpAAAAAgAAB9AAAAAFRXJyb3IAAAA=",
        "AAAAAAAAAsZQYXkgd2hhdGV2ZXIgbWVtYmVycyBuZXZlciBjbGFpbWVkIHRvIHRoZSBjb29wZXJhdGl2ZSwgb25jZSB0aGUgY2xhaW0Kd2luZG93IGhhcyBjbG9zZWQgKGBkb2NzL3RyYW5zcGFyZW5jeS1sYWRkZXIubWRgIMKnOCkuCgpQZXJtaXNzaW9ubGVzczogdGhlIHJlY2lwaWVudCBpcyBmaXhlZCBhbmQgYW55b25lIG1heSBmaW5pc2ggdGhlCmNvbW1pdG1lbnQncyBhY2NvdW50aW5nLiBUaGUgY29vcGVyYXRpdmUgdGhlbiBvd2VzIHRob3NlIG1lbWJlcnMgb2ZmCmNoYWluIOKAlCBSdW5nIDEsIGNvcnJlY3RseSwgZm9yIHRoZSBtZW1iZXJzIHRoZSBsYWRkZXIgY291bGQgbm90IHJlYWNoLgoKQWxzbyBlbWl0cyBgQWxsb2NhdGlvblJlbWFpbmRlcmAgKCMzNzcpIHdpdGggdGhlIHBhcnQgb2YgdGhlIHN3ZWVwIHRoYXQKaXMgcm91bmRpbmcgcmVtYWluZGVyIHJhdGhlciB0aGFuIHVuY2xhaW1lZCBzaGFyZXMuCgpBbGxvd2VkIG9uY2UgdGhlIGNvbW1pdG1lbnQgaGFzIGVuZGVkIGluIGFueSB3YXksIG5vdCBvbmx5IGBTZXR0bGVkYDoKYSBjb21taXRtZW50IGNhbmNlbGxlZCBvciBkZWZhdWx0ZWQgYWZ0ZXIgYW4gYWR2YW5jZSB3YXMgY2xhaW1lZApzdGlsbCBob2xkcyB0aGF0IGFkdmFuY2UncyBtZW1iZXJzJyBwYXJ0ICgjMzg0KSwgYW5kIHRoZSB3aW5kb3cgZm9yCml0IHJ1bnMgZnJvbSB0aGUgZW5kLgoKUmV0dXJucyB0aGUgYW1vdW50IHN3ZXB0LgAAAAAAEXN3ZWVwX21lbWJlcl9wb29sAAAAAAAAAAAAAAEAAAPpAAAACwAAB9AAAAAFRXJyb3IAAAA=",
        "AAAAAAAAAztDb25maWd1cmVkIGFyYml0ZXIgYWNjZXB0cyBhIGZlZS1mdW5kZWQgZGlzcHV0ZSBhbmQgcG9zdHMgdGhlIG5vLXNob3cKYm9uZCwgb3BlbmluZyBgcnVsaW5nX2RlYWRsaW5lID0gbm93ICsgcnVsaW5nX3dpbmRvd19zZWNzYCAoIzQ0NikuCgpBbHNvIGV4dGVuZHMgYENvbW1pdG1lbnQ6OmRpc3B1dGVfZGVhZGxpbmVgIHRvIGF0IGxlYXN0IGBydWxpbmdfZGVhZGxpbmVgCnNvIHRoZSBkaXNwdXRlIGZyZWV6ZSBjYW5ub3QgZXhwaXJlIGJlZm9yZSB0aGUgYXJiaXRlcidzIHJ1bGluZyB3aW5kb3cKY2xvc2VzLgoKKipBdXRoKio6IGNvbmZpZ3VyZWQgYXJiaXRlciAoYGNvbmZpZy5hcmJpdGVyLnJlcXVpcmVfYXV0aCgpYCkuCioqUHJlY29uZGl0aW9uKio6IGNvbW1pdG1lbnQgbXVzdCBiZSBpbiBgRGlzcHV0ZWRgLCBgQXJiaXRlckNvbmZpZ2Agc2V0LAphbmQgYHBoYXNlID09IEFyYml0cmF0aW9uUGhhc2U6OkZlZUZ1bmRlZGAuCgojIEVycm9ycwoKLSBbYEVycm9yOjpOb3RJbml0aWFsaXplZGBdIOKAlCBgaW5pdGlhbGl6ZWAgaGFzIG5vdCBydW4geWV0LgotIFtgRXJyb3I6OkludmFsaWRTdGF0ZWBdIOKAlCBjb21taXRtZW50IGlzIG5vdCBpbiBgRGlzcHV0ZWRgLgotIFtgRXJyb3I6OkFyYml0ZXJOb3RDb25maWd1cmVkYF0g4oCUIG5vIGBBcmJpdGVyQ29uZmlnYCB3YXMgc2V0LgotIFtgRXJyb3I6OkFyYml0ZXJGZWVOb3RGdW5kZWRgXSDigJQgZnVsbCBhcmJpdGVyIGZlZSBoYXMgbm90IHlldCBiZWVuIGZ1bmRlZC4KLSBbYEVycm9yOjpBcmJpdHJhdGlvbkFscmVhZHlBY2NlcHRlZGBdIOKAlCBhcmJpdGVyIGhhcyBhbHJlYWR5IGFjY2VwdGVkLgAAAAASYWNjZXB0X2FyYml0cmF0aW9uAAAAAAAAAAAAAQAAA+kAAAACAAAH0AAAAAVFcnJvcgAAAA==",
        "AAAAAAAABABDb25maWd1cmVkIGFyYml0ZXIgaXNzdWVzIGEgYmluZGluZyBwYXJ0aWFsLXNwbGl0IHJ1bGluZyB3aXRoaW4KYHJ1bGluZ19kZWFkbGluZWAsIHJlY2VpdmluZyB0aGUgZXNjcm93ZWQgZmVlIHBsdXMgdGhlaXIgcmV0dXJuZWQKbm8tc2hvdyBib25kIGFuZCBkaXZpZGluZyB0aGUgcmVtYWluaW5nIGVzY3JvdyBiYWxhbmNlIGJldHdlZW4gdGhlCmNvb3BlcmF0aXZlIGFuZCBidXllciAoIzQ0MywgIzQ0NikuCgpEZWFkbGluZS0qKmluY2x1c2l2ZSoqOiBgbm93IDw9IHJ1bGluZ19kZWFkbGluZWAgaXMgYWNjZXB0ZWQ7IHN0cmljdGx5CmFmdGVyIGBydWxpbmdfZGVhZGxpbmVgIHJldHVybnMgYEVycm9yOjpSdWxpbmdXaW5kb3dQYXNzZWRgICh0aGUgZXhhY3QKY29tcGxlbWVudCBvZiBgZm9yZmVpdF9hcmJpdGVyX2JvbmRgKS4KCioqQXV0aCoqOiBjb25maWd1cmVkIGFyYml0ZXIgKGBjb25maWcuYXJiaXRlci5yZXF1aXJlX2F1dGgoKWApLgoqKlByZWNvbmRpdGlvbioqOiBjb21taXRtZW50IG11c3QgYmUgaW4gYERpc3B1dGVkYCwgYXJiaXRyYXRpb24KYWNjZXB0ZWQgKGBBcmJpdHJhdGlvblBoYXNlOjpBY2NlcHRlZGApLCBgbm93IDw9IHJ1bGluZ19kZWFkbGluZWAsIGFuZApgY29vcGVyYXRpdmVfYnBzIDw9IDEwXzAwMGAuCioqU3RhdGUgY2hhbmdlcyoqOiB0cmFuc2l0aW9ucyB0byB0ZXJtaW5hbCBgU3RhdHVzOjpTZXR0bGVkQnlTcGxpdGA7CmNsZWFycyBkaXNwdXRlIGFuZCBhcmJpdHJhdGlvbiBzdGF0ZTsgcGF5cyBhcmJpdGVyIChgZmVlICsgYm9uZGApIGFuZApzcGxpdHMgcmVtYWluaW5nIGVzY3JvdyBiYWxhbmNlLgoKIyBFcnJvcnMKCi0gW2BFcnJvcjo6Tm90SW5pdGlhbGl6ZWRgXSDigJQgYGluaXRpYWxpemVgIGhhcyBub3QgcnVuIHlldC4KLSBbYEVycm9yOjpJbnZhbGlkU3RhdGVgXSDigJQgY29tbWl0bWVudCBpcyBub3QgaW4gYERpc3B1dGVkYC4KLSBbYEVycm9yOjpBcmJpdGVyTm90Q29uZmlndXJlZGBdIOKAlCBubyBgQXJiaXRlckNvbmZpZ2Agd2FzIHNldC4KLSBbYEVyAAAAEmFyYml0ZXJfcnVsZV9zcGxpdAAAAAAAAQAAAAAAAAAPY29vcGVyYXRpdmVfYnBzAAAAAAQAAAABAAAD6QAAAAIAAAfQAAAABUVycm9yAAAA",
        "AAAAAAAABABPcHRzIGEgbWVtYmVyJ3Mgd2FsbGV0IGluIHRvIFJ1bmcgMyBwdXNoZXMgKCMzNzkpLiBSZXF1aXJlcyBib3RoCmB3YWxsZXRgJ3MgYXV0aCDigJQgd2hvZXZlciBjb250cm9scyBpdCBwcm92ZXMgaXQgaXMgbGl2ZSBhbmQgYWdyZWVzIHRvCnJlY2VpdmUg4oCUIGFuZCB0aGUgY29vcGVyYXRpdmUncywgd2hpY2ggdm91Y2hlcyB0aGF0IGBtZW1iZXJfaGFzaGAgaXMKaXRzIG1lbWJlci4gTmVpdGhlciBhbG9uZSBjYW4gYmluZCwgYW5kIGEgc3RyYW5nZXIgd2hvIGxlYXJucyBhCm1lbWJlciBoYXNoIGNhbiBkbyBub3RoaW5nIHdpdGggaXQuCgpCaW5kaW5nIHJvdXRlcyBubyBtb25leTogYHB1c2hfc2hhcmVzYCBwYXlzIGEgbGVhZiBvbmx5IHdoZW4gdGhlCmxlYWYncyBvd24gd2FsbGV0IGlzIHRoZSBib3VuZCBvbmUsIGFuZCB0aGUgbGVhZiBpcyBmaXhlZCBieSB0aGUgcm9vdAp0aGUgYnV5ZXIgYWdyZWVkIHRvIChgZG9jcy90cmFuc3BhcmVuY3ktbGFkZGVyLm1kYCDCpzYpLiBSZS1iaW5kaW5nCnRha2VzIHRoZSBzYW1lIHR3byBzaWduYXR1cmVzIGFuZCBgd2FsbGV0X3JlYmluZF9jb29sZG93bl9zZWNzYCBzaW5jZQp0aGUgbGFzdCBiaW5kaW5nLiBgd2FsbGV0YCBtYXkgYmUgYW4gYWNjb3VudCBvciBhIGNvbnRyYWN0IHdhbGxldCwgYnV0Cm5vdCB0aGlzIGNvbnRyYWN0IG9yIHRoZSBjb29wZXJhdGl2ZS4gT25seSB0aGUgc2FsdGVkIGhhc2gsIHRoZQp3YWxsZXQgYW5kIHRoZSBiaW5kaW5nIHRpbWUgYXJlIHN0b3JlZC4gUnVuZyAzIG9ubHksIGZyb20gYERyYWZ0YAp0aHJvdWdoIGBTZXR0bGVkYC4KCiMgRXJyb3JzCgotIFtgRXJyb3I6OkludmFsaWRTdGF0ZWBdIOKAlCBvdXRzaWRlIGBEcmFmdGAgdGhyb3VnaCBgU2V0dGxlZGAuCi0gW2BFcnJvcjo6UGF5b3V0UnVuZ01pc21hdGNoYF0g4oCUIHRoZSBjb21taXRtZW50IGlzIG5vdCBSdW5nIDMuCi0gW2BFcnJvcjo6SW52YWxpZE1lbWJlcldhbGxldGBdIOKAlCBgd2FsbGV0YCBpcyB0aGlzIGNvbnRyYWN0IG9yIHRoZSBjb29wZXJhdGl2AAAAEmJpbmRfbWVtYmVyX3dhbGxldAAAAAAAAgAAAAAAAAALbWVtYmVyX2hhc2gAAAAD7gAAACAAAAAAAAAABndhbGxldAAAAAAAEwAAAAEAAAPpAAAAAgAAB9AAAAAFRXJyb3IAAAA=",
        "AAAAAAAABABNdXR1YWwgY2FuY2VsbGF0aW9uIHdpdGggdGhlIFBSRCDCpzcgZGVmaW5lZCB1bndpbmQgc2NoZWR1bGUgKCM0NTIpLgoKUmVxdWlyZXMgKipib3RoKiogdGhlIGJ1eWVyJ3MgYW5kIHRoZSBjb29wZXJhdGl2ZSdzIGF1dGggaW4gdGhlIHNhbWUKY2FsbCAoZGVkdXBsaWNhdGVkIHZpYSBgcmVxdWlyZV9vbmNlX2VhY2hgKS4gUmVhY2hhYmxlIGZyb20gdGhlIHNhbWUKcHJlLWRlbGl2ZXJ5IHN0YXRlcyBhcyBgY2FuY2VsYCAoYERyYWZ0YCB0aHJvdWdoIGBSZWFkeUZvckRlbGl2ZXJ5YCkuCgpSZWNvcmRzIGB1bndpbmRgIChob3cgYWxyZWFkeS1jbGFpbWVkIGFkdmFuY2VzIGFyZSB0cmVhdGVkOgpbYFVud2luZFRlcm1zOjpGb3JnaXZlbmBdLCBbYFVud2luZFRlcm1zOjpPZmZzZXRBZ2FpbnN0U3VjY2Vzc29yYF0sIG9yCltgVW53aW5kVGVybXM6OlJlcGFpZEJ5RGF0ZWBdKSBpbiBpbnN0YW5jZSBzdG9yYWdlLCB0cmFuc2l0aW9ucyB0aGUKY29tbWl0bWVudCB0byBgU3RhdHVzOjpDYW5jZWxsZWRgLCByZXR1cm5zIGFsbCByZW1haW5pbmcgZXNjcm93ZWQgZnVuZHMKdG8gdGhlIGJ1eWVyIChzYW1lIGJhbGFuY2UgY29uc2VydmF0aW9uIGFzIGBjYW5jZWxgKSwgYW5kIGVtaXRzCmBTdGF0dXNDaGFuZ2VkYCwgYFBheW91dGAgKHdoZW4gYmFsYW5jZSA+IDApLCBhbmQgYENhbmNlbGxlZFdpdGhVbndpbmRgLgpPZmYtY2hhaW4gcmVwdXRhdGlvbiByZXBvcnRpbmcgdHJlYXRzIHRoaXMgb3V0Y29tZSBhcyAqKm5vIHBlbmFsdHkqKiB0bwplaXRoZXIgcGFydHkgKGBkb2NzL3Rlcm1pbmFsLW91dGNvbWVzLm1kYCAmIGBkb2NzL2V2ZW50cy5tZGApLgoKIyBFcnJvcnMKCi0gW2BFcnJvcjo6Tm90SW5pdGlhbGl6ZWRgXSDigJQgYGluaXRpYWxpemVgIGhhcyBub3QgcnVuIHlldC4KLSBbYEVycm9yOjpJbnZhbGlkU3RhdGVgXSDigJQgY29tbWl0bWVudCBpcyBub3QgaW4gYERyYWZ0YC4uPWBSZWFkeUZvckRlbGl2ZXJ5YC4KLSBbYEVycm9yOjpJbnZhbGlkVW53aW5kVGVybXNgXSDigJQgYFJlcGFpZEJ5RGF0AAAAEmNhbmNlbF93aXRoX3Vud2luZAAAAAAAAQAAAAAAAAAGdW53aW5kAAAAAAfQAAAAC1Vud2luZFRlcm1zAAAAAAEAAAPpAAAAAgAAB9AAAAAFRXJyb3IAAAA=",
        "AAAAAAAAAI5SZXR1cm5zIHRoZSBjb25maWd1cmVkIFtgQXJiaXRlckNvbmZpZ2BdLCBpZiBgY29uZmlndXJlX2FyYml0cmF0aW9uYCBoYXMgcnVuICgjNDQ2KS4KCk5vIGF1dGggcmVxdWlyZWQg4oCUIHJlYWQtb25seSB2aWV3LCBjYWxsYWJsZSBieSBhbnlvbmUuAAAAAAASZ2V0X2FyYml0ZXJfY29uZmlnAAAAAAAAAAAAAQAAA+kAAAPoAAAH0AAAAA1BcmJpdGVyQ29uZmlnAAAAAAAH0AAAAAVFcnJvcgAAAA==",
        "AAAAAAAABABBZHZhbmNlMlJlbGVhc2VkIC0+IFJlYWR5Rm9yRGVsaXZlcnkuIFRoZSBjb29wZXJhdGl2ZSBzaWduYWxpbmcKInNldHRpbmcgb3V0IGZvciBkZWxpdmVyeSIg4oCUIG9wZW5zIHRoZSByZW1haW5kZXItcGF5bWVudCB3aW5kb3cKKGByZW1haW5kZXJfd2luZG93X3NlY3NgIGZyb20gbm93KS4gQXV0aC1nYXRlZCwgdW5saWtlCmByZWxlYXNlX2FkdmFuY2VfKmA6IHRoaXMgb25lIGhhcyByZWFsIHN0YWtlcyBmb3IgdGhlIGJ1eWVyIChpdApzdGFydHMgdGhlIGNsb2NrIHRoYXQgY2FuIGVuZCBpbiBgRGVmYXVsdGVkYCksIHNvIGl0IHNob3VsZG4ndCBiZQp0cmlnZ2VyYWJsZSBieSBqdXN0IGFueW9uZS4KCioqQSB6ZXJvIHJlbWFpbmRlciBpcyBmdW5kZWQgaGVyZSwgbm90IGJ5IGEgdG9rZW4gdHJhbnNmZXIgKCMyNzUpLioqCmBsb2NrYCBlc2Nyb3dzIGBhZHZhbmNlMV9icHMgKyBhZHZhbmNlMl9icHNgIG9mIGB0b3RhbF9hbW91bnRgIGFuZApgZnVuZF9yZW1haW5kZXJgIGVzY3Jvd3MgdGhlIHJlc3Q7IHdoZW4gYW4gYWR2YW5jZSBzcGxpdCBzdW1zIHRvCmV4YWN0bHkgMTAgMDAwIGJwcyB0aGUgZGVwb3NpdCAqaXMqIGB0b3RhbF9hbW91bnRgLCBzbyB0aGVyZSBpcyBubwpyZW1haW5kZXIgdG8gc2VuZC4gUmVxdWlyaW5nIGBmdW5kX3JlbWFpbmRlcmAgYW55d2F5IHdvdWxkIGxldCBhCmZ1bGx5LXByZXBhaWQgYnV5ZXIgYmUgbWFya2VkIGBEZWZhdWx0ZWRgIOKAlCBhbmQgbG9zZSB0aGUgd2hvbGUKZGVwb3NpdCB0byB0aGUgY29vcGVyYXRpdmUg4oCUIGJ5IG5vdCBtYWtpbmcgYSBjYWxsIHRoYXQgbW92ZXMgemVybwp0b2tlbnMgYmVmb3JlIGByZW1haW5kZXJfZGVhZGxpbmVgLiBTbyB3aGVuIHRoZSByZW1haW5kZXIgaXMgemVybywKdGhpcyBjYWxsIHNldHMgYHJlbWFpbmRlcl9mdW5kZWRgIGl0c2VsZiwgd2hpY2gga2VlcHMKYGV4cGlyZV9yZW1haW5kZXJfd2luZG93YCdzIGJ1eWVyLWRlZmF1bHQgKGBSZW1haW5kZXJBbHJlYWR5RnVuZGVkYCkKYW5kIGBjb25maXJtX2RlbGl2ZXJ5YCdzAAAAEnJlYWR5X2Zvcl9kZWxpdmVyeQAAAAAAAAAAAAEAAAPpAAAAAgAAB9AAAAAFRXJyb3IAAAA=",
        "AAAAAAAAAbtBZGRzIGBjYW5kaWRhdGVgIHRvIHRoZSBsaXN0IG9mIGFkZHJlc3NlcyBgdHJhbnNmZXJfYnV5ZXJgIG1heSBtb3ZlCnRoZSBidXllciBwb3NpdGlvbiB0bywgb3IgcmVtb3ZlcyBpdCAoIzQzNCkuCgoqKkF1dGgqKjogY29vcGVyYXRpdmUgKGBjb29wZXJhdGl2ZS5yZXF1aXJlX2F1dGgoKWApLgoqKlByZWNvbmRpdGlvbioqOiBgRHJhZnRgIHRocm91Z2ggYFJlYWR5Rm9yRGVsaXZlcnlgLCBvciBgRGlzcHV0ZWRgLgoqKlN0YXRlIGNoYW5nZXMqKjogbm9uZSB0byB0aGUgY29tbWl0bWVudC4gRW1pdHMgW2BCdXllckFwcHJvdmFsU2V0YF0uCgojIEVycm9ycwoKLSBbYEVycm9yOjpOb3RJbml0aWFsaXplZGBdIOKAlCBgaW5pdGlhbGl6ZWAgaGFzIG5vdCBydW4geWV0LgotIFtgRXJyb3I6OkludmFsaWRTdGF0ZWBdIOKAlCB0aGUgcG9zaXRpb24gY2FuIG5vIGxvbmdlciBtb3ZlLgAAAAASc2V0X2J1eWVyX2FwcHJvdmFsAAAAAAACAAAAAAAAAAljYW5kaWRhdGUAAAAAAAATAAAAAAAAAAhhcHByb3ZlZAAAAAEAAAABAAAD6QAAAAIAAAfQAAAABUVycm9yAAAA",
        "AAAAAAAABABBZ3JlZXMgYSBvbmUtdGltZSBtYW51YWwgZmFsbGJhY2sgRlggcmF0ZSB3aXRoIGFsbCB0aHJlZSBuYW1lZApwYXJ0aWVzICgjNDIyKS4gVXNhYmxlIG9ubHkgZnJvbSBgU3RhdHVzOjpEZWxpdmVyZWRgLCBvbmx5IGFmdGVyIHRoZQpmYWxsYmFjayBncmFjZSBwZXJpb2QgaGFzIHN0cmljdGx5IHBhc3NlZCB3aXRoIG5vIGZyZXNoIHF1b3RlLCBhbmQKb25seSB3aGVuIG5vIGZhbGxiYWNrIHJhdGUgaGFzIGJlZW4gYWdyZWVkIHlldC4gUmVxdWlyZXMgYnV5ZXIsCmNvb3BlcmF0aXZlLCAqKmFuZCoqIHdhcmVob3VzZSBvcGVyYXRvciB0byBjby1zaWduIChkZWR1cGxpY2F0ZWQgdmlhCmByZXF1aXJlX29uY2VfZWFjaGApIOKAlCB0aGlzIGlzIHVuYW5pbW91cyB0aHJlZS1wYXJ0eSBjb25zZW50LiBSZWNvcmRzIHRoZSByYXRlIGFuZCB0aGUgb2ZmLWNoYWluIHJlZmVyZW5jZQpoYXNoIChlLmcuIGEgQ0JOIHB1Ymxpc2hlZC1yYXRlIGhhc2gpLCB0aGVuIGVtaXRzIGBGYWxsYmFja1JhdGVBZ3JlZWRgLgoKVGhlIGFncmVlZCByYXRlIGlzIG9uZS10aW1lOiBgc2V0dGxlYCBtYXkgY29uc3VtZSBpdCBleGFjdGx5IG9uY2UsCmFuZCBvbmx5IHdoZW4gYSBsaXZlIG9yYWNsZSBxdW90ZSBpcyB1bmF2YWlsYWJsZSAoYCFwZWdfb2tgIGZyb20KYGdldF9meF9oZWFsdGhgKS4gSXQgY2FuIG5ldmVyIG92ZXJyaWRlIGEgZnJlc2ggb3JhY2xlIHJhdGUuCgojIEVycm9ycwoKLSBbYEVycm9yOjpJbnZhbGlkU3RhdGVgXSDigJQgY29tbWl0bWVudCBpcyBub3QgaW4gYERlbGl2ZXJlZGAuCi0gW2BFcnJvcjo6RmFsbGJhY2tHcmFjZU5vdFBhc3NlZGBdIOKAlCB0aGUgZ3JhY2UgcGVyaW9kIHNpbmNlIHRoZSBsYXN0CmZhaWxlZCBvcmFjbGUgcHJvYmUgaGFzIG5vdCBzdHJpY3RseSBwYXNzZWQuCi0gW2BFcnJvcjo6RnJlc2hPcmFjbGVBdmFpbGFibGVgXSDigJQgYGdldF9meF9oZWFsdGhgIHJlcG9ydHMgYHBlZ19va2AsCnNvIGEgbGl2ZSBxdW90ZSBpcyBzdGlsbCB1c2FibGUgYW5kIHRoZSBmYWxsYmFjayBpcyBuAAAAE2FncmVlX2ZhbGxiYWNrX3JhdGUAAAAAAgAAAAAAAAAEcmF0ZQAAAAsAAAAAAAAAD3NvdXJjZV9yZWZfaGFzaAAAAAPuAAAAIAAAAAEAAAPpAAAAAgAAB9AAAAAFRXJyb3IAAAA=",
        "AAAAAAAAATBUaGUgY29tbWl0dGVkIG1lbWJlciB3YWxsZXQgbGlzdCwgaWYgYHNldF9hbGxvY2F0aW9uX3Jvb3RgIGhhcyBydW4uCgpBIGNsaWVudCBidWlsZGluZyBhIGNsYWltIHJlYWRzIHRoaXMgYW5kIGNoZWNrcyBpdCBhZ2FpbnN0IHRoZSBtZW1iZXIKbGlzdCB0aGUgQVBJIHNlcnZlcywgc28gYSB3cm9uZyBvciBjb21wcm9taXNlZCBsaXN0IGlzIGRldGVjdGVkIGJlZm9yZQphbnl0aGluZyBpcyBzaWduZWQgKGBkb2NzL3RyYW5zcGFyZW5jeS1sYWRkZXIubWRgIMKnMTIpLgoKTm8gYXV0aCByZXF1aXJlZCDigJQgcmVhZC1vbmx5IHZpZXcuAAAAE2dldF9hbGxvY2F0aW9uX3Jvb3QAAAAAAAAAAAEAAAPpAAAD6AAAB9AAAAAUQWxsb2NhdGlvbkNvbW1pdG1lbnQAAAfQAAAABUVycm9yAAAA",
        "AAAAAAAAAc5ObyBhdXRoIHJlcXVpcmVkIOKAlCB0aGUgdmVyc2lvbmVkIHJlYWQgbW9kZWwgKCMyNTYpLgoKU2FtZSBzdGF0ZSBhcyBgZ2V0X2NvbW1pdG1lbnRgLCByZXNoYXBlZCBpbnRvIFtgQ29tbWl0bWVudFZpZXdgXSB3aXRoCmFuIGV4cGxpY2l0IGBzY2hlbWFfdmVyc2lvbmAgYW5kIHNlbWFudGljIHN1Yi1zdHJ1Y3RzLCBzbyBhIGZpZWxkIGFkZGVkCnRvIGBDb21taXRtZW50YCBmb3Igc3RvcmFnZSByZWFzb25zIGRvZXMgbm90IGNoYW5nZSB0aGUgY2xpZW50LWZhY2luZwpBQkkuIGBmeC5jb25maWd1cmVkYCBpcyByZWFkIGZyb20gdGhlIHNhbWUgaW5zdGFuY2Utc3RvcmFnZSBlbnRyeSB0aGF0CmdhdGVzIHNldHRsZW1lbnQncyBGWCBwYXRoLCBzbyBhIGNhbGxlciBjYW4gZGlzdGluZ3Vpc2ggIm5vIG9yYWNsZSIKZnJvbSAib3JhY2xlIHJlc29sdmVkIHdpdGggemVyb3MiIHdpdGhvdXQgYSBzZWNvbmQgY2FsbC4AAAAAABNnZXRfY29tbWl0bWVudF92aWV3AAAAAAAAAAABAAAD6QAAB9AAAAAOQ29tbWl0bWVudFZpZXcAAAAAB9AAAAAFRXJyb3IAAAA=",
        "AAAAAAAAANdSZXR1cm5zIHRoZSBhY3RpdmUgZGlzcHV0ZSdzIG1ldGFkYXRhIChgcmVhc29uYCwgYGVzY2FsYXRpb25fZGVhZGxpbmVgLApgZXNjYWxhdGVkYCksIG9yIGBOb25lYCB3aGVuIHRoZSBjb21taXRtZW50IGlzIG5vdCBjdXJyZW50bHkgYERpc3B1dGVkYAooIzQ0NCwgIzQ0OSkuCgpObyBhdXRoIHJlcXVpcmVkIOKAlCByZWFkLW9ubHkgdmlldywgY2FsbGFibGUgYnkgYW55b25lLgAAAAATZ2V0X2Rpc3B1dGVfY29udGV4dAAAAAAAAAAAAQAAA+kAAAPoAAAH0AAAAA5EaXNwdXRlQ29udGV4dAAAAAAH0AAAAAVFcnJvcgAAAA==",
        "AAAAAAAAAF9UaGUgY29uZmlndXJlZCBtZW1iZXItdW5pcXVlbmVzcyByZWdpc3RyeSwgaWYgYW55ICgjMzkxKS4KCk5vIGF1dGggcmVxdWlyZWQg4oCUIHJlYWQtb25seSB2aWV3LgAAAAATZ2V0X21lbWJlcl9yZWdpc3RyeQAAAAAAAAAAAQAAA+kAAAPoAAAAEwAAB9AAAAAFRXJyb3IAAAA=",
        "AAAAAAAAAMhSZXR1cm5zIHRoZSBzZXR0bGVkIHByZWRlY2Vzc29yIGVzY3JvdyBhZGRyZXNzIHJlY29yZGVkIGJ5CmBpbml0aWFsaXplX3JvbGxvdmVyYCwgb3IgYE5vbmVgIGZvciBhIGZpcnN0LXNlYXNvbiAvIHN0YW5kYWxvbmUKY29tbWl0bWVudCAoIzQ1MCkuCgpObyBhdXRoIHJlcXVpcmVkIOKAlCByZWFkLW9ubHkgdmlldywgY2FsbGFibGUgYnkgYW55b25lLgAAABNnZXRfcHJldmlvdXNfZXNjcm93AAAAAAAAAAABAAAD6QAAA+gAAAATAAAH0AAAAAVFcnJvcgAAAA==",
        "AAAAAAAAAWBObyBhdXRoIHJlcXVpcmVkIOKAlCByZWFkLW9ubHkgdmlldywgY2FsbGFibGUgYnkgYW55b25lLgoKV2hhdCB0aGUgY29vcGVyYXRpdmUgaGFzIGJlZW4gcGFpZCBhbmQgY2FuIHN0aWxsIGJlIHBhaWQsIGFzIGEgcmFuZ2UKKCM0MzMpLiBTZWUgW2BSZWNlaXZhYmxlYF0gZm9yIHdoYXQgdGhlIGJvdW5kcyBwcm9taXNlLiBSZWFkcyBvbmx5CnRoaXMgY29udHJhY3QncyBzdG9yYWdlIGFuZCB0aGUgbGVkZ2VyIGNsb2NrOyBpdCBuZXZlciBjYWxscyB0aGUKb3JhY2xlIG9yIHRoZSB0b2tlbi4KCiMgRXJyb3JzCgotIFtgRXJyb3I6Ok5vdEluaXRpYWxpemVkYF0g4oCUIGBpbml0aWFsaXplYCBoYXMgbm90IHJ1biB5ZXQuAAAAE2dldF9yZWNlaXZhYmxlX3ZpZXcAAAAAAAAAAAEAAAPpAAAH0AAAAApSZWNlaXZhYmxlAAAAAAfQAAAABUVycm9yAAAA",
        "AAAAAAAAA6VDcmVhdGVzIGEgbmV3IHNlYXNvbidzIGNvbW1pdG1lbnQgaW4gYERyYWZ0YCBsaW5rZWQgdG8gYSBzZXR0bGVkCnByZWRlY2Vzc29yIGVzY3JvdyAoIzQ1MCkuIE5vIGZ1bmRzIG1vdmUgeWV0LgoKVmVyaWZpZXMgb24tY2hhaW4gdGhhdCBgcHJldmlvdXNfZXNjcm93YCBpcyBhbiBpbml0aWFsaXplZCBjb21taXRtZW50CmluIHRlcm1pbmFsIGBTdGF0dXM6OlNldHRsZWRgIHdob3NlIGBidXllcmAgYW5kIGBjb29wZXJhdGl2ZWAgbWF0Y2ggdGhlCnJvbGxvdmVyIHBhcnRpZXMsIHJlY29yZHMgYENvbW1pdG1lbnQ6OnByZXZpb3VzX2VzY3JvdyA9IFNvbWUocHJldmlvdXNfZXNjcm93KWAsCmFuZCBlbWl0cyBbYEVzY3Jvd1JvbGxlZE92ZXJgXSBsaW5raW5nIHRoZSBuZXcgaW5zdGFuY2UgdG8gaXRzIHByZWRlY2Vzc29yLgoKKipBdXRoKio6IHJlcXVpcmVzIGJvdGggYGJ1eWVyYCBhbmQgYGNvb3BlcmF0aXZlYCBjb25zZW50CihgcmVxdWlyZV9vbmNlX2VhY2goJlsmYnV5ZXIsICZjb29wZXJhdGl2ZV0pYCkuCgojIEVycm9ycwoKLSBbYEVycm9yOjpBbHJlYWR5SW5pdGlhbGl6ZWRgXSDigJQgY2FsbGVkIG9uIGFuIGFscmVhZHktaW5pdGlhbGl6ZWQgaW5zdGFuY2UuCi0gW2BFcnJvcjo6UHJlZGVjZXNzb3JOb3RTZXR0bGVkYF0g4oCUIGBwcmV2aW91c19lc2Nyb3dgIGlzIHNlbGYtcmVmZXJlbnRpYWwsCnVuaW5pdGlhbGl6ZWQsIHVucmVhY2hhYmxlLCBvciBub3QgaW4gYFN0YXR1czo6U2V0dGxlZGAuCi0gW2BFcnJvcjo6Um9sbG92ZXJQYXJ0eU1pc21hdGNoYF0g4oCUIGBidXllcmAgb3IgYGNvb3BlcmF0aXZlYCBkb2VzIG5vdCBtYXRjaAp0aGUgc2V0dGxlZCBwcmVkZWNlc3NvciBjb21taXRtZW50LgotIEFsbCB0ZXJtIGFuZCBvcmFjbGUgdmFsaWRhdGlvbiBlcnJvcnMgZG9jdW1lbnRlZCBvbiBbYFNlbGY6OmluaXRpYWxpemVgXS4AAAAAAAATaW5pdGlhbGl6ZV9yb2xsb3ZlcgAAAAAHAAAAAAAAAA9wcmV2aW91c19lc2Nyb3cAAAAAEwAAAAAAAAAFYnV5ZXIAAAAAAAATAAAAAAAAAAtjb29wZXJhdGl2ZQAAAAATAAAAAAAAABJ3YXJlaG91c2Vfb3BlcmF0b3IAAAAAABMAAAAAAAAABXRva2VuAAAAAAAAEwAAAAAAAAAFdGVybXMAAAAAAAfQAAAAD0NvbW1pdG1lbnRUZXJtcwAAAAAAAAAADW9yYWNsZV9jb25maWcAAAAAAAPoAAAH0AAAAAxPcmFjbGVDb25maWcAAAABAAAD6QAAAAIAAAfQAAAABUVycm9yAAAA",
        "AAAAAAAABABDb21taXQgdG8gdGhlIG1lbWJlciB3YWxsZXQgbGlzdCBzbyBtZW1iZXJzIGNhbiBjbGFpbSB0aGVpciBvd24gc2hhcmVzCihUcmFuc3BhcmVuY3kgTGFkZGVyIFJ1bmcgMjsgYGRvY3MvdHJhbnNwYXJlbmN5LWxhZGRlci5tZGAgwqc1KS4KCmByb290YCBpcyB0aGUgTWVya2xlIHJvb3Qgb3ZlciB0aGUgc29ydGVkIG1lbWJlciBsZWF2ZXMsIGVhY2gKYHNoYTI1NigweDAwIHx8IG1lbWJlcl9oYXNoIHx8IGJlMzIoc2hhcmVfYnBzKSB8fCB3YWxsZXRfeGRyKWAg4oCUIHNlZQpbYGFsbG9jYXRpb25fbGVhZmBdLiBXaXRoIGEgcm9vdCBzZXQsIGBzZXR0bGVgIGhvbGRzIGJhY2sKYHRvdGFsX3NoYXJlX2Jwc2Agb2YgdGhlIGNvb3BlcmF0aXZlIHBheW1lbnQgYXMgYSBjbGFpbWFibGUgcG9vbCBhbmQKZWFjaCBtZW1iZXIgcHVsbHMgdGhlaXIgc2hhcmUgd2l0aCBbYFNlbGY6OmNsYWltX3NoYXJlYF0uIFdpdGhvdXQgb25lLApzZXR0bGVtZW50IGlzIHVuY2hhbmdlZDogb25lIGx1bXAgc3VtIHRvIHRoZSBjb29wZXJhdGl2ZSwgUnVuZyAxLgoKUmVxdWlyZXMgYHNldF9hbGxvY2F0aW9uYCB0byBoYXZlIHJ1biDigJQgdGhlIHJvb3QgY29tbWl0cyB0byB0aGUgc2FtZQptZW1iZXJzLCBhbmQgYHRvdGFsX3NoYXJlX2Jwc2AgaXMgY29waWVkIGZyb20gdGhlIHJlY29yZGVkIGFsbG9jYXRpb24Kc28gYHNldHRsZWAgbmV2ZXIgaGFzIHRvIHJlLXJlYWQgdGhlIG1lbWJlciBsaXN0LgoKYERyYWZ0YCBvbmx5LCBjb29wZXJhdGl2ZS1nYXRlZCAoaXQgY29tbWl0cyB0aGUgY29vcGVyYXRpdmUncyBvd24KbWVtYmVyc2hpcCBkYXRhLCBsaWtlIGBzZXRfYWxsb2NhdGlvbmApLCBhbmQgaW1tdXRhYmxlIG9uY2Ugc2V0LgoKT25seSBvbiBhIGNvbW1pdG1lbnQgdGhhdCBhZ3JlZWQgYFBheW91dFJ1bmc6Ok1lbWJlckNsYWltc2Agb3IKYERpcmVjdEJ5RGVmYXVsdGAgYXQgYGluaXRpYWxpemVgICgjMzc4KTsgYFBheW91dFJ1bmdNaXNtYXRjaGAKb3RoZXJ3aXNlLiBUaG9zZSBydW5ncyBjYW5ub3QgYGxvY2tgIHdpAAAAE3NldF9hbGxvY2F0aW9uX3Jvb3QAAAAAAQAAAAAAAAAEcm9vdAAAA+4AAAAgAAAAAQAAA+kAAAACAAAH0AAAAAVFcnJvcgAAAA==",
        "AAAAAAAAAltBZ3JlZSB0aGUgbWVtYmVyLXVuaXF1ZW5lc3MgcmVnaXN0cnkgdGhpcyBjb21taXRtZW50IHJlcG9ydHMgdG8KKCMzOTEsIFBSRCDCpzE2LjMpLgoKV2l0aCBhIHJlZ2lzdHJ5IGNvbmZpZ3VyZWQsIGBzZXRfYWxsb2NhdGlvbmAgcmVnaXN0ZXJzIGV2ZXJ5IG1lbWJlcgphZ2FpbnN0IGl0IGFuZCBpcyByZWZ1c2VkIGlmIGFueSBvZiB0aGVtIGlzIGFscmVhZHkgY291bnRlZCBieSBhbm90aGVyCmxpdmUgY29tbWl0bWVudCDigJQgdGhlIGNyb3NzLWNvbnRyYWN0IHVuaXF1ZW5lc3MgY2hlY2sgUFJEIMKnMTYuMyBhc2tzCmZvci4gV2l0aG91dCBvbmUsIG5vdGhpbmcgY2hhbmdlczogdGhlIGFsbG9jYXRpb24gaXMgcmVjb3JkZWQgZXhhY3RseQphcyBiZWZvcmUsIHdoaWNoIGlzIHRoZSBSdW5nIDEgYmVoYXZpb3VyIGV2ZXJ5IGV4aXN0aW5nIGNvbW1pdG1lbnQgaGFzLgoKYERyYWZ0YCBvbmx5LCBidXllciArIGNvb3BlcmF0aXZlIGNvbnNlbnQsIGFuZCBpbW11dGFibGUgb25jZSBzZXQ6CnJlcG9pbnRpbmcgaXQgbWlkLWNvbW1pdG1lbnQgd291bGQgc3RyYW5kIGV2ZXJ5IG1lbWJlciBhbHJlYWR5CnJlZ2lzdGVyZWQgdW5kZXIgdGhlIG9sZCByZWdpc3RyeS4AAAAAE3NldF9tZW1iZXJfcmVnaXN0cnkAAAAAAQAAAAAAAAAIcmVnaXN0cnkAAAATAAAAAQAAA+kAAAACAAAH0AAAAAVFcnJvcgAAAA==",
        "AAAAAAAAA8NTZXR0bGVzIHRoZSBjb21taXRtZW50IHdpdGggb3B0aW9uYWwgbXVsdGktYXNzZXQgc3dhcCAoIzQyMykuCgpXaGVuIGBwYXlvdXRfYXNzZXRgIGlzIGBTb21lYCwgdGhlIGNvb3BlcmF0aXZlJ3Mgc2hhcmUgaXMgcm91dGVkCnRocm91Z2ggdGhlIGNvbmZpZ3VyZWQgc3dhcCByb3V0ZXIgaW50byB0aGF0IGFzc2V0LCBzdWJqZWN0IHRvCmBtYXhfc2xpcHBhZ2VfYnBzYC4gSWYgdGhlIHN3YXAgd291bGQgYnJlYWNoIHNsaXBwYWdlIG9yIHRoZSByb3V0ZXIKY2Fubm90IGFuc3dlciwgYHNldHRsZV93aXRoX29wdGlvbnNgIGZhbGxzIGJhY2sgdG8gcGF5aW5nIHRoZQpjb29wZXJhdGl2ZSBpbiB0aGUgZXNjcm93IHRva2VuIGFuZCBlbWl0cyBgU3dhcEZlbGxCYWNrVG9Ub2tlbmAuCldoZW4gYHBheW91dF9hc3NldGAgaXMgYE5vbmVgICh0aGUgZGVmYXVsdCksIGJlaGF2aW91ciBpcyB1bmNoYW5nZWQ6CmJvdGggbGVncyBwYXkgaW4gdGhlIGVzY3JvdyB0b2tlbi4KCmBtYXhfc2xpcHBhZ2VfYnBzYCBpcyBpbiBiYXNpcyBwb2ludHMgb2YgdGhlIGV4cGVjdGVkIHN3YXAgb3V0cHV0CigwID0gZXhhY3QgbWF0Y2ggcmVxdWlyZWQsIDEwXzAwMCA9IG5vIGVmZmVjdGl2ZSBib3VuZCkuIERlZmF1bHRzIHRvCjAgd2hlbiBub3Qgc3VwcGxpZWQuCgpQZXJtaXNzaW9ubGVzcyDigJQgbm8gYXV0aCByZXF1aXJlZDogdGhlIHN3YXAgdXNlcyBvbmx5IGFscmVhZHktcmVjb3JkZWQKc2V0dGxlbWVudCBzdGF0ZSBhbmQgcm91dGVyIGNvbmZpZ3VyYXRpb24uCgojIEVycm9ycwoKLSBBbGwgW2BjYW5fc2V0dGxlYF0gZXJyb3JzLgotIFtgRXJyb3I6OkludmFsaWRTbGlwcGFnZUJwc2BdIOKAlCBgbWF4X3NsaXBwYWdlX2JwcyA+IDEwXzAwMGAuCi0gW2BFcnJvcjo6U3dhcE5vdENvbmZpZ3VyZWRgXSDigJQgYHBheW91dF9hc3NldGAgaXMgYFNvbWVgIGJ1dCBubwpgUm91dGVyQ29uZmlnYCBpcyByZWNvcmRlZC4AAAAAE3NldHRsZV93aXRoX29wdGlvbnMAAAAAAgAAAAAAAAAMcGF5b3V0X2Fzc2V0AAAD6AAAABMAAAAAAAAAEG1heF9zbGlwcGFnZV9icHMAAAPoAAAABAAAAAEAAAPpAAAAAgAAB9AAAAAFRXJyb3IAAAA=",
        "AAAAAAAABABGb3JmZWl0cyBhbiBhYnNlbnQgYXJiaXRlcidzIG5vLXNob3cgYm9uZCBvbmNlIGBydWxpbmdfZGVhZGxpbmVgIGhhcwpzdHJpY3RseSBwYXNzZWQgKGBub3cgPiBydWxpbmdfZGVhZGxpbmVgKSAoIzQ0NikuCgpSZWZ1bmRzIGVhY2ggcGFydHkncyBwYWlkIGFyYml0cmF0aW9uIGZlZSBpbiBmdWxsIGFuZCBzcGxpdHMgdGhlCmFyYml0ZXIncyBib25kIDUwLzUwIGJldHdlZW4gdGhlIGJ1eWVyIGFuZCBjb29wZXJhdGl2ZQooYGNvb3BlcmF0aXZlX2JvbmQgPSBib25kX2hlbGQgLyAyYCwgYGJ1eWVyX2JvbmQgPSBib25kX2hlbGQgLSBjb29wZXJhdGl2ZV9ib25kYCwKc28gZXZlcnkgYm9uZCBzdHJvb3AgaXMgc3RyaWN0bHkgY29uc2VydmVkKS4gQ2xlYXJzIGFyYml0cmF0aW9uIHN0YXRlCndoaWxlIGxlYXZpbmcgdGhlIGNvbW1pdG1lbnQgaW4gYFN0YXR1czo6RGlzcHV0ZWRgIHNvIHRoZSBwYXJ0aWVzIGNhbgpzZXR0bGUgdmlhIGByZXNvbHZlX2Rpc3B1dGVfc3BsaXRgLCB1bmFuaW1vdXNseSByZXN1bWUgdmlhCmByZXNvbHZlX2Rpc3B1dGVgLCBvciBsZXQgYGV4cGlyZV9kaXNwdXRlX3dpbmRvd2AgcmVzdG9yZSB0aGUKcHJlLWRpc3B1dGUgc3RhdHVzLgoKKipBdXRoKio6IG5vbmUg4oCUIHBlcm1pc3Npb25sZXNzLgoqKlByZWNvbmRpdGlvbioqOiBjb21taXRtZW50IG11c3QgYmUgaW4gYERpc3B1dGVkYCwgYXJiaXRyYXRpb24KYWNjZXB0ZWQgKGBBcmJpdHJhdGlvblBoYXNlOjpBY2NlcHRlZGApLCBhbmQgYG5vdyA+IHJ1bGluZ19kZWFkbGluZWAuCgojIEVycm9ycwoKLSBbYEVycm9yOjpOb3RJbml0aWFsaXplZGBdIOKAlCBgaW5pdGlhbGl6ZWAgaGFzIG5vdCBydW4geWV0LgotIFtgRXJyb3I6OkludmFsaWRTdGF0ZWBdIOKAlCBjb21taXRtZW50IGlzIG5vdCBpbiBgRGlzcHV0ZWRgLgotIFtgRXJyb3I6OkFyYml0ZXJOb3RDb25maWd1cmVkYF0g4oCUIG5vIGBBcmJpdGVyQ29uZmlnYCB3YXMgc2V0LgotIFtgRXJyb3I6OkFyYml0cmF0aW9uTm90QWNjZXB0ZWRgXSDigJQgYXJiaXRlciBoAAAAFGZvcmZlaXRfYXJiaXRlcl9ib25kAAAAAAAAAAEAAAPpAAAAAgAAB9AAAAAFRXJyb3IAAAA=",
        "AAAAAAAAAMFSZXR1cm5zIGFsbCBkaXNwdXRlIGV2aWRlbmNlIGRpZ2VzdHMgYW5jaG9yZWQgb24gY2hhaW4gZm9yIHRoaXMKY29tbWl0bWVudCAoIzQ0NSkuIFJldHVybnMgYW4gZW1wdHkgdmVjdG9yIGlmIG5vbmUgaGF2ZSBiZWVuIGFkZGVkIHlldC4KCk5vIGF1dGggcmVxdWlyZWQg4oCUIHJlYWQtb25seSB2aWV3LCBjYWxsYWJsZSBieSBhbnlvbmUuAAAAAAAAFGdldF9kaXNwdXRlX2V2aWRlbmNlAAAAAAAAAAEAAAPpAAAD6gAAB9AAAAAPRGlzcHV0ZUV2aWRlbmNlAAAAB9AAAAAFRXJyb3IAAAA=",
        "AAAAAAAAAP1UaGUgaW5kZXggdmFsdWUgc25hcHNob3R0ZWQgYXQgYGxvY2tgLCBpZiBhbnkgKCM0NTUpLiBgTm9uZWAgd2hlbiBubwpwcmljZSBpbmRleCBpcyBjb25maWd1cmVkIG9yIHRoZSBmZWVkIHdhcyBzdGFsZS9taXNzaW5nIGF0IGxvY2sgdGltZSDigJQKaW4gd2hpY2ggY2FzZSBgc2V0dGxlYCBmYWxscyBiYWNrIHRvIHRoZSBmaXhlZCBwcmljZS4KCk5vIGF1dGggcmVxdWlyZWQg4oCUIHJlYWQtb25seSB2aWV3LCBjYWxsYWJsZSBieSBhbnlvbmUuAAAAAAAAFGdldF9wcmljZV9pbmRleF9iYXNlAAAAAAAAAAEAAAPpAAAD6AAAAAsAAAfQAAAABUVycm9yAAAA",
        "AAAAAAAABABQUkQgwqc0LjIgb3B0aW9uIChiKSwgdGhlIGFjdHVhbCBjb252ZXJzaW9uIHN0ZXA6IHJlYWRzIGEgZnJlc2gKb3JhY2xlIHJhdGUsIHJlcHJpY2VzIGBvcmFjbGVfY29uZmlnLmRlbm9taW5hdGVkX2Ftb3VudGAgKGFkanVzdGVkCmJ5IGBzZXR0bGVtZW50X2Jwc2AsIHNhbWUgc2hvcnRmYWxsL2dyYWRlIG1hdGggYHNldHRsZWAgaXRzZWxmCnVzZXMpIGludG8gdGhlIHNldHRsZW1lbnQgdG9rZW4sIGFuZCBjb21wYXJlcyB0aGF0IGFnYWluc3Qgd2hhdCdzCmFjdHVhbGx5IGVzY3Jvd2VkLiBXaGF0ZXZlciBnYXAgcmVtYWlucyDigJQgdGhlIGJ1eWVyJ3MgRlggcmlzaywKbWFkZSBjb25jcmV0ZSDigJQgYmVjb21lcyBgZnhfc2hvcnRmYWxsX2Ftb3VudGAgZm9yIGBmdW5kX2Z4X3Nob3J0ZmFsbGAKdG8gY29sbGVjdC4KCldvcmtlZCBleGFtcGxlLCB1c2luZyB0aGlzIHNlc3Npb24ncyBsaXZlLXRlc3RlZCBudW1iZXJzOiBhIGRlYWwKd29ydGggMSwwMDAsMDAwIE5HTiAoYGRlbm9taW5hdGVkX2Ftb3VudCA9IDEwXzAwMF8wMDBfMDAwXzAwMGAgYXQKdGhlIDctZGVjaW1hbCBjb252ZW50aW9uKSwgZnVsbHkgZGVsaXZlcmVkIGF0IGZ1bGwgZ3JhZGUKKGBzZXR0bGVtZW50X2JwcyA9IDEwXzAwMGApLCBSZWZsZWN0b3IgcXVvdGluZyBgcHJpY2UgPQo2Nl83MDBfMDAwXzAwMGAgYXQgYGRlY2ltYWxzID0gMTRgICjiiYgxIE5HTiA9IDAuMDAwNjY3IFVTRCwgaS5lLgriiYgxLDUwMCBOR04vVVNEKTogYG5nbl9vd2VkID0gMTBfMDAwXzAwMF8wMDBfMDAwYCAodW5jaGFuZ2VkLCBmdWxsCmJwcyksIGBmeF9hZGp1c3RlZF90b3RhbCA9IDEwXzAwMF8wMDBfMDAwXzAwMCAqIDY2XzcwMF8wMDBfMDAwIC8KMTBeMTQgPSA2XzY3MF8wMDBfMDAwYCDigJQgNjY3IFVTREMsIG1hdGNoaW5nIOKCpjEsMDAwLDAwMCBhdAriiYgxLDUwMCBOR04vVVNEIGJ5IGhhbmQuIElmIGB0b3RhbF9hbW91bnRgIGhhZCBiZWVuIGZ1bmRlZAphc3N1bWluZyBhIHNsaWdodGx5IGJldHRlciByYXRlLCBlc2Nyb3cgbWlnaHQgaG9sAAAAFHJlc29sdmVfZnhfc2hvcnRmYWxsAAAAAAAAAAEAAAPpAAAAAgAAB9AAAAAFRXJyb3IAAAA=",
        "AAAAAAAAA4ZDb25maWd1cmVzIG9wdGlvbmFsIG9uLWNoYWluIGFyYml0cmF0aW9uIHBhcmFtZXRlcnMgKGBhcmJpdGVyYCwgZmVlLApidXllci9jb29wZXJhdGl2ZSBmZWUgc3BsaXQsIG5vLXNob3cgYm9uZCwgYW5kIHJ1bGluZyB3aW5kb3cpIG9uY2UgaW4KYFN0YXR1czo6RHJhZnRgIGJlZm9yZSBmdW5kcyBhcmUgbG9ja2VkICgjNDQ2KS4KCk9uZS10aW1lIGFuZCBpbW11dGFibGUgb25jZSByZWNvcmRlZC4gQ29tbWl0bWVudHMgdGhhdCBkbyBub3QgY2FsbAp0aGlzIG9wZXJhdGUgd2l0aG91dCBhbiBhcmJpdGVyIGFuZCBwYXkgemVybyBhcmJpdHJhdGlvbiBzdG9yYWdlIGNvc3QuCgoqKkF1dGgqKjogYnV5ZXIgYW5kIGNvb3BlcmF0aXZlIChgcmVxdWlyZV9vbmNlX2VhY2goJlsmYy5idXllciwgJmMuY29vcGVyYXRpdmVdKWApLgoqKlByZWNvbmRpdGlvbioqOiBjb21taXRtZW50IG11c3QgYmUgaW4gYERyYWZ0YCwgYXJiaXRyYXRpb24gbm90IHlldApjb25maWd1cmVkLCBhbmQgYWxsIGBBcmJpdGVyQ29uZmlnYCBib3VuZHMgdmFsaWQuCgojIEVycm9ycwoKLSBbYEVycm9yOjpOb3RJbml0aWFsaXplZGBdIOKAlCBgaW5pdGlhbGl6ZWAgaGFzIG5vdCBydW4geWV0LgotIFtgRXJyb3I6OkludmFsaWRTdGF0ZWBdIOKAlCBjb21taXRtZW50IGlzIG5vdCBpbiBgRHJhZnRgLgotIFtgRXJyb3I6OkFyYml0ZXJBbHJlYWR5Q29uZmlndXJlZGBdIOKAlCBhcmJpdHJhdGlvbiB3YXMgYWxyZWFkeSBjb25maWd1cmVkLgotIFtgRXJyb3I6OkludmFsaWRBcmJpdGVyQ29uZmlnYF0g4oCUIGludmFsaWQgZmVlL2JvbmQgYW1vdW50LCBgYnV5ZXJfZmVlX2JwcyA+IDEwXzAwMGAsIGBydWxpbmdfd2luZG93X3NlY3MgPT0gMGAsIG9yIGBhcmJpdGVyYCBlcXVhbHMgYGJ1eWVyYCBvciBgY29vcGVyYXRpdmVgLgAAAAAAFWNvbmZpZ3VyZV9hcmJpdHJhdGlvbgAAAAAAAAEAAAAAAAAABmNvbmZpZwAAAAAH0AAAAA1BcmJpdGVyQ29uZmlnAAAAAAAAAQAAA+kAAAACAAAH0AAAAAVFcnJvcgAAAA==",
        "AAAAAAAABABUaGUgZGlzcHV0ZS1zaWRlIGVzY2FwZSBoYXRjaCwgc2FtZSBzaGFwZSBhcwpgZXhwaXJlX3JlbWFpbmRlcl93aW5kb3dgL2BleHBpcmVfZnhfc2hvcnRmYWxsX3dpbmRvd2A6CnBlcm1pc3Npb25sZXNzLCBkZWFkbGluZS1nYXRlZC4gSWYgdGhlIHRocmVlIHBhcnRpZXMgY2FuJ3QgcmVhY2gKdGhlIHVuYW5pbW91cyBjb25zZW50IGByZXNvbHZlX2Rpc3B1dGVgIHJlcXVpcmVzIGJlZm9yZQpgZGlzcHV0ZV9kZWFkbGluZWAsIHRoaXMgcmVzdG9yZXMgdGhlIHByZS1kaXNwdXRlIHN0YXR1cyBzbyB0aGUgZnJlZXplCmNhbid0IGJlY29tZSBwZXJtYW5lbnQuIElmIGFyYml0cmF0aW9uIGZlZXMgd2VyZSBwYXJ0aWFsbHkgb3IgZnVsbHkKZnVuZGVkIHdpdGhvdXQgYW4gYXJiaXRlciBhY2NlcHRpbmcgYmVmb3JlIGV4cGlyeSwgdGhvc2UgZmVlcyBhcmUKcmVmdW5kZWQgdG8gdGhlIHBhcnRpZXMgd2hvIHBhaWQgdGhlbSAoIzQ0NikuIFdoaWxlIGFuIGFyYml0ZXIgaGFzCmFjY2VwdGVkIGFuZCBob2xkcyBhbiBhY3RpdmUgYm9uZCAoYEFyYml0cmF0aW9uUGhhc2U6OkFjY2VwdGVkYCksIHRoaXMKY2FsbCByZWZ1c2VzIHdpdGggYEVycm9yOjpBcmJpdHJhdGlvbkFjdGl2ZWAgdW50aWwgdGhlIGFyYml0ZXIgcnVsZXMsCnRoZSBwYXJ0aWVzIHNldHRsZSwgb3IgYGZvcmZlaXRfYXJiaXRlcl9ib25kYCBydW5zIGFmdGVyCmBydWxpbmdfZGVhZGxpbmVgLgoKRGVhZGxpbmUtKipleGNsdXNpdmUqKjogYG5vdyA+IGRpc3B1dGVfZGVhZGxpbmVgIGlzIHJlcXVpcmVkLCBzbyBpbgp0aGUgZGVhZGxpbmUgc2Vjb25kIGl0c2VsZiB0aGlzIHN0aWxsIHJlZnVzZXMgd2l0aApgRGlzcHV0ZVdpbmRvd05vdFBhc3NlZGAgd2hpbGUgYHJlc29sdmVfZGlzcHV0ZWAgcmVtYWlucyBhdmFpbGFibGUuCgoqKkF1dGgqKjogbm9uZSDigJQgcGVybWlzc2lvbmxlc3MuCioqUHJlY29uZGl0aW9uKio6IGNvbW1pdG1lbnQgbXVzdCBiZSBpbiBgRGlzcHV0ZWRgLCBubyBhY2NlcHRlZAphcmJpdHJhdGlvbiBhY3RpdmUsIGFuZCBgAAAAFWV4cGlyZV9kaXNwdXRlX3dpbmRvdwAAAAAAAAAAAAABAAAD6QAAAAIAAAfQAAAABUVycm9yAAAA",
        "AAAAAAAAAOJSZXR1cm5zIHRoZSBjdXJyZW50IFtgQXJiaXRyYXRpb25TdGF0ZWBdIGZvciB0aGlzIGNvbW1pdG1lbnQgKCM0NDYpLgpSZXR1cm5zIGFuIGluYWN0aXZlIHN0YXRlIChgQXJiaXRyYXRpb25QaGFzZTo6Tm9uZWAsIHplcm9lZCBhbW91bnRzKQp3aGVuIG5vIGFyYml0cmF0aW9uIGlzIGFjdGl2ZS4KCk5vIGF1dGggcmVxdWlyZWQg4oCUIHJlYWQtb25seSB2aWV3LCBjYWxsYWJsZSBieSBhbnlvbmUuAAAAAAAVZ2V0X2FyYml0cmF0aW9uX3N0YXRlAAAAAAAAAAAAAAEAAAPpAAAH0AAAABBBcmJpdHJhdGlvblN0YXRlAAAH0AAAAAVFcnJvcgAAAA==",
        "AAAAAAAAAJdSZXR1cm5zIHRoZSBjb25maWd1cmVkIGFyYml0ZXIgYW5kIG5lZ290aWF0aW9uIHdpbmRvdywgaWYKYGNvbmZpZ3VyZV9hcmJpdGVyYCBoYXMgcnVuICgjNDQ0KS4KCk5vIGF1dGggcmVxdWlyZWQg4oCUIHJlYWQtb25seSB2aWV3LCBjYWxsYWJsZSBieSBhbnlvbmUuAAAAABVnZXRfZXNjYWxhdGlvbl9jb25maWcAAAAAAAAAAAAAAQAAA+kAAAPoAAAH0AAAABBFc2NhbGF0aW9uQ29uZmlnAAAH0AAAAAVFcnJvcgAAAA==",
        "AAAAAAAAAj5SZXBsYWNlcyBhIGJyb2tlbiBvcmFjbGUgY29uZmlndXJhdGlvbiB3aXRoIGEgbmV3IG9uZSwgd2l0aCB0d28tcGFydHkKY29uc2VudCAoaXNzdWUgIzIxNSkuIEFkZHJlc3NlcyBGMSAodW5yZWFjaGFibGUgb3JhY2xlKSBieSBsZXR0aW5nIHRoZQpidXllciBhbmQgY29vcGVyYXRpdmUgc3Vic3RpdHV0ZSBhIHdvcmtpbmcgYG9yYWNsZV9jb25maWdgIGJlZm9yZQpgZnhfcmVzb2x2ZWRgIGlzIHNldC4KCk9ubHkgbGVnYWwgaW4gYFN0YXR1czo6RGVsaXZlcmVkYCB3aGlsZSBgZnhfcmVzb2x2ZWRgIGlzIGZhbHNlLgpUaGUgbmV3IGNvbmZpZyBpcyB2YWxpZGF0ZWQgdGhlIHNhbWUgd2F5IGBpbml0aWFsaXplYCBkb2VzCihvbmUgYXNzZXQsIHBvc2l0aXZlIGFnZSBhbmQgYm91bmRlZCBkZW5vbWluYXRpb24pLiBSZXF1aXJlcyBidXllcgphbmQgY29vcGVyYXRpdmUgdG8gY28tc2lnbi4gU3dpdGNoaW5nIHByb3ZpZGVyLCBhc3NldCwgc2Vjb25kIHNvdXJjZSBvcgpUV0FQIGRpc2NhcmRzIHRoZSBwcmV2aW91cyBkZWxpdmVyeSBxdW90ZSBzbyBpdCBjYW5ub3QgYmUgcHJpY2VkIGluIHRoZQpuZXcgdW5pdHMuAAAAAAAVcmVwbGFjZV9vcmFjbGVfY29uZmlnAAAAAAAAAQAAAAAAAAAKbmV3X2NvbmZpZwAAAAAH0AAAAAxPcmFjbGVDb25maWcAAAABAAAD6QAAAAIAAAfQAAAABUVycm9yAAAA",
        "AAAAAAAABABUZXJtaW5hdGVzIGEgZGlzcHV0ZWQgY29tbWl0bWVudCBieSBkaXZpZGluZyB0aGUgcmVtYWluaW5nIGVzY3JvdwpiYWxhbmNlIGJldHdlZW4gdGhlIGNvb3BlcmF0aXZlIGFuZCB0aGUgYnV5ZXIgYWNjb3JkaW5nIHRvIGFuIGFncmVlZApiYXNpcy1wb2ludCBzcGxpdCAoYGNvb3BlcmF0aXZlX2Jwc2Agb3V0IG9mIGAxMF8wMDBgKSAoIzQ0MykuCgpSb3VuZGluZyBydWxlOiB0aGUgY29vcGVyYXRpdmUgcmVjZWl2ZXMKYGZsb29yKGVzY3Jvd19iYWxhbmNlICogY29vcGVyYXRpdmVfYnBzIC8gMTBfMDAwKWAgYW5kIHRoZSBidXllcgpyZWNlaXZlcyBgZXNjcm93X2JhbGFuY2UgLSBjb29wZXJhdGl2ZV9hbW91bnRgLCBzbyBldmVyeSByZW1haW5pbmcKZXNjcm93IHN0cm9vcCBpcyBzdHJpY3RseSBjb25zZXJ2ZWQgYW5kIGFueSAxLXN0cm9vcCBmbG9vciByZW1haW5kZXIKZ29lcyB0byB0aGUgYnV5ZXIgKG1hdGNoaW5nIGBzZXR0bGVgKS4gQWxyZWFkeS1jbGFpbWVkIGFkdmFuY2VzIGFyZQpuZXZlciBjbGF3ZWQgYmFjay4KCklmIGFyYml0cmF0aW9uIGZlZXMgb3IgYW4gYXJiaXRlciBuby1zaG93IGJvbmQgd2VyZSBlc2Nyb3dlZCBiZWZvcmUKdGhlIHBhcnRpZXMgYWdyZWVkIHRvIHRoaXMgc3BsaXQgKCM0NDYpLCB0aGUgZmVlcyBhcmUgcmVmdW5kZWQgdG8gdGhlCnBhcnRpZXMgd2hvIHBhaWQgdGhlbSBhbmQgdGhlIGJvbmQgaXMgcmV0dXJuZWQgdG8gdGhlIGFyYml0ZXIg4oCUIHRob3NlCmFyYml0cmF0aW9uIGZ1bmRzIGFyZSBzZWdyZWdhdGVkIGZyb20gYGVzY3Jvd19iYWxhbmNlYCBhbmQgYXJlIG5ldmVyCmZvbGRlZCBpbnRvIHRoZSBzcGxpdC4KCioqQXV0aCoqOiBidXllciBhbmQgY29vcGVyYXRpdmUgKGByZXF1aXJlX29uY2VfZWFjaCgmWyZjLmJ1eWVyLCAmYy5jb29wZXJhdGl2ZV0pYCkuCioqUHJlY29uZGl0aW9uKio6IGNvbW1pdG1lbnQgbXVzdCBiZSBpbiBgRGlzcHV0ZWRgIGFuZCBgY29vcGVyYXRpdmVfYnBzIDw9IDEwXzAwMGAuCioqU3RhdGUgY2hhbmdlcyoqOiB0cmFuc2l0AAAAFXJlc29sdmVfZGlzcHV0ZV9zcGxpdAAAAAAAAAEAAAAAAAAAD2Nvb3BlcmF0aXZlX2JwcwAAAAAEAAAAAQAAA+kAAAACAAAH0AAAAAVFcnJvcgAAAA==",
        "AAAAAAAAAUVQZXJtaXNzaW9ubGVzcyBmYWxsYmFjayB0aGF0IGZvcmZlaXRzIHRoZSBlc2Nyb3dlZCBmdW5kcyB0byB0aGUgYnV5ZXIKd2hlbiB0aGUgY29vcGVyYXRpdmUgbmV2ZXIgY2FsbGVkIGByZWNsYWltX29uX25vbmRlbGl2ZXJ5YCBhbmQgdGhlCmJ1eWVyJ3Mga2V5IGlzIGxvc3Qgb3IgaW5hY2Nlc3NpYmxlLiBDYWxsYWJsZSBieSBhbnlvbmUgYWZ0ZXIKYGRlbGl2ZXJ5X2RlYWRsaW5lICsgcmVtYWluZGVyX3dpbmRvd19zZWNzYCAodGhlIGdyYWNlIHBlcmlvZCkuCldpdGhvdXQgdGhpcyBoYXRjaCwgYSBsb3N0IGJ1eWVyIGtleSB3b3VsZCBsb2NrIGZ1bmRzIGZvcmV2ZXIuAAAAAAAAFmV4cGlyZV9kZWxpdmVyeV93aW5kb3cAAAAAAAAAAAABAAAD6QAAAAIAAAfQAAAABUVycm9yAAAA",
        "AAAAAAAABABPbmUgbWVtYmVyJ3MgZW50aXRsZW1lbnQsIGNvbXB1dGVkIGxpdmUgZnJvbSB0aGUgY29tbWl0bWVudCdzIGN1cnJlbnQKc3RhdGUgKCMzODUpOiB0aGVpciBzaGFyZSwgd2hhdCB0aGV5IGhhdmUgcmVjZWl2ZWQgZnJvbSBhZHZhbmNlcywgdGhlCnJhbmdlIHRoZXkgYXJlIHN0aWxsIHByb2plY3RlZCB0byBiZSBvd2VkLCBhbmQgd2hhdCB0aGUgY29udHJhY3QgaGFzCmFscmVhZHkgcGFpZCB0aGVtLiBTZWUgW2BNZW1iZXJFbnRpdGxlbWVudGBdLgoKVGhlIGZpZ3VyZXMgdXNlIHRoZSBjb250cmFjdCdzIG93biBwYXlvdXQgYXJpdGhtZXRpYywgc28gdGhleSBtYXRjaAp3aGF0IGl0IHBheXMgYWZ0ZXIgZ3JhZGUsIHF1YW50aXR5IGFuZCBGWCBhZGp1c3RtZW50cyByYXRoZXIgdGhhbiBhCmNsaWVudCdzIHJlY29tcHV0YXRpb24gZnJvbSB0aGUgdGVybXMuIEJlZm9yZSBkZWxpdmVyeSB0aGUgcHJvamVjdGlvbgppcyBhIHJhbmdlIGJvdW5kZWQgYnkgdGhlIGdyYWRlIHNjaGVkdWxlOyBvbmNlIGRlbGl2ZXJ5IGlzIGF0dGVzdGVkCmFuZCBldmVyeSBhZHZhbmNlIGlzIHJlc29sdmVkIGl0IGlzIGV4YWN0LCBhbmQgb25jZSB0aGUgY29tbWl0bWVudCBoYXMKZW5kZWQgYG1pbiA9PSBtYXhgLiBUaGUgcmFuZ2UgY29tZXMgZnJvbSB0aGUgc2FtZSBib3VuZHMgYXMKYGdldF9yZWNlaXZhYmxlX3ZpZXdgLCB3aWRlbmVkIGJ5IG9uZSB1bml0IHBlciBhZHZhbmNlIHN0aWxsCmNsYWltYWJsZSBmb3IgdGhlIHNlcGFyYXRlIGZsb29yIGVhY2ggcGF5bWVudCByb3VuZHMgd2l0aC4KCk5vIGF1dGggcmVxdWlyZWQg4oCUIHJlYWQtb25seSB2aWV3LiBOZXZlciBmYWlscyBvbiBhY2NvdW50IG9mIHRoZQpjb21taXRtZW50J3Mgc3RhdHVzLgoKIyBFcnJvcnMKCi0gW2BFcnJvcjo6Tm90SW5pdGlhbGl6ZWRgXSDigJQgYGluaXRpYWxpemVgIGhhcyBub3QgcnVuIHlldC4KLSBbYEVycm9yOjpBbGxvY2F0aW9uTm90U2V0YF0g4oCUIG5vIGFsbG9jYXRpb24gaGFzIGJlZW4gcmVjb3JkZWQuCi0gW2BFcnJvcjo6TWVtAAAAFmdldF9tZW1iZXJfZW50aXRsZW1lbnQAAAAAAAEAAAAAAAAAC21lbWJlcl9oYXNoAAAAA+4AAAAgAAAAAQAAA+kAAAfQAAAAEU1lbWJlckVudGl0bGVtZW50AAAAAAAH0AAAAAVFcnJvcgAAAA==",
        "AAAAAAAAAIdUaGUgY29uZmlndXJlZCBpbmRleC1saW5rZWQgcHJpY2UgYWRqdXN0bWVudCwgaWYgYGluaXRpYWxpemVgIHNldCBvbmUKKCM0NTUpLgoKTm8gYXV0aCByZXF1aXJlZCDigJQgcmVhZC1vbmx5IHZpZXcsIGNhbGxhYmxlIGJ5IGFueW9uZS4AAAAAFmdldF9wcmljZV9pbmRleF9jb25maWcAAAAAAAAAAAABAAAD6QAAA+gAAAfQAAAAEFByaWNlSW5kZXhDb25maWcAAAfQAAAABUVycm9yAAAA",
        "AAAAAAAAA3dUaGUgc2VsbGVyLW5vbi1kZWxpdmVyeSBwYXRoOiBgZGVsaXZlcnlfZGVhZGxpbmVgIGhhcyAqc3RyaWN0bHkqCnBhc3NlZCAoYG5vdyA+IGRlbGl2ZXJ5X2RlYWRsaW5lYDsgdGhlIGRlYWRsaW5lIHNlY29uZCBpdHNlbGYgc3RpbGwKcmVmdXNlcyB3aXRoIGBEZWxpdmVyeURlYWRsaW5lTm90UGFzc2VkYCkgd2l0aG91dCBgY29uZmlybV9kZWxpdmVyeWAKZXZlciBoYXZpbmcgcnVuLiBSZXR1cm5zIHdoYXRldmVyJ3MgY3VycmVudGx5IGVzY3Jvd2VkIHRvIHRoZSBidXllcgphbmQgc2V0cyBgRm9yZmVpdGVkYC4KCkJ1eWVyLWdhdGVkLCBub3QgcGVybWlzc2lvbmxlc3Mg4oCUIHVubGlrZSBgZXhwaXJlX3JlbWFpbmRlcl93aW5kb3dgLAp0aGUgYmVuZWZpY2lhcnkgaGVyZSBpcyBhIHNwZWNpZmljIHBhcnR5ICh0aGUgYnV5ZXIpIHJlY2xhaW1pbmcKd2hhdCdzIHJpZ2h0ZnVsbHkgdGhlaXJzLCB0aGUgc2FtZSByZWFzb25pbmcgYHJlY2xhaW1fdHJhbmNoZWAgdXNlcy4KCk5vdCByZWFjaGFibGUgZnJvbSBgRHJhZnRgOiBub3RoaW5nJ3MgZXZlciBiZWVuIGVzY3Jvd2VkIGF0IHRoYXQKcG9pbnQsIHNvIHRoZXJlJ3Mgbm90aGluZyB0byByZWNsYWltIGFuZCBubyByZWFsIGV2ZW50IGhhcwpvY2N1cnJlZCB3b3J0aCByZWNvcmRpbmcgYXMgYSBmb3JmZWl0dXJlLiBTaW5jZSBgbG9ja2AgcmVmdXNlcyBvbmNlCmBkZWxpdmVyeV9kZWFkbGluZWAgaGFzIHBhc3NlZCAoIzI3NyksIHRoZXJlIGlzIGFsc28gbm8gd2F5IHRvIHJlYWNoCmBMb2NrZWRgIHdpdGggdGhlIGRlbGl2ZXJ5IHdpbmRvdyBhbHJlYWR5IGNsb3NlZCwgc28gdGhpcyBzd2VlcCBjYW4Kb25seSBldmVyIGZpcmUgYWdhaW5zdCBhIHdpbmRvdyB0aGUgY29vcGVyYXRpdmUgYWN0dWFsbHkgaGFkLgAAAAAWcmVjbGFpbV9vbl9ub25kZWxpdmVyeQAAAAAAAAAAAAEAAAPpAAAAAgAAB9AAAAAFRXJyb3IAAAA=",
        "AAAAAAAAA6BDbGFpbXMgZXZlcnkgY3VycmVudGx5IG9wZW4sIHVuY2xhaW1lZCB0cmFuY2hlIGluIG9uZSBjYWxsICgjNDU3KS4KUmVxdWlyZXMgY29vcGVyYXRpdmUgYXV0aCDigJQgb25jZSwgZm9yIHRoZSB3aG9sZSBiYXRjaC4KClJldXNlcyBgY2xhaW1fdHJhbmNoZWAncyBvd24gZ3VhcmRzIGZvciBlYWNoIHRyYW5jaGU6IGEgdHJhbmNoZSB0aGF0CndhcyBuZXZlciBvcGVuZWQgaXMgc2tpcHBlZCwgYW4gYWxyZWFkeSBjbGFpbWVkL2V4cGlyZWQgdHJhbmNoZSBpcwpza2lwcGVkLCBhbmQgYSB0cmFuY2hlIHdob3NlIGNsYWltIHdpbmRvdyBoYXMgcGFzc2VkIGZhaWxzIHRoZSB3aG9sZQpjYWxsIChgQ2xhaW1XaW5kb3dQYXNzZWRgKSDigJQgYXRvbWljIGJ5IFNvcm9iYW4gdHJhbnNhY3Rpb24gcmV2ZXJ0LgpSZXR1cm5zIGBOb3RZZXRPcGVuZWRgIGlmIG5laXRoZXIgdHJhbmNoZSB3YXMgZXZlciBvcGVuZWQsIGFuZApgQWxyZWFkeUNsYWltZWRgIGlmIGV2ZXJ5IG9wZW5lZCB0cmFuY2hlIHdhcyBhbHJlYWR5IHJlc29sdmVkLgoKIyBFcnJvcnMKCi0gYE5vdEluaXRpYWxpemVkYCDigJQgYGluaXRpYWxpemVgIGhhcyBub3QgcnVuIHlldC4KLSBgSW52YWxpZFN0YXRlYCDigJQgdGhlIGNvbW1pdG1lbnQgaXMgQ2FuY2VsbGVkLCBGb3JmZWl0ZWQgb3IgRGVmYXVsdGVkLgotIGBOb3RZZXRPcGVuZWRgIOKAlCBuZWl0aGVyIHRyYW5jaGUgd2luZG93IGhhcyBldmVyIG9wZW5lZC4KLSBgQWxyZWFkeUNsYWltZWRgIOKAlCBldmVyeSBvcGVuZWQgdHJhbmNoZSBpcyBhbHJlYWR5IGNsYWltZWQgb3IgZXhwaXJlZC4KLSBgQWxyZWFkeUV4cGlyZWRgLCBgQ2xhaW1XaW5kb3dQYXNzZWRgIOKAlCBwZXItdHJhbmNoZSBndWFyZCBmcm9tCmBjbGFpbV9hZHZhbmNlXzFgL2BjbGFpbV9hZHZhbmNlXzJgLCBhYm9ydGluZyB0aGUgd2hvbGUgYmF0Y2guAAAAF2NsYWltX2FsbF9vcGVuX3RyYW5jaGVzAAAAAAAAAAABAAAD6QAAAAIAAAfQAAAABUVycm9yAAAA",
        "AAAAAAAAA19Db25maWd1cmVzIGFuIG9wdGlvbmFsIGstb2YtbiBhcmJpdGVyIHBhbmVsIHdpdGggY29tbWl0LXJldmVhbCB2b3RpbmcKKCM0NDIpLiBPbmUtdGltZSwgaW1tdXRhYmxlLCBhbmQgb25seSBpbiBgRHJhZnRgLgoKRmxhZ2dpbmcgYSBkaXNwdXRlIHRoZW4gb3BlbnMgdGhyZWUgd2luZG93cyBpbiBhIHJvdzogbmVnb3RpYXRpb24sCmNvbW1pdCwgcmV2ZWFsLiBgZGlzcHV0ZV9kZWFkbGluZWAgaXMgcHVzaGVkIG91dCB0byBhdCBsZWFzdCB0aGUgZW5kIG9mCnRoZSByZXZlYWwgd2luZG93LCBzbyB0aGUgdGltZW91dCBjYW5ub3Qgb3ZlcnRha2UgdGhlIHZvdGUuCgoqKkF1dGgqKjogcmVxdWlyZXMgYm90aCBgYnV5ZXJgIGFuZCBgY29vcGVyYXRpdmVgIGNvbnNlbnQuCgojIEVycm9ycwoKLSBbYEVycm9yOjpOb3RJbml0aWFsaXplZGBdIOKAlCBgaW5pdGlhbGl6ZWAgaGFzIG5vdCBydW4geWV0LgotIFtgRXJyb3I6OkludmFsaWRTdGF0ZWBdIOKAlCBjb21taXRtZW50IGlzIG5vdCBpbiBgRHJhZnRgLgotIFtgRXJyb3I6OkFyYml0ZXJBbHJlYWR5Q29uZmlndXJlZGBdIOKAlCBhIHBhbmVsIG9yIGEgc2luZ2xlIGFyYml0ZXIgd2FzIGFscmVhZHkgY29uZmlndXJlZC4KLSBbYEVycm9yOjpJbnZhbGlkQXJiaXRlckNvbmZpZ2BdIOKAlCB0aGUgcGFuZWwgaXMgZW1wdHksIGxhcmdlciB0aGFuCmBNQVhfUEFORUxfQVJCSVRFUlNgLCBob2xkcyBhIGR1cGxpY2F0ZSBvciBhIG5hbWVkIHBhcnR5LCBvcgpgdGhyZXNob2xkYCBpcyBvdXRzaWRlIGAxLi49YXJiaXRlcnMubGVuKClgLgotIFtgRXJyb3I6OkludmFsaWRXaW5kb3dgXSDigJQgYSB3aW5kb3cgaXMgYDBgIG9yIGFib3ZlIGBNQVhfUEFORUxfV0lORE9XX1NFQ1NgLgAAAAAXY29uZmlndXJlX2FyYml0ZXJfcGFuZWwAAAAAAQAAAAAAAAAGY29uZmlnAAAAAAfQAAAAC1BhbmVsQ29uZmlnAAAAAAEAAAPpAAAAAgAAB9AAAAAFRXJyb3IAAAA=",
        "AAAAAAAAAc9BZ3JlZXMgdGhlIG9wdGlvbmFsIGRlcGVnIGNpcmN1aXQgYnJlYWtlciAoIzQxNywgUFJEIMKnMTYuMyk6IHRoZQpvcmFjbGUgZmVlZCBmb3IgdGhlIHNldHRsZW1lbnQgdG9rZW4sIGl0cyBwZWcsIHRoZSBkZXZpYXRpb24gdGhhdApjb3VudHMgYXMgYSBkZXBlZywgdGhlIGxvbmdlc3Qgc2V0dGxlbWVudCBtYXkgd2FpdCBpbiBhIHBlZyBob2xkLAphbmQgdGhlIGxvc3MtYWxsb2NhdGlvbiBydWxlIGFwcGxpZWQgaWYgdGhlIGhvbGQgcnVucyBvdXQuIFJlcXVpcmVzCmJvdGggdGhlIGJ1eWVyJ3MgYW5kIHRoZSBjb29wZXJhdGl2ZSdzIGF1dGggKHR3by1wYXJ0eSBjb25zZW50KSwgaW4KYERyYWZ0YCBvbmx5LCBvbmNlIOKAlCB0aGUgcnVsZSBpcyBhZ3JlZWQgdXAgZnJvbnQsIGJlZm9yZSBhbnkgbW9uZXkKaXMgZXNjcm93ZWQsIGFuZCBoYXMgbm8gc2V0dGVyIG9yIGFkbWluIG92ZXJyaWRlIGFmdGVyd2FyZHMuAAAAABdjb25maWd1cmVfZGVwZWdfYnJlYWtlcgAAAAABAAAAAAAAAAZjb25maWcAAAAAB9AAAAALRGVwZWdDb25maWcAAAAAAQAAA+kAAAACAAAH0AAAAAVFcnJvcgAAAA==",
        "AAAAAAAABABUaGUgYnV5ZXItZGVmYXVsdCBwYXRoOiBgcmVtYWluZGVyX2RlYWRsaW5lYCBoYXMgKnN0cmljdGx5KiBwYXNzZWQKKGBub3cgPiByZW1haW5kZXJfZGVhZGxpbmVgKSB3aXRoIHRoZSByZW1haW5kZXIgbmV2ZXIgZnVuZGVkIOKAlCBpbgp0aGUgZGVhZGxpbmUgc2Vjb25kIGl0c2VsZiB0aGlzIHJlZnVzZXMgd2l0aApgUmVtYWluZGVyV2luZG93Tm90UGFzc2VkYCwgc28gdGhlIGJ1eWVyJ3Mgb3duIGZ1bmRpbmcgd2luZG93IGlzCm5ldmVyIGN1dCBzaG9ydCBieSBhIHNlY29uZC4gU3dlZXBzIHdoYXRldmVyJ3MgY3VycmVudGx5IGVzY3Jvd2VkCih0aGUgZGVwb3NpdCwgb3Igd2hhdGV2ZXIgb2YgaXQgdGhlIGNvb3BlcmF0aXZlIGhhc24ndCBhbHJlYWR5CmNsYWltZWQpIHRvIHRoZSBjb29wZXJhdGl2ZSBhbmQgc2V0cyBgRGVmYXVsdGVkYCDigJQgdW5jb250ZXN0ZWQgYnkKY29uc3RydWN0aW9uLCBzbyB1bmxpa2UgYGNhbmNlbGAvYHJlYXNzaWduX2J1eWVyYCB0aGlzIG5lZWRzIG5vCmNvbnNlbnQgZnJvbSBhbnlvbmUuCgpQZXJtaXNzaW9ubGVzcywgZGVsaWJlcmF0ZWx5OiB0aGUgb3V0Y29tZSAoc3dlZXAgdG8gY29vcGVyYXRpdmUpCmRvZXNuJ3QgZGVwZW5kIG9uIHdobyBjYWxscyBpdCwgb25seSBvbiB3aGV0aGVyIHRoZSBkZWFkbGluZSBoYXMKcGFzc2VkLCB0aGUgc2FtZSByZWFzb25pbmcgYHJlY2xhaW1fdHJhbmNoZWAgd291bGQgdXNlIGlmIGl0CndlcmVuJ3QgYWxyZWFkeSBzY29wZWQgdG8gYmVuZWZpdCB0aGUgYnV5ZXIgc3BlY2lmaWNhbGx5LiBBbnlvbmUg4oCUCmluY2x1ZGluZyBhbiBvZmYtY2hhaW4gd2F0Y2hlciDigJQgY2FuIHRyaWdnZXIgaXQgb25jZSB0aGUgZmFjdCBvZgp0aGUgbWF0dGVyIChkZWFkbGluZSBwYXNzZWQsIHVuZnVuZGVkKSBpcyB0cnVlLgoKKipVbnJlYWNoYWJsZSBmb3IgYSBmdWxseS1wcmVwYWlkIGNvbW1pdG1lbnQgKCMyNzUpKio6IHdoZW4gdGhlCmFkdmFuY2UgYnBzIHN1bSB0byAxMCAwMDAgdGhlcmUgaXMgbm8gcmVtYWluZGVyLCBgcmVhZHlfAAAAF2V4cGlyZV9yZW1haW5kZXJfd2luZG93AAAAAAAAAAABAAAD6QAAAAIAAAfQAAAABUVycm9yAAAA",
        "AAAAAAAABABSZWNvcmRzIHdoZXRoZXIgc2V0dGxlbWVudCdzIEZYIHJlc29sdXRpb24gaXMgY3VycmVudGx5IGJsb2NrZWQKb24gYSBzdGFsZSBvcmFjbGUgcXVvdGUgKCMxKSDigJQgdGhlICJ3YWl0aW5nIG9uIGEgZnJlc2ggcXVvdGUiCnNpZ25hbCwgbWFkZSByZWFkYWJsZSBpbnN0ZWFkIG9mIGluZmVyYWJsZSBvbmx5IGZyb20gYSBmYWlsZWQKYHJlc29sdmVfZnhfc2hvcnRmYWxsYCBjYWxsLgoKV2h5IHRoaXMgZXhpc3RzIGFzIGl0cyBvd24gY2FsbDogU29yb2JhbiByb2xscyBiYWNrIGV2ZXJ5IHN0YXRlCndyaXRlIGFuIGludm9jYXRpb24gbWFrZXMgd2hlbiBpdCByZXR1cm5zIGBFcnJgLCBzbwpgcmVzb2x2ZV9meF9zaG9ydGZhbGxgJ3MgYE9yYWNsZVN0YWxlYCByZWZ1c2FsIGNhbm5vdCBwZXJzaXN0IGFueQptYXJrZXIgb2YgaXRzIG93biDigJQgYnkgdGhlIHRpbWUgYSBjYWxsZXIgc2VlcyB0aGF0IGVycm9yLCBub3RoaW5nCndhcyByZWNvcmRlZC4gVGhpcyBwcm9iZSBpcyB0aGUgd3JpdGUgdGhhdCByZWZ1c2FsIGNhbid0IGJlOiBpdApydW5zIHRoZSBzYW1lIHN0YWxlbmVzcyBjaGVjayBhbmQgcmVjb3JkcyB0aGUgYW5zd2VyIGluCmBDb21taXRtZW50OjpmeF9xdW90ZV9zdGFsZWAsIHdoaWNoIGBnZXRfY29tbWl0bWVudGAgc3VyZmFjZXMgdG8KdGhlIEFQSS9pbmRleGVycy9VSS4KClNldHMgdGhlIGZsYWcgd2hlbiB0aGUgcXVvdGUgaXMgc3RhbGUgKG9yIHR3byBzb3VyY2VzIGRpdmVyZ2UsIG9yIGEKVFdBUCB3aW5kb3cgaXMgdG9vIHRoaW5seSBjb3ZlcmVkKTsgY2xlYXJzIGl0IHdoZW4gYSBmcmVzaApxdW90ZSBpcyByZWFkIOKAlCBzbyB0aGUgZmxhZyBzZWxmLWNvcnJlY3RzIHRoZSBtb21lbnQgUmVmbGVjdG9yCnB1Ymxpc2hlcyBhIGZyZXNoIG9uZSwgd2l0aCBubyByZXZlcnNlIHRyYW5zaXRpb24gdG8gbGVhcm4uIEEKbWlzc2luZyBxdW90ZSAoYE9yYWNsZVByaWNlVW5hdmFpbGFibGVgKSBwcm9wYWdhdGVzIGFzIGFuIGVycm9yCmluc3RlYWQgb2Ygc2V0dGluZyBhbnl0aGluZzogAAAAF3JlZnJlc2hfZnhfcXVvdGVfc3RhdHVzAAAAAAAAAAABAAAD6QAAAAIAAAfQAAAABUVycm9yAAAA",
        "AAAAAAAAAlBDb25zZW50LCBvbiB0aGlzIGNvbW1pdG1lbnQncyBiZWhhbGYsIHRvIG9uZSBtZW1iZXIgYmVpbmcgY291bnRlZCBieQpib3RoIHRoaXMgY29tbWl0bWVudCBhbmQgYG90aGVyYCBhdCBvbmNlICgjMzkxKS4KClRoaXMgaXMgaGFsZiBvZiB0aGUgdHdvLXBhcnR5IG92ZXJyaWRlIGZvciBsZWdpdGltYXRlIG11bHRpLWNyb3AKbWVtYmVyc2hpcCDigJQgYSBmYXJtZXIgaW4gYSBtYWl6ZSBjb29wZXJhdGl2ZSBhbmQgYSBzZXBhcmF0ZSBjYXNzYXZhCmNvb3BlcmF0aXZlIGlzIG5vdCBkb3VibGUtY291bnRpbmcgYW55dGhpbmcuIFRoZSBtZW1iZXIgaXMgb25seQphZG1pdHRlZCB0byB0aGUgc2Vjb25kIGNvbW1pdG1lbnQgb25jZSBgb3RoZXJgIGhhcyBncmFudGVkIHRoZSBtYXRjaGluZwpoYWxmLCBzbyBuZWl0aGVyIGNvb3BlcmF0aXZlIGNhbiB1bmlsYXRlcmFsbHkgYWRtaXQgYSBtZW1iZXIgdGhlIG90aGVyCmlzIGFscmVhZHkgY291bnRpbmcuCgpDb29wZXJhdGl2ZS1nYXRlZDogdGhlIG1lbWJlcnNoaXAgZGF0YSBpcyB0aGUgY29vcGVyYXRpdmUncyBvd24sIHRoZQpzYW1lIHBhcnR5IGBzZXRfYWxsb2NhdGlvbmAgaXMgZ2F0ZWQgb24uAAAAGGNvbnNlbnRfbXVsdGlfY29tbWl0bWVudAAAAAIAAAAAAAAAC21lbWJlcl9oYXNoAAAAA+4AAAAgAAAAAAAAAAVvdGhlcgAAAAAAABMAAAABAAAD6QAAAAIAAAfQAAAABUVycm9yAAAA",
        "AAAAAAAAAP9FeHRlbmRzIHRoZSBkZWxpdmVyeSB3aW5kb3cgYnkgbXV0dWFsIGNvbnNlbnQgd2hpbGUgdGhlIGNvbW1pdG1lbnQgaXMKc3RpbGwgcHJlLWRlbGl2ZXJ5IGFuZCB0aGUgb3JpZ2luYWwgZGVhZGxpbmUgaGFzIG5vdCBwYXNzZWQuIFRoZQpkZWFkbGluZSBpcyBtb25vdG9uaWM6IGEgY29uc2VudCBjYWxsIGNhbiBvbmx5IGFkZCB0aW1lLCBuZXZlciByZXZva2UKdGltZSB0aGF0IHdhcyBhbHJlYWR5IHByb21pc2VkIHRvIHRoZSBjb29wZXJhdGl2ZS4AAAAAGGV4dGVuZF9kZWxpdmVyeV9kZWFkbGluZQAAAAEAAAAAAAAADG5ld19kZWFkbGluZQAAAAYAAAABAAAD6QAAAAIAAAfQAAAABUVycm9yAAAA",
        "AAAAAAAAA7BGbGFncyBhIGRpc3B1dGUgd2l0aCBhbiBleHBsaWNpdCBbYERpc3B1dGVSZWFzb25gXSBjb2RlICgjNDQ5KS4KClNhbWUgZnJlZXplIHNlbWFudGljcyBhcyBbYFNlbGY6OmZsYWdfZGlzcHV0ZWBdLCBhZGRpdGlvbmFsbHkgcmVjb3JkaW5nCmByZWFzb25gIGluIFtgRGlzcHV0ZUNvbnRleHRgXSBzbyBgYXJiaXRlcl9ydWxlYCBlbmZvcmNlcyB0aGUgZXhhY3QKcGVyLXJlYXNvbiBhbGxvd2VkIFtgUnVsaW5nT3V0Y29tZWBdIHNldC4gUGFzc2luZyBbYERpc3B1dGVSZWFzb246OkdyYWRlYF0KaXMgcmVqZWN0ZWQgaW1tZWRpYXRlbHkgd2l0aCBbYEVycm9yOjpHcmFkZURpc3B1dGVVc2VPcGVyYXRvckFwcGVhbHNgXQp0byBkaXJlY3QgY2FsbGVycyB0byB0aGUgd2FyZWhvdXNlIG9wZXJhdG9yJ3MgZ3JhZGluZyBhcHBlYWxzIHByb2Nlc3MKKGBkb2NzL2Rpc3B1dGUtc2NvcGUubWRgKS4KCioqQXV0aCoqOiBhbnkgb25lIG5hbWVkIHBhcnR5IChgZmxhZ2dlci5yZXF1aXJlX2F1dGgoKWA7IGBmbGFnZ2VyYCBtdXN0CmVxdWFsIGBidXllcmAsIGBjb29wZXJhdGl2ZWAsIG9yIGB3YXJlaG91c2Vfb3BlcmF0b3JgKS4KCiMgRXJyb3JzCgotIFtgRXJyb3I6Ok5vdEluaXRpYWxpemVkYF0g4oCUIGBpbml0aWFsaXplYCBoYXMgbm90IHJ1biB5ZXQuCi0gW2BFcnJvcjo6SW52YWxpZFN0YXRlYF0g4oCUIGNvbW1pdG1lbnQgaXMgbm90IGluIGEgZGlzcHV0YWJsZSBzdGF0dXMuCi0gW2BFcnJvcjo6Tm90QVBhcnR5YF0g4oCUIGBmbGFnZ2VyYCBpcyBub3QgYSBuYW1lZCBwYXJ0eS4KLSBbYEVycm9yOjpEaXNwdXRlQ2FwUmVhY2hlZGBdIOKAlCBgTUFYX0RJU1BVVEVfRkxBR1NgIGxhcHNlZCBkaXNwdXRlcyByZWFjaGVkLgotIFtgRXJyb3I6OkdyYWRlRGlzcHV0ZVVzZU9wZXJhdG9yQXBwZWFsc2BdIOKAlCBgcmVhc29uYCBpcyBgRGlzcHV0ZVJlYXNvbjo6R3JhZGVgLgAAABhmbGFnX2Rpc3B1dGVfd2l0aF9yZWFzb24AAAACAAAAAAAAAAdmbGFnZ2VyAAAAABMAAAAAAAAABnJlYXNvbgAAAAAH0AAAAA1EaXNwdXRlUmVhc29uAAAAAAAAAQAAA+kAAAACAAAH0AAAAAVFcnJvcgAAAA==",
        "AAAAAAAAAxtQZXJtaXNzaW9ubGVzcyBidXllci1kZWZhdWx0IGV4cGlyeSB3aGVuIGEgZmxvb3ItcHJpY2UgdG9wLXVwIGdvZXMKdW5mdW5kZWQgcGFzdCBgZmxvb3JfdG9wdXBfZGVhZGxpbmVgICgjNDUxLCAjNDUzKS4KClBlcm1pc3Npb25sZXNzIOKAlCBubyBhdXRoIHJlcXVpcmVkLiBTdHJpY3RseSBkZWFkbGluZS1leGNsdXNpdmUKKGBub3cgPiBmbG9vcl90b3B1cF9kZWFkbGluZWApLiBTd2VlcHMgdGhlIGNvbnRyYWN0J3MgY3VycmVudCBiYWxhbmNlCnRvIHRoZSBjb29wZXJhdGl2ZSAocGF5aW5nIG9wdGlvbmFsIGBjYWxsZXJfYm91bnR5X2Jwc2AgdG8gYGNhbGxlcmAgaWYKYFNvbWVgKSBhbmQgdHJhbnNpdGlvbnMgYERlbGl2ZXJlZCAtPiBEZWZhdWx0ZWRgLgoKIyBFcnJvcnMKCi0gW2BFcnJvcjo6Tm90SW5pdGlhbGl6ZWRgXSDigJQgYGluaXRpYWxpemVgIGhhcyBub3QgcnVuIHlldC4KLSBbYEVycm9yOjpJbnZhbGlkU3RhdGVgXSDigJQgY29tbWl0bWVudCBpcyBub3QgaW4gYERlbGl2ZXJlZGAuCi0gW2BFcnJvcjo6Tm9GbG9vclRvcHVwYF0g4oCUIG5vIGZsb29yIHRvcC11cCBpcyBvd2VkLgotIFtgRXJyb3I6OkZsb29yVG9wdXBBbHJlYWR5RnVuZGVkYF0g4oCUIGZsb29yIHRvcC11cCB3YXMgYWxyZWFkeSBmdW5kZWQuCi0gW2BFcnJvcjo6Rmxvb3JUb3B1cFdpbmRvd05vdFBhc3NlZGBdIOKAlCBgbm93IDw9IGZsb29yX3RvcHVwX2RlYWRsaW5lYC4KLSBbYEVycm9yOjpJbnZhbGlkQm91bnR5UmVjaXBpZW50YF0g4oCUIGBjYWxsZXJgIGlzIHRoaXMgZXNjcm93IGNvbnRyYWN0IGl0c2VsZi4AAAAAGWV4cGlyZV9mbG9vcl90b3B1cF93aW5kb3cAAAAAAAABAAAAAAAAAAZjYWxsZXIAAAAAA+gAAAATAAAAAQAAA+kAAAACAAAH0AAAAAVFcnJvcgAAAA==",
        "AAAAAAAAAsNUaGUgRlgtc2hvcnRmYWxsIGJ1eWVyLWRlZmF1bHQgcGF0aDogYGZ4X3Nob3J0ZmFsbF9kZWFkbGluZWAgaGFzCipzdHJpY3RseSogcGFzc2VkIChgbm93ID4gZnhfc2hvcnRmYWxsX2RlYWRsaW5lYDsgdGhlIGRlYWRsaW5lCnNlY29uZCBpdHNlbGYgc3RpbGwgcmVmdXNlcyB3aXRoIGBGeFNob3J0ZmFsbFdpbmRvd05vdFBhc3NlZGApIHdpdGgKdGhlIHRvcC11cCBuZXZlciBmdW5kZWQuIFN3ZWVwcyB3aGF0ZXZlcidzIGN1cnJlbnRseQplc2Nyb3dlZCB0byB0aGUgY29vcGVyYXRpdmUgYW5kIHNldHMgYFN0YXR1czo6RGVmYXVsdGVkYCDigJQgdGhlCipzYW1lKiBzdGF0dXMgYGV4cGlyZV9yZW1haW5kZXJfd2luZG93YCdzIGJ1eWVyLWRlZmF1bHQgYWxyZWFkeQp1c2VzLCBieSBleHBsaWNpdCBwcm9kdWN0IGRlY2lzaW9uIChzZWUgbW9kdWxlIGRvYyksIHdoaWNoIG1lYW5zCnRoZSBBUEkncyBleGlzdGluZyByZXB1dGF0aW9uIGNvbnNlcXVlbmNlIChpbW1lZGlhdGUgcGVybWFuZW50CmJhcikgYXBwbGllcyBoZXJlIHdpdGggbm8gY2hhbmdlcyBuZWVkZWQgdGhlcmUgYXQgYWxsLgoKUGVybWlzc2lvbmxlc3MsIHNhbWUgcmVhc29uaW5nIGFzIGBleHBpcmVfcmVtYWluZGVyX3dpbmRvd2A6IHRoZQpvdXRjb21lIGRvZXNuJ3QgZGVwZW5kIG9uIHdobyBjYWxscyBpdCwgb25seSBvbiB3aGV0aGVyIHRoZQpkZWFkbGluZSBoYXMgcGFzc2VkLgAAAAAaZXhwaXJlX2Z4X3Nob3J0ZmFsbF93aW5kb3cAAAAAAAAAAAABAAAD6QAAAAIAAAfQAAAABUVycm9yAAAA",
        "AAAAAAAAA0FQZXJtaXNzaW9ubGVzcyBmb3JmZWl0dXJlIGZhbGxiYWNrIHdpdGggb3B0aW9uYWwgY2FsbGVyIGJvdW50eSAoIzQ1MykuCgpTYW1lIGd1YXJkIChgbm93ID4gZGVsaXZlcnlfZGVhZGxpbmUgKyByZW1haW5kZXJfd2luZG93X3NlY3NgKSBhbmQKdGVybWluYWwgdHJhbnNpdGlvbiAoYEZvcmZlaXRlZGApIGFzIFtgU2VsZjo6ZXhwaXJlX2RlbGl2ZXJ5X3dpbmRvd2BdLApwbHVzIHBheXMgYGNhbGxlcl9ib3VudHlfYnBzYCBvZiB0aGUgc3dlcHQgYmFsYW5jZSB0byBgY2FsbGVyYCB3aGVuCmNvbmZpZ3VyZWQuIEJlY2F1c2UgdGhlIGdyYWNlIHdpbmRvdyBnaXZlcyB0aGUgYnV5ZXIgYSBmdWxsCmByZW1haW5kZXJfd2luZG93X3NlY3NgIHRvIGNhbGwgYHJlY2xhaW1fb25fbm9uZGVsaXZlcnlgIHdpdGhvdXQgcGF5aW5nCmEgYm91bnR5LCBrZWVwZXJzIGNhbm5vdCBmcm9udC1ydW4gYW4gYWN0aXZlIGJ1eWVyLgoKUGVybWlzc2lvbmxlc3Mg4oCUIG5vIGF1dGggcmVxdWlyZWQuCgojIEVycm9ycwoKLSBbYEVycm9yOjpOb3RJbml0aWFsaXplZGBdIOKAlCBgaW5pdGlhbGl6ZWAgaGFzIG5vdCBydW4geWV0LgotIFtgRXJyb3I6OkludmFsaWRTdGF0ZWBdIOKAlCBjb21taXRtZW50IGlzIG5vdCBpbiBgTG9ja2VkYC4uPWBSZWFkeUZvckRlbGl2ZXJ5YC4KLSBbYEVycm9yOjpEZWxpdmVyeUdyYWNlV2luZG93Tm90UGFzc2VkYF0g4oCUIGBub3cgPD0gZGVsaXZlcnlfZGVhZGxpbmUgKyByZW1haW5kZXJfd2luZG93X3NlY3NgLgotIFtgRXJyb3I6OkludmFsaWRCb3VudHlSZWNpcGllbnRgXSDigJQgYGNhbGxlcmAgaXMgdGhpcyBlc2Nyb3cgY29udHJhY3QgaXRzZWxmLgAAAAAAABtleHBpcmVfZGVsaXZlcnlfd2l0aF9ib3VudHkAAAAAAQAAAAAAAAAGY2FsbGVyAAAAAAATAAAAAQAAA+kAAAACAAAH0AAAAAVFcnJvcgAAAA==",
        "AAAAAAAAA/NQZXJtaXNzaW9ubGVzcyBidXllci1kZWZhdWx0IGV4cGlyeSB3aXRoIG9wdGlvbmFsIGNhbGxlciBib3VudHkgKCM0NTMpLgoKU2FtZSBndWFyZCBhbmQgdGVybWluYWwgdHJhbnNpdGlvbiAoYFJlYWR5Rm9yRGVsaXZlcnkgLT4gRGVmYXVsdGVkYCkgYXMKW2BTZWxmOjpleHBpcmVfcmVtYWluZGVyX3dpbmRvd2BdLCBwbHVzIHBheXMgYGNhbGxlcl9ib3VudHlfYnBzYCBvZiB0aGUKc3dlcHQgZXNjcm93IGJhbGFuY2UgdG8gYGNhbGxlcmAgd2hlbiBgY2FsbGVyX2JvdW50eV9icHMgPiAwYCAoY2FwcGVkIGF0CmBNQVhfQ0FMTEVSX0JPVU5UWV9CUFNgKS4gV2hlbiBgY2FsbGVyX2JvdW50eV9icHMgPT0gMGAsIHplcm8gYm91bnR5IGlzCnBhaWQgYW5kIDEwMCUgb2YgdGhlIGJhbGFuY2UgZ29lcyB0byB0aGUgY29vcGVyYXRpdmUg4oCUIGlkZW50aWNhbCB0bwpgZXhwaXJlX3JlbWFpbmRlcl93aW5kb3dgLgoKUGVybWlzc2lvbmxlc3Mg4oCUIG5vIGF1dGggcmVxdWlyZWQuIFRoZSBleGFjdC1ib3VuZGFyeSBndWFyZAooYG5vdyA+IHJlbWFpbmRlcl9kZWFkbGluZWApIGVuc3VyZXMgYSBrZWVwZXIgY2FuIG5ldmVyIHRyaWdnZXIgYSBzd2VlcApiZWZvcmUgdGhlIGJ1eWVyJ3MgaW5jbHVzaXZlIGZ1bmRpbmcgd2luZG93IGNsb3Nlcy4KCiMgRXJyb3JzCgotIFtgRXJyb3I6Ok5vdEluaXRpYWxpemVkYF0g4oCUIGBpbml0aWFsaXplYCBoYXMgbm90IHJ1biB5ZXQuCi0gW2BFcnJvcjo6SW52YWxpZFN0YXRlYF0g4oCUIGNvbW1pdG1lbnQgaXMgbm90IGluIGBSZWFkeUZvckRlbGl2ZXJ5YC4KLSBbYEVycm9yOjpSZW1haW5kZXJBbHJlYWR5RnVuZGVkYF0g4oCUIHJlbWFpbmRlciB3YXMgYWxyZWFkeSBmdW5kZWQuCi0gW2BFcnJvcjo6UmVtYWluZGVyV2luZG93Tm90UGFzc2VkYF0g4oCUIGBub3cgPD0gcmVtYWluZGVyX2RlYWRsaW5lYC4KLSBbYEVycm9yOjpJbnZhbGlkQm91bnR5UmVjaXBpZW50YF0g4oCUIGBjYWxsZXJgIGlzIHRoaXMgZXNjcm93IGNvbnRyYWN0IGl0c2VsZi4AAAAAHGV4cGlyZV9yZW1haW5kZXJfd2l0aF9ib3VudHkAAAABAAAAAAAAAAZjYWxsZXIAAAAAABMAAAABAAAD6QAAAAIAAAfQAAAABUVycm9yAAAA",
        "AAAAAAAAA49QZXJtaXNzaW9ubGVzcyBGWC1zaG9ydGZhbGwgYnV5ZXItZGVmYXVsdCBleHBpcnkgd2l0aCBvcHRpb25hbCBjYWxsZXIKYm91bnR5ICgjNDUzKS4KClNhbWUgZ3VhcmQgKGBub3cgPiBmeF9zaG9ydGZhbGxfZGVhZGxpbmVgKSBhbmQgdGVybWluYWwgdHJhbnNpdGlvbgooYERlbGl2ZXJlZCAtPiBEZWZhdWx0ZWRgKSBhcyBbYFNlbGY6OmV4cGlyZV9meF9zaG9ydGZhbGxfd2luZG93YF0sIHBsdXMKcGF5cyBgY2FsbGVyX2JvdW50eV9icHNgIG9mIHRoZSBzd2VwdCBiYWxhbmNlIHRvIGBjYWxsZXJgIHdoZW4KYGNhbGxlcl9ib3VudHlfYnBzID4gMGAuIFplcm8tYm91bnR5IGJlaGF2aW9yIGlzIGlkZW50aWNhbCB0bwpgZXhwaXJlX2Z4X3Nob3J0ZmFsbF93aW5kb3dgLgoKUGVybWlzc2lvbmxlc3Mg4oCUIG5vIGF1dGggcmVxdWlyZWQuCgojIEVycm9ycwoKLSBbYEVycm9yOjpOb3RJbml0aWFsaXplZGBdIOKAlCBgaW5pdGlhbGl6ZWAgaGFzIG5vdCBydW4geWV0LgotIFtgRXJyb3I6OkludmFsaWRTdGF0ZWBdIOKAlCBjb21taXRtZW50IGlzIG5vdCBpbiBgRGVsaXZlcmVkYC4KLSBbYEVycm9yOjpGeE5vdFJlc29sdmVkYF0g4oCUIGByZXNvbHZlX2Z4X3Nob3J0ZmFsbGAgaGFzIG5vdCBydW4uCi0gW2BFcnJvcjo6Tm9GeFNob3J0ZmFsbGBdIOKAlCByZXNvbHZlZCBzaG9ydGZhbGwgd2FzIHplcm8uCi0gW2BFcnJvcjo6RnhTaG9ydGZhbGxBbHJlYWR5RnVuZGVkYF0g4oCUIHNob3J0ZmFsbCB3YXMgYWxyZWFkeSBmdW5kZWQuCi0gW2BFcnJvcjo6RnhTaG9ydGZhbGxXaW5kb3dOb3RQYXNzZWRgXSDigJQgYG5vdyA8PSBmeF9zaG9ydGZhbGxfZGVhZGxpbmVgLgotIFtgRXJyb3I6OkludmFsaWRCb3VudHlSZWNpcGllbnRgXSDigJQgYGNhbGxlcmAgaXMgdGhpcyBlc2Nyb3cgY29udHJhY3QgaXRzZWxmLgAAAAAfZXhwaXJlX2Z4X3Nob3J0ZmFsbF93aXRoX2JvdW50eQAAAAABAAAAAAAAAAZjYWxsZXIAAAAAABMAAAABAAAD6QAAAAIAAAfQAAAABUVycm9yAAAA" ]),
      options
    )
  }
  public readonly fromJSON = {
    lock: this.txFromJSON<Result<void>>,
        cancel: this.txFromJSON<Result<void>>,
        settle: this.txFromJSON<Result<void>>,
        check_peg: this.txFromJSON<Result<void>>,
        get_cover: this.txFromJSON<Option<string>>,
        set_cover: this.txFromJSON<Result<void>>,
        get_status: this.txFromJSON<Result<Status>>,
        initialize: this.txFromJSON<Result<void>>,
        add_tranche: this.txFromJSON<Result<u32>>,
        claim_share: this.txFromJSON<Result<i128>>,
        has_claimed: this.txFromJSON<boolean>,
        oracle_rate: this.txFromJSON<Result<OracleRate>>,
        push_shares: this.txFromJSON<Result<u32>>,
        quote_share: this.txFromJSON<Result<i128>>,
        tally_panel: this.txFromJSON<Result<void>>,
        add_evidence: this.txFromJSON<Result<void>>,
        arbiter_rule: this.txFromJSON<Result<void>>,
        expire_draft: this.txFromJSON<Result<void>>,
        flag_dispute: this.txFromJSON<Result<void>>,
        get_metadata: this.txFromJSON<Result<CommitmentMeta>>,
        get_peg_hold: this.txFromJSON<Result<Option<PegHold>>>,
        claim_advance: this.txFromJSON<Result<void>>,
        get_fx_health: this.txFromJSON<Result<FxHealth>>,
        fund_remainder: this.txFromJSON<Result<void>>,
        get_allocation: this.txFromJSON<Result<Array<AllocationMember>>>,
        get_commitment: this.txFromJSON<Result<Commitment>>,
        get_receivable: this.txFromJSON<Result<Option<ReceivableAssignment>>>,
        reassign_buyer: this.txFromJSON<Result<void>>,
        set_allocation: this.txFromJSON<Result<void>>,
        transfer_buyer: this.txFromJSON<Result<void>>,
        claim_advance_1: this.txFromJSON<Result<void>>,
        claim_advance_2: this.txFromJSON<Result<void>>,
        configure_yield: this.txFromJSON<Result<void>>,
        get_member_pool: this.txFromJSON<Result<Option<MemberPool>>>,
        get_panel_state: this.txFromJSON<Result<Option<PanelState>>>,
        get_yield_state: this.txFromJSON<Result<YieldState>>,
        mark_checkpoint: this.txFromJSON<Result<void>>,
        reclaim_advance: this.txFromJSON<Result<void>>,
        release_members: this.txFromJSON<Result<u32>>,
        resolve_dispute: this.txFromJSON<Result<void>>,
        confirm_delivery: this.txFromJSON<Result<void>>,
        escalate_dispute: this.txFromJSON<Result<void>>,
        fund_arbiter_fee: this.txFromJSON<Result<void>>,
        fund_floor_topup: this.txFromJSON<Result<void>>,
        get_depeg_config: this.txFromJSON<Result<Option<DepegConfig>>>,
        get_panel_config: this.txFromJSON<Result<Option<PanelConfig>>>,
        get_unwind_terms: this.txFromJSON<Result<Option<UnwindTerms>>>,
        get_yield_config: this.txFromJSON<Result<Option<YieldConfig>>>,
        retry_withdrawal: this.txFromJSON<Result<void>>,
        assign_receivable: this.txFromJSON<Result<void>>,
        available_actions: this.txFromJSON<Array<Action>>,
        commit_panel_vote: this.txFromJSON<Result<void>>,
        configure_arbiter: this.txFromJSON<Result<void>>,
        fund_fx_shortfall: this.txFromJSON<Result<void>>,
        get_member_wallet: this.txFromJSON<Option<MemberWallet>>,
        get_oracle_config: this.txFromJSON<Result<Option<OracleConfig>>>,
        is_buyer_approved: this.txFromJSON<boolean>,
        reassign_operator: this.txFromJSON<Result<void>>,
        reclaim_advance_1: this.txFromJSON<Result<void>>,
        reclaim_advance_2: this.txFromJSON<Result<void>>,
        release_advance_1: this.txFromJSON<Result<void>>,
        release_advance_2: this.txFromJSON<Result<void>>,
        reveal_panel_vote: this.txFromJSON<Result<void>>,
        revoke_receivable: this.txFromJSON<Result<void>>,
        sweep_member_pool: this.txFromJSON<Result<i128>>,
        accept_arbitration: this.txFromJSON<Result<void>>,
        arbiter_rule_split: this.txFromJSON<Result<void>>,
        bind_member_wallet: this.txFromJSON<Result<void>>,
        cancel_with_unwind: this.txFromJSON<Result<void>>,
        get_arbiter_config: this.txFromJSON<Result<Option<ArbiterConfig>>>,
        ready_for_delivery: this.txFromJSON<Result<void>>,
        set_buyer_approval: this.txFromJSON<Result<void>>,
        agree_fallback_rate: this.txFromJSON<Result<void>>,
        get_allocation_root: this.txFromJSON<Result<Option<AllocationCommitment>>>,
        get_commitment_view: this.txFromJSON<Result<CommitmentView>>,
        get_dispute_context: this.txFromJSON<Result<Option<DisputeContext>>>,
        get_member_registry: this.txFromJSON<Result<Option<string>>>,
        get_previous_escrow: this.txFromJSON<Result<Option<string>>>,
        get_receivable_view: this.txFromJSON<Result<Receivable>>,
        initialize_rollover: this.txFromJSON<Result<void>>,
        set_allocation_root: this.txFromJSON<Result<void>>,
        set_member_registry: this.txFromJSON<Result<void>>,
        settle_with_options: this.txFromJSON<Result<void>>,
        forfeit_arbiter_bond: this.txFromJSON<Result<void>>,
        get_dispute_evidence: this.txFromJSON<Result<Array<DisputeEvidence>>>,
        get_price_index_base: this.txFromJSON<Result<Option<i128>>>,
        resolve_fx_shortfall: this.txFromJSON<Result<void>>,
        configure_arbitration: this.txFromJSON<Result<void>>,
        expire_dispute_window: this.txFromJSON<Result<void>>,
        get_arbitration_state: this.txFromJSON<Result<ArbitrationState>>,
        get_escalation_config: this.txFromJSON<Result<Option<EscalationConfig>>>,
        replace_oracle_config: this.txFromJSON<Result<void>>,
        resolve_dispute_split: this.txFromJSON<Result<void>>,
        expire_delivery_window: this.txFromJSON<Result<void>>,
        get_member_entitlement: this.txFromJSON<Result<MemberEntitlement>>,
        get_price_index_config: this.txFromJSON<Result<Option<PriceIndexConfig>>>,
        reclaim_on_nondelivery: this.txFromJSON<Result<void>>,
        claim_all_open_tranches: this.txFromJSON<Result<void>>,
        configure_arbiter_panel: this.txFromJSON<Result<void>>,
        configure_depeg_breaker: this.txFromJSON<Result<void>>,
        expire_remainder_window: this.txFromJSON<Result<void>>,
        refresh_fx_quote_status: this.txFromJSON<Result<void>>,
        consent_multi_commitment: this.txFromJSON<Result<void>>,
        extend_delivery_deadline: this.txFromJSON<Result<void>>,
        flag_dispute_with_reason: this.txFromJSON<Result<void>>,
        expire_floor_topup_window: this.txFromJSON<Result<void>>,
        expire_fx_shortfall_window: this.txFromJSON<Result<void>>,
        expire_delivery_with_bounty: this.txFromJSON<Result<void>>,
        expire_remainder_with_bounty: this.txFromJSON<Result<void>>,
        expire_fx_shortfall_with_bounty: this.txFromJSON<Result<void>>
  }
}