# Events reference — shape, emitters, and RPC filters

This is the reference for every event `harvestlock-escrow` publishes. It is
written for indexers and for anyone decoding `getEvents` by hand. It is backed
by a committed snapshot and a `cargo test`, not just prose:

- `contracts/escrow/events.snapshot` pins the serialized XDR shape of one
  instance of every event.
- `contracts/escrow/tests/events_snapshot.rs` fails when any event's serialized
  topics or data drift from that file, and prints the command to re-bless it.
- `tools/event-timeline/` decodes a real contract's stream with the spec
  embedded in the WASM, so these shapes can be checked against testnet without
  hand-written decoders.

Per [docs/versioning.md](./versioning.md) §2.2, **any change to an event's
shape is a MINOR **BREAKING** bump**: renaming a field, reordering a `#[topic]`,
moving a field between topic and data, or changing its type breaks decoders
silently even though the event still decodes.

## Encoding conventions

Every Soroban contract event has:

- **topics** — an array of `ScVal`s, position-sensitive. Topic `0` is always the
  event name as an `ScVal::Symbol` (the lower-case snake-case name below). Each
  Rust field marked `#[topic]` follows, in declaration order.
- **data** — an `ScVal::Map`. For these events the keys are the Rust field names
  as `ScVal::Symbol`s; values are the non-topic fields. **Decode by key, not by
  map position.**

Scalar encodings used here: `u32`/`bool`/`u64`/`i128` are the obvious `ScVal`
variants (`ScVal::U32`, `ScVal::Bool`, `ScVal::U64`, `ScVal::I128`); `Address`
is `ScVal::Address`; `Symbol` is `ScVal::Symbol`. The two fieldless
`#[contracttype]` enums (`Status`, `DisputeOutcome`) encode as a **single-element
`ScVal::Vec` containing the variant name as an `ScVal::Symbol`** — for example
`Status::Locked` is `ScVal::Vec([ScVal::Symbol("Locked")])`. Decode/matching on
the variant name, not on a numeric index: the base64 below is what the RPC
returns, read back from a live testnet event.

| `Status` | wire value (base64) | | `DisputeOutcome` | wire value (base64) |
| --- | --- | --- | --- | --- |
| `Draft` | `AAAAEAAAAAEAAAABAAAADwAAAAVEcmFmdAAAAA==` | | `Resolved` | `AAAAEAAAAAEAAAABAAAADwAAAAhSZXNvbHZlZA==` |
| `Locked` | `AAAAEAAAAAEAAAABAAAADwAAAAZMb2NrZWQAAA==` | | `Expired` | `AAAAEAAAAAEAAAABAAAADwAAAAdFeHBpcmVkAA==` |
| `Advance1Released` | `AAAAEAAAAAEAAAABAAAADwAAABBBZHZhbmNlMVJlbGVhc2Vk` | | `Split` | `AAAAEAAAAAEAAAABAAAADwAAAAVTcGxpdAAAAA==` |
| `CheckpointPassed` | `AAAAEAAAAAEAAAABAAAADwAAABBDaGVja3BvaW50UGFzc2Vk` | | `Arbitrated` | `AAAAEAAAAAEAAAABAAAADwAAAApBcmJpdHJhdGVkAAA=` |
| `Advance2Released` | `AAAAEAAAAAEAAAABAAAADwAAABBBZHZhbmNlMlJlbGVhc2Vk` | | | |
| `ReadyForDelivery` | `AAAAEAAAAAEAAAABAAAADwAAABBSZWFkeUZvckRlbGl2ZXJ5` | | | |
| `Delivered` | `AAAAEAAAAAEAAAABAAAADwAAAAlEZWxpdmVyZWQAAAA=` | | | |
| `Settled` | `AAAAEAAAAAEAAAABAAAADwAAAAdTZXR0bGVkAA==` | | | |
| `Cancelled` | `AAAAEAAAAAEAAAABAAAADwAAAAlDYW5jZWxsZWQAAAA=` | | | |
| `Defaulted` | `AAAAEAAAAAEAAAABAAAADwAAAAlEZWZhdWx0ZWQAAAA=` | | | |
| `Forfeited` | `AAAAEAAAAAEAAAABAAAADwAAAAlGb3JmZWl0ZWQAAAA=` | | | |
| `Disputed` | `AAAAEAAAAAEAAAABAAAADwAAAAhEaXNwdXRlZA==` | | | |
| `SettledBySplit` | `AAAAEAAAAAEAAAABAAAADwAAAA5TZXR0bGVkQnlTcGxpdAAA` | | | |

A diagnostic consumer can read a topic `0` value as
`ScVal::Symbol("status_changed")`; an RPC filter must send the serialized form
(base64 below).

### RPC `getEvents` filters

`getEvents` takes a positional `topics` array. Each element is either `"*"`
(match any value at that position) or a base64-encoded `ScVal`. A filter with
fewer segments than the event has topics matches the prefix. Topic `0` symbols:

| Event | Topic `0` base64 (`ScVal::Symbol`) |
| --- | --- |
| `status_changed` | `AAAADwAAAA5zdGF0dXNfY2hhbmdlZAAA` |
| `payout` | `AAAADwAAAAZwYXlvdXQAAA==` |
| `tranche_claimed` | `AAAADwAAAA90cmFuY2hlX2NsYWltZWQA` |
| `tranche_reclaimed` | `AAAADwAAABF0cmFuY2hlX3JlY2xhaW1lZAAAAA==` |
| `tranche_added` | `AAAADwAAAA10cmFuY2hlX2FkZGVkAAAA` |
| `remainder_funded` | `AAAADwAAABByZW1haW5kZXJfZnVuZGVk` |
| `fx_shortfall_funded` | `AAAADwAAABNmeF9zaG9ydGZhbGxfZnVuZGVkAA==` |
| `buyer_reassigned` | `AAAADwAAABBidXllcl9yZWFzc2lnbmVk` |
| `buyer_approval_set` | `AAAADwAAABJidXllcl9hcHByb3ZhbF9zZXQAAA==` |
| `cover_set` | `AAAADwAAAAljb3Zlcl9zZXQAAAA=` |
| `dispute_flagged` | `AAAADwAAAA9kaXNwdXRlX2ZsYWdnZWQA` |
| `dispute_ended` | `AAAADwAAAA1kaXNwdXRlX2VuZGVkAAAA` |
| `evidence_added` | `AAAADwAAAA5ldmlkZW5jZV9hZGRlZAAA` |
| `dispute_split_settled` | `AAAADwAAABVkaXNwdXRlX3NwbGl0X3NldHRsZWQAAAA=` |
| `arbiter_configured` | `AAAADwAAABJhcmJpdGVyX2NvbmZpZ3VyZWQAAA==` |
| `arbiter_fee_funded` | `AAAADwAAABJhcmJpdGVyX2ZlZV9mdW5kZWQAAA==` |
| `arbiter_accepted` | `AAAADwAAABBhcmJpdGVyX2FjY2VwdGVk` |
| `arbiter_bond_forfeited` | `AAAADwAAABZhcmJpdGVyX2JvbmRfZm9yZmVpdGVkAAA=` |
| `panel_vote_committed` | `AAAADwAAABRwYW5lbF92b3RlX2NvbW1pdHRlZA==` |
| `panel_vote_revealed` | `AAAADwAAABNwYW5lbF92b3RlX3JldmVhbGVkAA==` |
| `panel_ruled` | `AAAADwAAAAtwYW5lbF9ydWxlZAA=` |
| `fx_resolved` | `AAAADwAAAAtmeF9yZXNvbHZlZAA=` |
| `fx_quote_stale_changed` | `AAAADwAAABZmeF9xdW90ZV9zdGFsZV9jaGFuZ2VkAAA=` |
| `depeg_breaker_configured` | `AAAADwAAABhkZXBlZ19icmVha2VyX2NvbmZpZ3VyZWQ=` |
| `peg_hold_entered` | `AAAADwAAABBwZWdfaG9sZF9lbnRlcmVk` |
| `peg_hold_recovered` | `AAAADwAAABJwZWdfaG9sZF9yZWNvdmVyZWQAAA==` |
| `depeg_loss_allocated` | `AAAADwAAABRkZXBlZ19sb3NzX2FsbG9jYXRlZA==` |
| `delivery_confirmed` | `AAAADwAAABJkZWxpdmVyeV9jb25maXJtZWQAAA==` |
| `allocation_recorded` | `AAAADwAAABNhbGxvY2F0aW9uX3JlY29yZGVkAA==` |
| `allocation_root_set` | `AAAADwAAABNhbGxvY2F0aW9uX3Jvb3Rfc2V0AA==` |
| `member_pool_funded_event` | `AAAADwAAABhtZW1iZXJfcG9vbF9mdW5kZWRfZXZlbnQ=` |
| `share_claimed` | `AAAADwAAAA1zaGFyZV9jbGFpbWVkAAAA` |
| `share_pushed` | `AAAADwAAAAxzaGFyZV9wdXNoZWQ=` |
| `share_to_cooperative` | `AAAADwAAABRzaGFyZV90b19jb29wZXJhdGl2ZQ==` |
| `member_wallet_bound` | `AAAADwAAABNtZW1iZXJfd2FsbGV0X2JvdW5kAA==` |
| `allocation_remainder` | `AAAADwAAABRhbGxvY2F0aW9uX3JlbWFpbmRlcg==` |
| `member_pool_swept` | `AAAADwAAABFtZW1iZXJfcG9vbF9zd2VwdAAAAA==` |
| `oracle_config_replaced` | `AAAADwAAABZvcmFjbGVfY29uZmlnX3JlcGxhY2VkAAA=` |
| `dispute_escalated` | `AAAADwAAABFkaXNwdXRlX2VzY2FsYXRlZAAAAA==` |
| `dispute_ruled` | `AAAADwAAAA1kaXNwdXRlX3J1bGVkAAAA` |
| `escrow_rolled_over` | `AAAADwAAABJlc2Nyb3dfcm9sbGVkX292ZXIAAA==` |

The `Status` values used by `status_changed` filters are the base64 encodings
in the table above (`Draft`, `Locked`, `Defaulted`, ... are the values at
topics[1]/topics[2]). For example, every transition **into** `Defaulted`, in
JSON-RPC shape:

```json
{
  "jsonrpc": "2.0",
  "id": 1,
  "method": "getEvents",
  "params": {
    "startLedger": 123456,
    "filters": [
      {
        "type": "contract",
        "contractIds": ["C..."],
        "topics": [
          ["AAAADwAAAA5zdGF0dXNfY2hhbmdlZAAA"],
          ["*"],
          ["AAAAEAAAAAEAAAABAAAADwAAAAlEZWZhdWx0ZWQAAAA="]
        ]
      }
    ],
    "pagination": { "limit": 100 }
  }
}
```

Every other event's section below gives its base filter (`topic 0` only, which
matches all instances); append `"*"` or a base64 value for each additional
indexed topic you want to narrow.

## Event catalogue

| Event | Emitted by | When |
| --- | --- | --- |
| `commitment_created` | `initialize` | once, carrying the immutable `CommitmentMeta` (#456) |
| `status_changed` | every status transition via `set_status` | `lock`, `expire_draft`, `release_advance_1/2`, `mark_checkpoint`, `ready_for_delivery`, `confirm_delivery`, `settle`, `cancel`, `cancel_with_unwind`, `expire_remainder_window` (`_with_bounty`), `expire_floor_topup_window`, `expire_fx_shortfall_window` (`_with_bounty`), `reclaim_on_nondelivery`, `expire_delivery_window` (`_with_bounty`), `flag_dispute`, `resolve_dispute`, `resolve_dispute_split`, `arbiter_rule_split`, `expire_dispute_window` |
| `payout` | `settle`, `cancel`, `cancel_with_unwind`, `expire_remainder_window` (`_with_bounty`), `expire_floor_topup_window`, `expire_fx_shortfall_window` (`_with_bounty`), `reclaim_on_nondelivery`, `expire_delivery_window` (`_with_bounty`), `resolve_dispute`, `resolve_dispute_split`, `expire_dispute_window`, `arbiter_rule_split`, `forfeit_arbiter_bond` | after each non-zero transfer to a party or arbiter |
| `tranche_claimed` | `claim_advance_1`, `claim_advance_2` | after the tranche transfer |
| `tranche_reclaimed` | `reclaim_advance_1`, `reclaim_advance_2` | after the refund transfer |
| `remainder_funded` | `fund_remainder` | after the second deposit |
| `fx_shortfall_funded` | `fund_fx_shortfall` | after the FX top-up |
| `buyer_reassigned` | `reassign_buyer`, `transfer_buyer` | after the buyer address changes |
| `buyer_approval_set` | `set_buyer_approval` | every time the cooperative approves an address or revokes it |
| `cover_set` | `set_cover` | every time both parties attach or detach a parametric cover |
| `dispute_flagged` | `flag_dispute` | after entering `Disputed` |
| `dispute_ended` | `resolve_dispute`, `expire_dispute_window`, `resolve_dispute_split`, `arbiter_rule_split` | after restoring pre-dispute status or settling into `SettledBySplit` |
| `evidence_added` | `flag_dispute` (when `evidence_hash` is `Some`), `add_evidence` | after anchoring a 32-byte evidence digest |
| `dispute_split_settled` | `resolve_dispute_split`, `arbiter_rule_split` | after splitting the remaining escrow balance into `SettledBySplit` |
| `arbiter_configured` | `configure_arbitration` | once in `Draft` after buyer + cooperative configure arbitration |
| `arbiter_fee_funded` | `fund_arbiter_fee` | after a party funds its share of the arbiter fee |
| `arbiter_accepted` | `accept_arbitration` | after the arbiter posts the no-show bond and opens `ruling_deadline` |
| `arbiter_bond_forfeited` | `forfeit_arbiter_bond` | after a no-show arbiter's bond is forfeited and fees are refunded |
| `fx_resolved` | `resolve_fx_shortfall` | once, after the oracle conversion is recorded |
| `fx_quote_stale_changed` | `refresh_fx_quote_status` | only when the stale flag actually flips |
| `delivery_confirmed` | `confirm_delivery`, `confirm_delivery_with_evidence` | after the operator's attestation |
| `allocation_recorded` | `set_allocation` | after the ledger is stored |
| `allocation_root_set` | `set_allocation_root` | after the member wallet root is committed (#388) |
| `member_pool_funded_event` | `settle` (Rungs 2/3) | when the members' part of the payment is held back as a claimable pool (#388, #378) |
| `share_claimed` | `claim_share` | after a member pulls their share (#388) |
| `share_pushed` | `push_shares` | after a member's share is pushed to their bound wallet (#378) |
| `share_to_cooperative` | `push_shares` | when a member with no wallet of their own is paid through the cooperative (#378) |
| `member_wallet_bound` | `bind_member_wallet` | after a member's wallet is bound or re-bound for Rung 3 pushes (#379) |
| `allocation_remainder` | `sweep_member_pool` | once, with the sweep: the rounding remainder and who received it (#377) |
| `member_pool_swept` | `sweep_member_pool` | after the claim window, when what is left in the pool goes to the cooperative (#388) |
| `oracle_config_replaced` | `replace_oracle_config` | after the consented swap |
| `yield_configured` | `configure_yield` | once in `Draft` (#429) |
| `yield_distributed` | every terminal path of a yield-configured commitment; `retry_withdrawal` | after yield is paid per `YieldRecipient`, zeros included (#430) |
| `withdrawal_pending` | tranche claims/reclaims, terminal paths | when part of a payout is queued because the pool could not return funds (#431) |
| `yield_loss_realized` | terminal paths, `retry_withdrawal` | when the pool reports less than the principal supplied (#431) |
| `receivable_assigned` | `assign_receivable` | the buyer's notice of the assignment (#432) |
| `receivable_revoked` | `revoke_receivable` | after the assignment is released (#432) |
| `dispute_escalated` | `escalate_dispute`, `arbiter_rule` | when escalation after the negotiation window is recorded |
| `dispute_ruled` | `arbiter_rule` | after the configured arbiter's ruling is applied |
| `panel_vote_committed` | `commit_panel_vote` | when a panel arbiter commits a hidden vote (#442) |
| `panel_vote_revealed` | `reveal_panel_vote` | when a panel arbiter opens its vote (#442) |
| `panel_ruled` | `tally_panel` | after the panel's ruling is applied (#442) |
| `escrow_rolled_over` | `initialize_rollover` (and factory `rollover`/`rollover_into`) | when a new season's commitment links to its settled predecessor |
| `floor_topup_required` | `confirm_delivery`, `claim_advance_1/2`, `reclaim_advance_1/2` | when a floor-price guarantee requires a buyer top-up (#451) |
| `floor_topup_funded` | `fund_floor_topup` | after the buyer's floor-price top-up (#451) |
| `cancelled_with_unwind` | `cancel_with_unwind` | after mutual cancellation with PRD §7 unwind terms (no reputation penalty, #452) |
| `caller_bounty_paid` | `expire_*_with_bounty`, `expire_floor_topup_window` | after paying a non-zero caller bounty out of a swept expiry balance (#453) |
| `draft_expired` | `expire_draft` | after closing an unlocked `Draft` past `draft_deadline` (#454) |
| `depeg_breaker_configured` | `configure_depeg_breaker` | once in `Draft` (#417) |
| `peg_hold_entered` | `check_peg` | when the commitment's one peg hold opens (#417) |
| `peg_hold_recovered` | `check_peg` | when a fresh in-band quote closes the open hold (#417) |
| `depeg_loss_allocated` | `settle` | when a peg hold ran out off-peg and the loss-allocation rule moved the payout (#417) |

`initialize` emits `commitment_created` (carrying `CommitmentMeta`, #456) and
deliberately emits no `status_changed`: a commitment created in `Draft` is an
initial state, not a transition into one. A transfer that moves zero tokens
(the #275 fully-prepaid remainder case) also emits no payout/funding event —
there was no funding.

### `commitment_created`

Published once by `initialize`. `meta` is the immutable `CommitmentMeta`
(`crop`, `region`, `season`, `agreement_hash`) fixed when the commitment is
created. The event name is `commitment_created`; the single data field is
`meta` in the event's data map.

---

### `status_changed`

Every real status transition. Because it is published inside the one function
that assigns `status`, a future transition gets the event by construction.

- Topics: `[symbol("status_changed"), from: Status @topic, to: Status @topic]`
- Data: empty map
- RPC filter (all): `topics: [["AAAADwAAAA5zdGF0dXNfY2hhbmdlZAAA"]]`
- RPC filter (into `Locked`): `topics: [["AAAADwAAAA5zdGF0dXNfY2hhbmdlZAAA"], ["*"], ["AAAAEAAAAAEAAAABAAAADwAAAAZMb2NrZWQAAA=="]]`

`Disputed` appears as a `to` value from `flag_dispute` and as the restored
status only through `dispute_ended.restored`, never as a `status_changed.from`
on a resume: `resolve_dispute`/`expire_dispute_window` transition
`Disputed -> pre_dispute_status`.

### `payout`

A balance-moving transfer to a party in a terminal or payout path. One event per
non-zero leg; `settle` can emit two in one call (cooperative payment and buyer
shortfall refund).

- Topics: `[symbol("payout"), reason: Symbol @topic]`
- Data: `{ to: Address, amount: i128 }`
- `reason` values:

  | `reason` | Emitted by | Recipient |
  | --- | --- | --- |
  | `coop_pay` | `settle` | cooperative |
  | `refund` | `settle` | buyer |
  | `cancel` | `cancel`, `cancel_with_unwind` | buyer |
  | `exp_rem` | `expire_remainder_window`, `expire_remainder_with_bounty` | cooperative |
  | `exp_flr` | `expire_floor_topup_window` | cooperative |
  | `exp_fx` | `expire_fx_shortfall_window`, `expire_fx_shortfall_with_bounty` | cooperative |
  | `forfeit` | `reclaim_on_nondelivery` | buyer |
  | `exp_del` | `expire_delivery_window`, `expire_delivery_with_bounty` | buyer |
  | `ruling` | `arbiter_rule`, `tally_panel` | cooperative and/or buyer |
  | `spl_coop` | `resolve_dispute_split`, `arbiter_rule_split` | cooperative |
  | `spl_buy` | `resolve_dispute_split`, `arbiter_rule_split` | buyer |
  | `arb_pay` | `arbiter_rule_split` | configured arbiter (fee + returned bond) |
  | `fee_ref` | `resolve_dispute`, `resolve_dispute_split`, `expire_dispute_window`, `forfeit_arbiter_bond` | buyer / cooperative (refunded arbiter fee) |
  | `bond_ret` | `resolve_dispute`, `resolve_dispute_split` | configured arbiter (bond returned on early settlement) |
  | `bond_forf` | `forfeit_arbiter_bond` | buyer / cooperative (50/50 split of forfeited no-show bond) |
  | `yield` | terminal paths, `retry_withdrawal` | buyer / cooperative (yield share per `YieldRecipient`, #430) |
  | `adv_claim` | `retry_withdrawal`, later money-moving calls | cooperative (a tranche claim that was queued as pending, #431) |
  | `adv_recl` | `retry_withdrawal`, later money-moving calls | buyer (a tranche reclaim that was queued as pending, #431) |

  Under a receivable assignment (#432) a cooperative leg (`coop_pay`,
  `spl_coop`, `exp_rem`, `exp_fx`) is split: the lender's part is emitted first
  with the **same** reason and `to: lender`. A pending payout keeps its
  original reason when it is finally paid by `retry_withdrawal`. Supplies to
  and withdrawals from the pool are visible as the settlement token's own
  `transfer` events between the escrow and the pool address.

- RPC filter (all): `topics: [["AAAADwAAAAZwYXlvdXQAAA=="]]`

### `tranche_added`

- Topics: `[symbol("tranche_added"), tranche: u32 @topic]` (`3`, `4`, ...)
- Data: `{ bps: u32, amount: i128, deadline: u64 }`
- Emitted by `add_tranche` after the buyer's funding transfer and window open.
- RPC filter (all): `topics: [["AAAADwAAAA10cmFuY2hlX2FkZGVkAAAA"]]`

### `tranche_claimed`

- Topics: `[symbol("tranche_claimed"), tranche: u32 @topic]` (`1`, `2`, or an added tranche index)
- Data: `{ to: Address, amount: i128 }`
- Emitted by `claim_advance_1` / `claim_advance_2` after the transfer.
- RPC filter (all): `topics: [["AAAADwAAAA90cmFuY2hlX2NsYWltZWQA"]]`

### `tranche_reclaimed`

- Topics: `[symbol("tranche_reclaimed"), tranche: u32 @topic]` (`1`, `2`, or an added tranche index)
- Data: `{ to: Address, amount: i128 }`
- Emitted by `reclaim_advance_1` / `reclaim_advance_2` after the refund.
- RPC filter (all): `topics: [["AAAADwAAABF0cmFuY2hlX3JlY2xhaW1lZAAAAA=="]]`

### `remainder_funded`

- Topics: `[symbol("remainder_funded")]`
- Data: `{ from: Address, amount: i128 }`
- Emitted by `fund_remainder`. Not emitted for a zero remainder (#275), since
  no transfer happened.
- RPC filter (all): `topics: [["AAAADwAAABByZW1haW5kZXJfZnVuZGVk"]]`

### `fx_shortfall_funded`

- Topics: `[symbol("fx_shortfall_funded")]`
- Data: `{ from: Address, amount: i128 }`
- Emitted by `fund_fx_shortfall` after the top-up transfer.
- RPC filter (all): `topics: [["AAAADwAAABNmeF9zaG9ydGZhbGxfZnVuZGVkAA=="]]`

### `buyer_reassigned`

- Topics: `[symbol("buyer_reassigned"), previous: Address @topic, new_buyer: Address @topic]`
- Data: empty map
- Emitted by `reassign_buyer` and `transfer_buyer` after the write. No funds move.
- RPC filter (all): `topics: [["AAAADwAAABBidXllcl9yZWFzc2lnbmVk"]]`

### `buyer_approval_set`

- Topics: `[symbol("buyer_approval_set"), candidate: Address @topic]`
- Data: `{ approved: bool }`
- Emitted by `set_buyer_approval`, including when the value does not change.
- RPC filter (all): `topics: [["AAAADwAAABJidXllcl9hcHByb3ZhbF9zZXQAAA=="]]`

### `cover_set`

- Topics: `[symbol("cover_set")]`
- Data: `{ cover: Option<Address> }`, where `None` means detached
- Emitted by `set_cover`. No funds move. The cover contract publishes its own
  `cover_activated` and `cover_paid`.
- RPC filter (all): `topics: [["AAAADwAAAAljb3Zlcl9zZXQAAAA="]]`

### `dispute_flagged`

- Topics: `[symbol("dispute_flagged"), flagger: Address @topic]`
- Data: `{ pre_status: Status, deadline: u64, reason_code: Option<u32> }`
- Emitted by `flag_dispute`. `deadline` is the dispute window's end, computed
  from `remainder_window_secs`. `reason_code` is optional (#445).
- RPC filter (all): `topics: [["AAAADwAAAA9kaXNwdXRlX2ZsYWdnZWQA"]]`

### `dispute_ended`

- Topics: `[symbol("dispute_ended"), outcome: DisputeOutcome @topic]`
- Data: `{ restored: Status }`
- Emitted by `resolve_dispute` (`Resolved`), `expire_dispute_window`
  (`Expired`), `resolve_dispute_split` (`Split`, `restored = SettledBySplit`),
  and `arbiter_rule_split` (`Arbitrated`, `restored = SettledBySplit`).
- RPC filter (all): `topics: [["AAAADwAAAA1kaXNwdXRlX2VuZGVkAAAA"]]`
- RPC filter (expired only): `topics: [["AAAADwAAAA1kaXNwdXRlX2VuZGVkAAAA"], ["AAAAEAAAAAEAAAABAAAADwAAAAdFeHBpcmVkAA=="]]`

### `evidence_added`

- Topics: `[symbol("evidence_added"), submitter: Address @topic]`
- Data: `{ evidence_hash: BytesN<32>, index: u32 }`
- Emitted by `flag_dispute` (when `evidence_hash` is `Some`) and `add_evidence`
  whenever a named party anchors a 32-byte evidence digest on chain (#445).
- RPC filter (all): `topics: [["AAAADwAAAA5ldmlkZW5jZV9hZGRlZAAA"]]`

### `dispute_split_settled`

- Topics: `[symbol("dispute_split_settled"), outcome: DisputeOutcome @topic]`
- Data: `{ cooperative_bps: u32, cooperative_amount: i128, buyer_amount: i128 }`
- Emitted by `resolve_dispute_split` (`Split`) and `arbiter_rule_split`
  (`Arbitrated`) when a disputed commitment terminates in `SettledBySplit` (#443).
- RPC filter (all): `topics: [["AAAADwAAABVkaXNwdXRlX3NwbGl0X3NldHRsZWQAAAA="]]`

### `arbiter_configured`

- Topics: `[symbol("arbiter_configured"), arbiter: Address @topic]`
- Data: `{ fee_amount: i128, buyer_fee_bps: u32, bond_amount: i128, ruling_window_secs: u64 }`
- Emitted once in `Draft` by `configure_arbitration` (#446).
- RPC filter (all): `topics: [["AAAADwAAABJhcmJpdGVyX2NvbmZpZ3VyZWQAAA=="]]`

### `arbiter_fee_funded`

- Topics: `[symbol("arbiter_fee_funded"), payer: Address @topic]`
- Data: `{ amount: i128, fully_funded: bool }`
- Emitted by `fund_arbiter_fee` after a party escrows its share of the
  arbitration fee (#446).
- RPC filter (all): `topics: [["AAAADwAAABJhcmJpdGVyX2ZlZV9mdW5kZWQAAA=="]]`

### `arbiter_accepted`

- Topics: `[symbol("arbiter_accepted"), arbiter: Address @topic]`
- Data: `{ bond_amount: i128, ruling_deadline: u64 }`
- Emitted by `accept_arbitration` when the arbiter posts the no-show bond and
  opens the ruling window (#446).
- RPC filter (all): `topics: [["AAAADwAAABBhcmJpdGVyX2FjY2VwdGVk"]]`

### `arbiter_bond_forfeited`

- Topics: `[symbol("arbiter_bond_forfeited"), arbiter: Address @topic]`
- Data: `{ buyer_bond: i128, cooperative_bond: i128, buyer_fee_refund: i128, cooperative_fee_refund: i128 }`
- Emitted by `forfeit_arbiter_bond` after `ruling_deadline` passes without a
  ruling (#446).
- RPC filter (all): `topics: [["AAAADwAAABZhcmJpdGVyX2JvbmRfZm9yZmVpdGVkAAA="]]`

### `fx_resolved`

- Topics: `[symbol("fx_resolved")]`
- Data: `{ rate: i128, raw_rate: i128, rate_timestamp: u64, fx_adjusted_total: i128, shortfall: i128, deadline: u64 }`
- Emitted once by `resolve_fx_shortfall`. `deadline` is `0` when `shortfall` is
  `0` (no top-up window needed). `raw_rate` is the oracle's quote; `rate` is
  the rate the conversion used, i.e. `raw_rate` clamped into the FX collar
  (`OracleConfig::fx_floor` / `fx_cap`, #421). The two are equal when no
  collar is set or the quote is inside it.
- RPC filter (all): `topics: [["AAAADwAAAAtmeF9yZXNvbHZlZAA="]]`

### `fx_quote_stale_changed`

- Topics: `[symbol("fx_quote_stale_changed")]`
- Data: `{ stale: bool }`
- Emitted by `refresh_fx_quote_status` **only when the flag changes**; a probe
  that re-observes the same freshness state writes storage but emits nothing.
- RPC filter (all): `topics: [["AAAADwAAABZmeF9xdW90ZV9zdGFsZV9jaGFuZ2VkAAA="]]`

### `delivery_confirmed`

- Topics: `[symbol("delivery_confirmed"), grade_index: u32 @topic]`
- Data: `{ delivered_quantity: u32, settlement_bps: u32, evidence: Option<DeliveryEvidence> }`
- Emitted by `confirm_delivery` and `confirm_delivery_with_evidence`. These
  three values are the trust anchor for every downstream payout calculation;
  per-member allocation hashes stay off-chain (see
  `docs/allocation-salt-analysis.md`).
- `evidence` (#411) is `None` (`Void`) after `confirm_delivery`. After
  `confirm_delivery_with_evidence` it is
  `{ aflatoxin_ppb: u32, evidence_hash: BytesN<32>, moisture_bp: u32 }`: the
  aflatoxin result in parts per billion, the SHA-256 of the lab sheet or other
  documents kept off chain, and the moisture reading in basis points. Indexers
  written before #411 that read the data map by key keep working; ones that
  check the map's size must accept the third key.
- RPC filter (all): `topics: [["AAAADwAAABJkZWxpdmVyeV9jb25maXJtZWQAAA=="]]`

### `allocation_recorded`

- Topics: `[symbol("allocation_recorded")]`
- Data: `{ member_count: u32, total_share_bps: u32 }`
- Emitted by `set_allocation`. Aggregate shape only — individual member hashes
  are not in the event.
- RPC filter (all): `topics: [["AAAADwAAABNhbGxvY2F0aW9uX3JlY29yZGVkAA=="]]`

### `allocation_root_set`

- Topics: `[symbol("allocation_root_set")]`
- Data: `{ member_count: u32, root: BytesN<32>, total_share_bps: u32 }`
- The root commits to every member's salted hash, share and wallet (`transparency-ladder.md` §5). `member_count` and `total_share_bps` are copied from the recorded allocation.
- RPC filter (all): `topics: [["AAAADwAAABNhbGxvY2F0aW9uX3Jvb3Rfc2V0AA=="]]`

### `member_pool_funded_event`

- Topics: `[symbol("member_pool_funded_event")]`
- Data: `{ amount: i128, claim_deadline: u64, total_share_bps: u32 }`
- The Rust type is `MemberPoolFundedEvent`, hence the topic. In Rung 2 `amount` is the allocated share of the payment; in Rung 3 it is the payment less the cooperative's margin (`transparency-ladder.md` §14). The rest of the payment goes to the cooperative in the same call as a `coop_pay` `payout`.
- RPC filter (all): `topics: [["AAAADwAAABhtZW1iZXJfcG9vbF9mdW5kZWRfZXZlbnQ="]]`

### `member_advance_funded`

- Topics: `[symbol("member_advance_funded"), tranche: u32 @topic]`
- Data: `{ amount: i128, pool_funded: i128 }`
- Emitted when an advance tranche is claimed on a commitment with an allocation root (#384, `transparency-ladder.md` §7a): `amount` is the members' part of the tranche, kept in the contract for them to claim, and `pool_funded` the pool's running total. It comes just before the tranche's `tranche_claimed`, whose `amount` is still the whole tranche; the cooperative received the difference. An API issuing vouchers on observed claims sizes the cooperative's vouchers from that difference.
- RPC filter (all): `topics: [["AAAADwAAABVtZW1iZXJfYWR2YW5jZV9mdW5kZWQAAAA="]]`

### `share_claimed`

- Topics: `[symbol("share_claimed"), member_hash: BytesN<32> @topic, wallet: Address @topic]`
- Data: `{ amount: i128, pool_remaining: i128 }`
- `amount = floor(funded × share_bps / total_share_bps)` less what the member was already paid by earlier claims of advance shares (#384). `pool_remaining` lets an indexer reconcile without replaying every claim.
- RPC filter (all): `topics: [["AAAADwAAAA1zaGFyZV9jbGFpbWVkAAAA"]]`

### `share_pushed`

- Topics: `[symbol("share_pushed"), member_hash: BytesN<32> @topic, wallet: Address @topic]`
- Data: `{ amount: i128 }`
- Same amount a claim would pay. Only a leaf whose wallet is the member's bound wallet is pushed (`bind_member_wallet`, #379).
- RPC filter (all): `topics: [["AAAADwAAAAxzaGFyZV9wdXNoZWQ="]]`

### `share_to_cooperative`

- Topics: `[symbol("share_to_cooperative"), member_hash: BytesN<32> @topic]`
- Data: `{ amount: i128 }`
- The Rung 3 fallback: the cooperative committed its own address as the member's wallet in the leaf, and now owes the member off chain. One event per member, so an auditor can see exactly who was paid through the cooperative.
- RPC filter (all): `topics: [["AAAADwAAABRzaGFyZV90b19jb29wZXJhdGl2ZQ=="]]`

### `member_wallet_bound`

- Topics: `[symbol("member_wallet_bound"), member_hash: BytesN<32> @topic]`
- Data: `{ wallet: Address }`
- Signed by the wallet and the cooperative. Only the salted hash and the address — never PII. A binding routes no money: pushes still go only to the wallet in the member's leaf.
- RPC filter (all): `topics: [["AAAADwAAABNtZW1iZXJfd2FsbGV0X2JvdW5kAA=="]]`

### `allocation_remainder`

- Topics: `[symbol("allocation_remainder")]`
- Data: `{ amount: i128, recipient: Address }`
- The part of the sweep that is rounding — what flooring every recorded member's share left over, under one unit per member — as opposed to unclaimed shares. Emitted with `amount: 0` too. `recipient` is the cooperative. Policy: `transparency-ladder.md` §7 and §14.
- RPC filter (all): `topics: [["AAAADwAAABRhbGxvY2F0aW9uX3JlbWFpbmRlcg=="]]`

### `member_pool_swept`

- Topics: `[symbol("member_pool_swept")]`
- Data: `{ amount: i128, unclaimed_members: u32 }`
- `amount` includes the rounding remainder reported by `allocation_remainder` in the same call.
- RPC filter (all): `topics: [["AAAADwAAABFtZW1iZXJfcG9vbF9zd2VwdAAAAA=="]]`

### `oracle_config_replaced`

- Topics: `[symbol("oracle_config_replaced")]`
- Data: `{ new_oracle_contract: Address }`
- Emitted by `replace_oracle_config` after the consented swap. The old config
  is not retained; read it from the previous `initialize` transaction's
  arguments if needed.
- RPC filter (all): `topics: [["AAAADwAAABZvcmFjbGVfY29uZmlnX3JlcGxhY2VkAAA="]]`

### `dispute_escalated`

- Topics: `[symbol("dispute_escalated"), arbiter: Address @topic, reason: DisputeReason @topic]`
- Data: `{ escalated_at: u64 }`
- Emitted by `escalate_dispute` once `now > escalation_deadline`, or
  automatically by `arbiter_rule` if `escalate_dispute` was not called first.
- RPC filter (all): `topics: [["AAAADwAAABFkaXNwdXRlX2VzY2FsYXRlZAAAAA=="]]`

### `dispute_ruled`

- Topics: `[symbol("dispute_ruled"), arbiter: Address @topic, reason: DisputeReason @topic]`
- Data: `{ buyer_amount: i128, coop_amount: i128, outcome: RulingOutcome, target_status: Status }`
- Emitted by `arbiter_rule` after applying a binding ruling and executing any
  payout transfers (`buyer_amount + coop_amount == balance` for terminal
  outcomes, both `0` for `Resume`). `balance` is the deal principal: arbitration
  fees and bond are returned separately.
- RPC filter (all): `topics: [["AAAADwAAAA1kaXNwdXRlX3J1bGVkAAAA"]]`

### `panel_vote_committed`

- Topics: `[symbol("panel_vote_committed"), arbiter: Address @topic]`
- Data: `{ commitment: BytesN<32> }`
- The hash reveals nothing about the vote if the arbiter's salt is random.
- RPC filter (all): `topics: [["AAAADwAAABRwYW5lbF92b3RlX2NvbW1pdHRlZA=="]]`

### `panel_vote_revealed`

- Topics: `[symbol("panel_vote_revealed"), arbiter: Address @topic]`
- Data: `{ coop_bps: u32, outcome: RulingOutcome }`
- RPC filter (all): `topics: [["AAAADwAAABNwYW5lbF92b3RlX3JldmVhbGVkAA=="]]`

### `panel_ruled`

- Topics: `[symbol("panel_ruled"), reason: DisputeReason @topic]`
- Data: `{ buyer_amount: i128, coop_amount: i128, outcome: RulingOutcome, target_status: Status, votes: u32 }`
- `votes` is the number of matching revealed votes. Amounts follow the same
  rule as `dispute_ruled`.
- RPC filter (all): `topics: [["AAAADwAAAAtwYW5lbF9ydWxlZAA="]]`

### `escrow_rolled_over`

- Topics: `[symbol("escrow_rolled_over"), previous_escrow: Address @topic, new_escrow: Address @topic]`
- Data: `{ buyer: Address, cooperative: Address }`
- Emitted by `initialize_rollover` (and by `FactoryContract::rollover` /
  `rollover_into`) when a new season's commitment links to its settled
  predecessor escrow.
- RPC filter (all): `topics: [["AAAADwAAABJlc2Nyb3dfcm9sbGVkX292ZXIAAA=="]]`

### `floor_topup_required`

- Topics: `[symbol("floor_topup_required")]`
- Data: `{ amount: i128, deadline: u64 }`
- Emitted when a non-oracle commitment with `floor_price_per_unit > 0` reaches
  `Delivered` with resolved tranches and the floor guarantee exceeds the
  currently escrowed balance (#451).

### `floor_topup_funded`

- Topics: `[symbol("floor_topup_funded")]`
- Data: `{ from: Address, amount: i128 }`
- Emitted by `fund_floor_topup` after the buyer transfers the floor-price top-up
  into escrow (#451).

### `cancelled_with_unwind`

- Topics: `[symbol("cancelled_with_unwind")]`
- Data: `{ unwind: UnwindTerms, claimed_advances: i128, returned_escrow: i128 }`
- Emitted by `cancel_with_unwind` after mutual cancellation with the PRD §7
  defined unwind schedule (`Forgiven`, `OffsetAgainstSuccessor(Address)`, or
  `RepaidByDate(u64)`) (#452). Off-chain reputation indexers treat this outcome
  as **no penalty** to either party (same as `cancel`).

### `caller_bounty_paid`

- Topics: `[symbol("caller_bounty_paid"), reason: Symbol @topic]`
- Data: `{ caller: Address, amount: i128 }`
- Emitted by `expire_remainder_with_bounty`,
  `expire_fx_shortfall_with_bounty`, `expire_delivery_with_bounty`,
  and `expire_floor_topup_window` when `caller_bounty_bps > 0` and a non-zero
  bounty is transferred to `caller` out of the swept balance (#453). `reason`
  matches the companion `payout` event (`exp_rem`, `exp_fx`, `exp_del`,
  `exp_flr`). Not emitted when `caller_bounty_bps == 0` or the computed bounty
  is zero.

### `draft_expired`

- Topics: `[symbol("draft_expired")]`
- Data: `{ draft_deadline: u64, allocation_released: bool }`
- Emitted by `expire_draft` when an unlocked `Draft` commitment is closed
  strictly after `draft_deadline` (#454). `allocation_released` is `true` if a
  pre-lock `DataKey::Allocation` persistent entry was removed.

### `depeg_breaker_configured`

- Topics: `[symbol("depeg_breaker_configured")]`
- Data: `{ oracle_contract: Address, peg_price: i128, depeg_threshold_bps: u32, max_hold_secs: u64, buyer_loss_share_bps: u32 }`
- Emitted once by `configure_depeg_breaker`, in `Draft`, after buyer +
  cooperative agree the breaker (#417).
- RPC filter (all): `topics: [["AAAADwAAABhkZXBlZ19icmVha2VyX2NvbmZpZ3VyZWQ="]]`

### `peg_hold_entered`

- Topics: `[symbol("peg_hold_entered")]`
- Data: `{ price: i128, expires_at: u64 }`
- Emitted by `check_peg` when it opens the commitment's peg hold (#417).
  `price` is the off-peg quote it read, or `0` if the oracle could not be read.
  `settle` refuses with `PegHoldActive` while `now <= expires_at`.
- RPC filter (all): `topics: [["AAAADwAAABBwZWdfaG9sZF9lbnRlcmVk"]]`

### `peg_hold_recovered`

- Topics: `[symbol("peg_hold_recovered")]`
- Data: `price: i128` (single value)
- Emitted by `check_peg` when a fresh quote back inside the band closes an open
  hold (#417) — the oracle-driven exit.
- RPC filter (all): `topics: [["AAAADwAAABJwZWdfaG9sZF9yZWNvdmVyZWQAAA=="]]`

### `depeg_loss_allocated`

- Topics: `[symbol("depeg_loss_allocated")]`
- Data: `{ price: i128, unadjusted: i128, adjusted: i128 }`
- Emitted by `settle` when the hold ran out with the token still off its peg
  and the agreed loss-allocation rule was applied (#417). `unadjusted` is the
  cooperative's token payment before the rule, `adjusted` after it; the
  difference came out of (or went back to) the buyer's refund in the
  companion `payout` events.
- RPC filter (all): `topics: [["AAAADwAAABRkZXBlZ19sb3NzX2FsbG9jYXRlZA=="]]`

---

## Reading the stream

`tools/event-timeline/` pages `getEvents`, decodes every event against the
contract spec embedded in the WASM, and prints a ledger/order/time timeline.
That is the reference implementation of the topic layout above and the fastest
way to check a testnet deployment:

```sh
cd tools/event-timeline
npm install
npx tsx event-timeline.ts --contract-id C... --rpc-url https://soroban-testnet.stellar.org
```

Two notes for indexers:

- Soroban's RPC only retains events for a bounded ledger window. Start from a
  ledger at or after the contract's deployment and page forward; `getEvents`
  does not go backwards indefinitely.
- A `StatusChanged` event with `from == to` is not published: every emitter is
  a real transition through `set_status`. Payout/funding events are conditional
  on a non-zero amount, so reconstruct balances from `payout`,
  `tranche_claimed`, `tranche_reclaimed`, `remainder_funded` and
  `fx_shortfall_funded`, not from the mere presence of a call.

## Changing an event

1. Change the Rust event type or its `#[topic]` placement.
2. Run `BLESS_EVENTS_SNAPSHOT=1 cargo test -p harvestlock-escrow --test events_snapshot`
   and review the diff — every changed line is a consumer-visible change.
3. Update this document's section for that event and, per
   [versioning.md](./versioning.md) §2.2, label the deployment MINOR
   **BREAKING**.
4. Commit the snapshot change in the same PR as the Rust change.

### `yield_configured`

- Topics: `[symbol("yield_configured"), pool: Address @topic]`
- Data: `{ loss_bearer: LossBearer, max_utilisation_bps: u32, recipient: YieldRecipient }`

### `yield_distributed`

- Topics: `[symbol("yield_distributed")]`
- Data: `{ buyer_amount: i128, cooperative_amount: i128, recipient: YieldRecipient, total: i128 }`
- `buyer_amount + cooperative_amount == total`. Emitted on every terminal path
  of a yield-configured commitment, with zeros if nothing is distributable yet.

### `withdrawal_pending`

- Topics: `[symbol("withdrawal_pending"), reason: Symbol @topic]`
- Data: `{ amount: i128, to: Address }`
- `amount` is the part of the payout that was queued, not the whole payout.

### `yield_loss_realized`

- Topics: `[symbol("yield_loss_realized")]`
- Data: `{ bearer: LossBearer, loss: i128, unabsorbed: i128 }`

### `receivable_assigned`

- Topics: `[symbol("receivable_assigned"), cooperative: Address @topic, lender: Address @topic]`
- Data: `{ amount_cap: i128 }`

### `receivable_revoked`

- Topics: `[symbol("receivable_revoked"), cooperative: Address @topic, lender: Address @topic]`
- Data: `{ paid: i128 }`
