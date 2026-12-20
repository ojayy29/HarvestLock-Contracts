# HarvestLock Escrow Contract — Machine-Readable Interface Specification

This document provides a machine-consumable specification of all public methods on the `EscrowContract` in the HarvestLock escrow contract (Soroban). The format is JSON with a human-readable markdown preface.

## Specification Format

```json
{
  "contract": "HarvestLockEscrow",
  "version": "0.1.0",
  "methods": [
    { ... },  // one entry per public method
    ...
  ]
}
```

Each method entry has the following fields:

- **name** (string): The function name as it appears in the contract.
- **args** (array of objects): Each argument has a `name` and `type`. Types follow the Rust/Soroban type system as documented in the contract's `#[contracterror]` and type definitions.
- **returns** (string): The primary return type as a Rust type name (e.g., `Result<(), Error>`, `Status`, `Vec<AllocationMember>`).
- **errors** (array of strings): The `Error` variants that this method can return, listed by their constant name (e.g., `["InvalidState", "RemainderNotFunded"]`). Omitted if the method never returns an `Error` (only `Ok`).
- **state_transition** (object, optional): The from→to status transition this method enables, if applicable. Fields: `from` (Status), `to` (Status).
- **auth_requirement** (string, optional): Which party must authorize the call, or "permissionless" if no auth is required.

---

## Method Specifications

### 1. `initialize`

```json
{
  "name": "initialize",
  "args": [
    { "name": "buyer", "type": "Address" },
    { "name": "cooperative", "type": "Address" },
    { "name": "warehouse_operator", "type": "Address" },
    { "name": "token", "type": "Address" },
    { "name": "terms", "type": "CommitmentTerms" },
    { "name": "meta", "type": "CommitmentMeta" },
    { "name": "oracle_config", "type": "Option<OracleConfig>" },
    { "name": "price_index_config", "type": "Option<PriceIndexConfig>" }
  ],
  "returns": "Result<(), Error>",
  "errors": ["AlreadyInitialized", "ZeroAmount", "InvalidBps", "InvalidWindow", "InvalidQuantity", "InvalidGradeSchedule", "GradeScheduleTooLong", "InvalidFloorPrice", "InvalidCallerBounty", "InvalidOracleConfig", "InvalidPriceIndexConfig", "InvalidCoopMargin"],
  "state_transition": { "from": "Draft", "to": "Locked" },
  "auth_requirement": "buyer"
}
```

*Creates the commitment in `Draft`. No funds move yet. Requires the buyer's auth. `meta` is the immutable `CommitmentMeta` (#456), exposed by `get_metadata` and `get_commitment_view` and published in `commitment_created`. `price_index_config` optionally enables an index-linked settlement adjustment within an agreed band (#455).*

`CommitmentTerms` is the one agreed-terms struct (#270), shared with
`get_commitment_view`'s `terms` field so generated clients, indexers and this
document all use the same field names:

| field | type | meaning |
|---|---|---|
| `total_amount` | `i128` | the deal's total value; `> 0` and `<= MAX_TOTAL_AMOUNT` |
| `advance1_bps` | `u32` | basis points of `total_amount` released at lock-in |
| `advance2_bps` | `u32` | basis points released at the mid-season checkpoint; `advance1_bps + advance2_bps <= 10_000` |
| `claim_window_secs` | `u64` | how long the cooperative has to claim an opened advance; `> 0` |
| `remainder_window_secs` | `u64` | how long the buyer has to fund the remainder (also the FX cure window and the dispute-freeze bound); `> 0` |
| `delivery_window_secs` | `u64` | how long after creation the cooperative has to reach `Delivered`; `> 0` |
| `contracted_quantity` | `u32` | contracted quantity in caller-defined units; `> 0` |
| `grade_price_bps` | `Vec<u32>` | grade -> price multiplier schedule; non-empty, at most `MAX_GRADE_ENTRIES` entries, every entry `<= 10_000` |
| `floor_price_per_unit` | `i128` | minimum guaranteed payout per delivered unit in settlement-token units regardless of grade (#451); `0` = disabled, must be in `0..=total_amount` |
| `caller_bounty_bps` | `u32` | caller bounty in basis points paid out of swept balances on permissionless terminal expiry calls (#453); `0` = disabled, capped at `MAX_CALLER_BOUNTY_BPS` (`100`) |
| `draft_expiry_secs` | `u64` | optional lifetime in seconds for an unlocked `Draft` commitment (#454); `0` = no expiry |

Before #270 these eight terms were positional arguments. Three adjacent
`u64` windows and two adjacent `u32` bps values meant a swap type-checked and
silently produced a different deal; named fields make that impossible, and
the generated bindings carry the names through. `initialize`'s `terms` is the
same type `get_commitment_view` returns, so a client can round-trip the
values it reads without renaming a single field.

### 2. `get_oracle_config`

```json
{
  "name": "get_oracle_config",
  "args": [],
  "returns": "Result<Option<OracleConfig>, Error>",
  "errors": ["NotInitialized"],
  "state_transition": null,
  "auth_requirement": "permissionless"
}
```

*No auth required — read-only view, callable by anyone.*

Choose the provider with `oracle_contract`. Set exactly one asset field.
The other field can be absent on input or encoded as void.

See [`fx.md`](./fx.md) for the full decision tree, worked NGN/USDC
examples, and the generated fault matrix.

| Reflector feed | `price_asset` | `stellar_asset` | Argument to `lastprice` |
| --- | --- | --- | --- |
| Fiat or CEX | Symbol, e.g. EUR | None | `Other(symbol)` |
| Stellar DEX | None | Token contract address | `Stellar(address)` |

The Protocol 30 decoder accepts the earlier four-field fiat map. Newly
encoded maps include both keys. Update Rust struct literals to wrap the
symbol in `Some` and set `stellar_asset: None` for fiat. Regenerate typed
clients before using the new interface. Older contracts still require
their original encoders. Choose a provider whose base matches the intended
settlement units. Selecting the feed does not convert between bases.

#### Second source (#419)

| Field | Meaning |
| --- | --- |
| `secondary_oracle` | Another SEP-40 contract quoting the same currency pair. Must differ from `oracle_contract`. |
| `max_divergence_bps` | `1..=10_000`. Required with `secondary_oracle`, refused without it. |
| `secondary_price_asset` / `secondary_stellar_asset` | At most one, only if the second source names the asset differently. With neither, the primary's asset is used. |

`max_age_secs` applies to both sources. Both must quote in the same base; the
contract cannot check that.

| Sources | Rate |
| --- | --- |
| Both usable, gap within `max_divergence_bps` of the lower price | Median of the two, i.e. their midpoint, with the older timestamp |
| Both usable, gap larger | `OraclePricesDiverged`; nothing resolves until they agree |
| One usable (the other stale, down, unquoted or returning nonsense) | The usable one, alone |
| Neither usable | `OracleStale` if either is stale, otherwise the primary's error |

In the third row no divergence check is possible, so the protection is only as
good as the surviving source. The alternative, refusing, would let either
oracle's outage block settlement.

Each price is rescaled from its own oracle's `decimals()` to 14 decimals before
comparison, so `oracle_rate`, `fx_recorded_price` and the `FxResolved` rate are
always at 14 decimals when `secondary_oracle` is set. The collar bounds
`fx_floor` and `fx_cap` must then be given at 14 decimals as well.

#### Time-weighted rate (#420)

Setting both `twap_records` (`2..=12`) and `twap_window_secs` (> 0) replaces
each source's `lastprice` with an average over `prices(asset, twap_records)`.
Each record's price is weighted by the time it was in force inside the window,
up to the next record and for at most `max_age_secs`. A gap in the history
therefore drops out instead of adding weight to the print before it.

- The newest record must be no older than `max_age_secs` (`OracleStale`).
- Less than half of `twap_window_secs` covered is `OracleHistoryTooThin`.
- A non-positive price, or records not ordered newest first, is
  `OraclePriceInvalid`.
- Choose them so that `(twap_records - 1) * oracle resolution` is about
  `twap_window_secs`. Terms that could never cover half the window
  (`twap_records * max_age_secs`) are refused as `InvalidOracleConfig`.

With both options set, each source is averaged first and the averages compared.
All six fields may be absent on input, which means single source and last price.

### 3. `replace_oracle_config`

```json
{
  "name": "replace_oracle_config",
  "args": [
    { "name": "new_config", "type": "OracleConfig" }
  ],
  "returns": "Result<(), Error>",
  "errors": ["InvalidState", "FxAlreadyResolved", "OracleNotConfigured", "InvalidOracleConfig"],
  "state_transition": null,
  "auth_requirement": "buyer_and_cooperative"
}
```

*Replaces a broken oracle configuration (#215), e.g. an unreachable oracle contract. Only legal in `Delivered` while `fx_resolved` is false, and only on a commitment that already has an oracle configured. The new config must specify exactly one asset, a positive quote age limit and a denomination in `1..=MAX_DENOMINATED_AMOUNT`. A change of provider, asset, second-source or TWAP terms clears the old delivery quote and staleness flag. Resolution then reads the new configuration. Changing only `max_age_secs` or `denominated_amount` preserves the recorded rate. Requires both the buyer's and the cooperative's auth. Emits `OracleConfigReplaced`.*

### 4. `oracle_rate`

```json
{
  "name": "oracle_rate",
  "args": [],
  "returns": "Result<OracleRate, Error>",
  "errors": ["OracleNotConfigured", "OracleUnavailable", "OraclePriceUnavailable", "OraclePriceInvalid", "OracleStale", "OracleTimestampInFuture", "OracleConversionOutOfRange", "OraclePricesDiverged", "OracleHistoryTooThin"],
  "state_transition": null,
  "auth_requirement": "permissionless"
}
```

*Reads the current rate for this commitment's configured oracle asset, enforcing the staleness bound and rejecting quote timestamps later than the ledger timestamp. Pure read against Reflector's own stored history, not a state transition.*

### 5. `set_allocation`

```json
{
  "name": "set_allocation",
  "args": [
    { "name": "members", "type": "Vec<AllocationMember>" }
  ],
  "returns": "Result<(), Error>",
  "errors": ["InvalidState", "AllocationAlreadySet", "InvalidAllocation", "AllocationTooLarge", "MemberAlreadyCommitted"],
  "state_transition": { "from": "Draft", "to": "Draft" },
  "auth_requirement": "cooperative"
}
```

*Cooperative-authored record of member farmers' entitlement shares — PRD's "member allocation ledger capture at lock-in." One-time and immutable once set. Requires cooperative auth.*

### 6. `get_allocation`

```json
{
  "name": "get_allocation",
  "args": [],
  "returns": "Result<Vec<AllocationMember>, Error>",
  "errors": ["AllocationNotSet"],
  "state_transition": null,
  "auth_requirement": "permissionless"
}
```

*No auth required — read-only view, callable by anyone.*

### 7. `extend_delivery_deadline`

```json
{
  "name": "extend_delivery_deadline",
  "args": [
    { "name": "new_deadline", "type": "u64" }
  ],
  "returns": "Result<(), Error>",
  "errors": ["InvalidState", "DeliveryDeadlinePassed", "DeliveryDeadlineNotExtended"],
  "state_transition": null,
  "auth_requirement": "buyer_and_cooperative"
}
```

*Moves `delivery_deadline` later by mutual consent while the deal is pre-delivery (`Locked` through `ReadyForDelivery`) and the current deadline has not passed. Monotonic: `new_deadline` must be strictly later than the current deadline, so time already promised to the cooperative can never be taken back. Requires both the buyer's and the cooperative's auth.*

### 8. `lock`

```json
{
  "name": "lock",
  "args": [],
  "returns": "Result<(), Error>",
  "errors": ["InvalidState", "LockAfterDeliveryDeadline", "CoverNotActivated", "AllocationRootRequired"],
  "errors": ["InvalidState", "DraftExpired", "LockAfterDeliveryDeadline", "AllocationRootRequired"],
  "state_transition": { "from": "Draft", "to": "Locked" },
  "auth_requirement": "buyer"
}
```

*Draft → Locked. Pulls the buyer's deposit into the contract — `advance1_bps + advance2_bps` of `total_amount`, not the full amount. No prior SEP-41 `approve()` needed.*

*Refused once `delivery_deadline` has strictly passed (#277): the delivery window counts from `initialize`, not from `lock`, so a late lock would otherwise hand the buyer an immediate `reclaim_on_nondelivery`. The deadline second itself is still in time.*

### 9. `release_advance_1`

```json
{
  "name": "release_advance_1",
  "args": [],
  "returns": "Result<(), Error>",
  "errors": ["InvalidState"],
  "state_transition": { "from": "Locked", "to": "Advance1Released" },
  "auth_requirement": "permissionless"
}
```

*Locked → Advance1Released. Opens tranche 1's claim window — does not move funds. Deliberately not auth-gated.*

### 10. `claim_advance_1`

```json
{
  "name": "claim_advance_1",
  "args": [],
  "returns": "Result<(), Error>",
  "errors": ["InvalidState", "NotYetOpened", "AlreadyClaimed", "AlreadyExpired", "ClaimWindowPassed"],
  "state_transition": null,
  "auth_requirement": "cooperative"
}
```

*Cooperative claims tranche 1, if within the window. Boundary (#111): "within" is inclusive of the deadline instant.*

### 11. `reclaim_advance_1`

```json
{
  "name": "reclaim_advance_1",
  "args": [],
  "returns": "Result<(), Error>",
  "errors": ["InvalidState", "NotYetOpened", "AlreadyClaimed", "AlreadyExpired", "ClaimWindowNotPassed"],
  "state_transition": null,
  "auth_requirement": "buyer"
}
```

*Buyer reclaims tranche 1, if the window has passed unclaimed. Boundary (#111): the exact complement of `claim_advance_1`.*

### 12. `mark_checkpoint`

```json
{
  "name": "mark_checkpoint",
  "args": [],
  "returns": "Result<(), Error>",
  "errors": ["InvalidState"],
  "state_transition": { "from": "Advance1Released", "to": "CheckpointPassed" },
  "auth_requirement": "warehouse_operator"
}
```

*Advance1Released → CheckpointPassed. Requires the warehouse operator's attestation.*

### 13. `release_advance_2`

```json
{
  "name": "release_advance_2",
  "args": [],
  "returns": "Result<(), Error>",
  "errors": ["InvalidState"],
  "state_transition": { "from": "CheckpointPassed", "to": "Advance2Released" },
  "auth_requirement": "permissionless"
}
```

*CheckpointPassed → Advance2Released. Same mechanics as `release_advance_1`, for tranche 2.*

### 14. `claim_advance_2`

```json
{
  "name": "claim_advance_2",
  "args": [],
  "returns": "Result<(), Error>",
  "errors": ["InvalidState", "NotYetOpened", "AlreadyClaimed", "AlreadyExpired", "ClaimWindowPassed"],
  "state_transition": null,
  "auth_requirement": "cooperative"
}
```

*Cooperative claims tranche 2, if within the window. Same inclusive deadline boundary as `claim_advance_1`.*

### 15. `reclaim_advance_2`

```json
{
  "name": "reclaim_advance_2",
  "args": [],
  "returns": "Result<(), Error>",
  "errors": ["InvalidState", "NotYetOpened", "AlreadyClaimed", "AlreadyExpired", "ClaimWindowNotPassed"],
  "state_transition": null,
  "auth_requirement": "buyer"
}
```

*Buyer reclaims tranche 2, if the window has passed unclaimed. Same exclusive deadline boundary as `reclaim_advance_1`.*

### 16. `ready_for_delivery`

```json
{
  "name": "ready_for_delivery",
  "args": [],
  "returns": "Result<(), Error>",
  "errors": ["InvalidState"],
  "state_transition": { "from": "Advance2Released", "to": "ReadyForDelivery" },
  "auth_requirement": "cooperative"
}
```

*Advance2Released → ReadyForDelivery. The cooperative signaling "setting out for delivery" — opens the remainder-payment window. Auth-gated. When the advance split sums to exactly 10 000 bps the deposit already covers `total_amount`, so the remainder is zero and this call marks it funded itself (#275), instead of requiring a `fund_remainder` call that would transfer nothing.*

### 17. `fund_remainder`

```json
{
  "name": "fund_remainder",
  "args": [],
  "returns": "Result<(), Error>",
  "errors": ["InvalidState", "RemainderAlreadyFunded", "RemainderWindowPassed"],
  "state_transition": null,
  "auth_requirement": "buyer"
}
```

*Buyer escrows `total_amount - deposit` — the second half of two-phase funding. Must happen within the window `ready_for_delivery` opened. A zero remainder (advance bps summing to 10 000) is already funded by `ready_for_delivery`, so this refuses with `RemainderAlreadyFunded` rather than transferring zero tokens (#275).*

### 18. `expire_remainder_window`

```json
{
  "name": "expire_remainder_window",
  "args": [],
  "returns": "Result<(), Error>",
  "errors": ["InvalidState", "RemainderAlreadyFunded", "RemainderWindowNotPassed"],
  "state_transition": { "from": "ReadyForDelivery", "to": "Defaulted" },
  "auth_requirement": "permissionless"
}
```

*Buyer-default path: `remainder_deadline` has strictly passed with the remainder never funded. Sweeps whatever's currently escrowed to the cooperative and sets `Defaulted`. Permissionless.*

### 19. `reclaim_on_nondelivery`

```json
{
  "name": "reclaim_on_nondelivery",
  "args": [],
  "returns": "Result<(), Error>",
  "errors": ["InvalidState", "DeliveryDeadlineNotPassed"],
  "state_transition": { "from": "Locked|Advance1Released|CheckpointPassed|Advance2Released|ReadyForDelivery", "to": "Forfeited" },
  "auth_requirement": "buyer"
}
```

*Seller-non-delivery path: `delivery_deadline` has strictly passed without `confirm_delivery` ever having run. Returns whatever's currently escrowed to the buyer and sets `Forfeited`. Buyer-gated.*

### 20. `expire_delivery_window`

```json
{
  "name": "expire_delivery_window",
  "args": [],
  "returns": "Result<(), Error>",
  "errors": ["InvalidState", "DeliveryGraceWindowNotPassed"],
  "state_transition": { "from": "Locked|Advance1Released|CheckpointPassed|Advance2Released|ReadyForDelivery", "to": "Forfeited" },
  "auth_requirement": "permissionless"
}
```

*Permissionless fallback for `reclaim_on_nondelivery` when the buyer's key is lost: once `delivery_deadline + remainder_window_secs` (the grace period) has strictly passed, anyone can return whatever's escrowed to the buyer and set `Forfeited`. Without it, a lost buyer key would lock the funds forever.*

### 21. `confirm_delivery`

```json
{
  "name": "confirm_delivery",
  "args": [
    { "name": "delivered_quantity", "type": "u32" },
    { "name": "grade_index", "type": "u32" }
  ],
  "returns": "Result<(), Error>",
  "errors": ["InvalidState", "RemainderNotFunded", "InvalidGradeIndex"],
  "state_transition": { "from": "ReadyForDelivery", "to": "Delivered" },
  "auth_requirement": "warehouse_operator"
}
```

*ReadyForDelivery → Delivered. Warehouse-operator-attested delivery confirmation. Applies the PRD §7 shortfall/grade adjustment schedule.*

### 22. `confirm_delivery_with_evidence`

```json
{
  "name": "confirm_delivery_with_evidence",
  "args": [
    { "name": "delivered_quantity", "type": "u32" },
    { "name": "grade_index", "type": "u32" },
    { "name": "evidence", "type": "DeliveryEvidence" }
  ],
  "returns": "Result<(), Error>",
  "errors": ["InvalidState", "RemainderNotFunded", "DeliveryDeadlinePassed", "InvalidGradeIndex", "InvalidDeliveryEvidence"],
  "state_transition": { "from": "ReadyForDelivery", "to": "Delivered" },
  "auth_requirement": "warehouse_operator"
}
```

*ReadyForDelivery → Delivered. `confirm_delivery` plus quality evidence (#411): `DeliveryEvidence { moisture_bp, aflatoxin_ppb, evidence_hash }`. `moisture_bp` must be at most 10 000, `aflatoxin_ppb` at most 1 000 000 000, and `evidence_hash` (SHA-256 of the lab sheet or other documents, kept off chain) must not be all zeros, or the call returns `InvalidDeliveryEvidence` before asking for auth. The evidence is stored once, returned as `delivery.evidence` by `get_commitment_view` (schema version 5) and carried in `delivery_confirmed`. The contract checks only that the readings are possible; `grade_index` stays the operator's attestation.*

### 23. `settle`

```json
{
  "name": "settle",
  "args": [],
  "returns": "Result<(), Error>",
  "errors": ["InvalidState", "TrancheUnresolved", "FxNotResolved", "FxShortfallUnfunded", "FloorTopupUnfunded", "PegHoldActive", "DepegDetected", "OracleUnavailable", "OraclePriceUnavailable", "OraclePriceInvalid", "OracleTimestampInFuture", "OracleStale"],
  "state_transition": { "from": "Delivered", "to": "Settled" },
  "auth_requirement": "permissionless"
}
```

*Delivered → Settled. Splits the contract's remaining token balance between the cooperative and a shortfall refund to the buyer. Requires both advance tranches already resolved (claimed or expired). Oracle-configured commitments additionally require `resolve_fx_shortfall` to have run and any found shortfall to be funded. With a depeg circuit breaker agreed (#417), `settle` also reads the settlement token's price: off-peg with no hold yet returns `DepegDetected` (call `check_peg`), an unreadable feed returns the oracle error, an open hold returns `PegHoldActive`, and once the hold has run out with the token still off-peg the agreed loss-allocation rule moves part of the payout between the two legs (emitting `DepegLossAllocated`).*

### 24. `resolve_fx_shortfall`

```json
{
  "name": "resolve_fx_shortfall",
  "args": [],
  "returns": "Result<(), Error>",
  "errors": ["InvalidState", "TrancheUnresolved", "FxAlreadyResolved", "OracleNotConfigured", "OracleUnavailable", "OraclePriceUnavailable", "OraclePriceInvalid", "OracleStale", "OracleTimestampInFuture", "OracleConversionOutOfRange", "OraclePricesDiverged", "OracleHistoryTooThin"],
  "state_transition": null,
  "auth_requirement": "permissionless"
}
```

*PRD §4.2 option (b): reads a fresh oracle rate, reprices `oracle_config.denominated_amount` (adjusted by `settlement_bps`) into the settlement token, and compares that against what's actually escrowed. Computes `fx_shortfall_amount` for `fund_fx_shortfall` to collect. One-time — re-resolving later is not allowed.*

The branch-by-branch walkthrough and worked numbers are in
[`fx.md`](./fx.md).

### 25. `refresh_fx_quote_status`

```json
{
  "name": "refresh_fx_quote_status",
  "args": [],
  "returns": "Result<(), Error>",
  "errors": ["InvalidState", "FxAlreadyResolved", "OracleNotConfigured", "OracleUnavailable", "OraclePriceUnavailable", "OraclePriceInvalid", "OracleTimestampInFuture"],
  "state_transition": null,
  "auth_requirement": "permissionless"
}
```

*Stale-quote probe (#1). Runs the same oracle read `resolve_fx_shortfall` would and records the result in `Commitment::fx_quote_stale`: `true` when the quote is too old, two sources diverge (#419) or a TWAP window is too thinly covered (#420) (`OracleStale` is recorded, not returned), `false` when it is fresh. Emits `FxQuoteStaleChanged` only when the flag changes. Other oracle failures are returned as errors so callers can see why settlement is stuck.*

*Informational only: no guard reads the flag, and `resolve_fx_shortfall` still checks staleness itself. Only legal in `Delivered` on an oracle-configured commitment whose FX step hasn't been resolved yet. Permissionless: it moves no funds, grants nothing and takes no outcome parameter.*

### 26. `fund_fx_shortfall`

```json
{
  "name": "fund_fx_shortfall",
  "args": [],
  "returns": "Result<(), Error>",
  "errors": ["InvalidState", "FxNotResolved", "NoFxShortfall", "FxShortfallAlreadyFunded", "FxShortfallWindowPassed"],
  "state_transition": null,
  "auth_requirement": "buyer"
}
```

*Buyer pays in the shortfall `resolve_fx_shortfall` computed. Buyer-gated, matching `fund_remainder`'s own reasoning. Deadline-inclusive, exactly like `fund_remainder`.*

### 27. `expire_fx_shortfall_window`

```json
{
  "name": "expire_fx_shortfall_window",
  "args": [],
  "returns": "Result<(), Error>",
  "errors": ["InvalidState", "FxNotResolved", "NoFxShortfall", "FxShortfallAlreadyFunded", "FxShortfallWindowNotPassed"],
  "state_transition": { "from": "Delivered", "to": "Defaulted" },
  "auth_requirement": "permissionless"
}
```

*FX-shortfall buyer-default path: `fx_shortfall_deadline` has strictly passed with the top-up never funded. Sweeps whatever's currently escrowed to the cooperative and sets `Status::Defaulted` — the same status `expire_remainder_window`'s buyer-default already uses, by explicit product decision.*

### 28. `cancel`

```json
{
  "name": "cancel",
  "args": [],
  "returns": "Result<(), Error>",
  "errors": ["InvalidState"],
  "state_transition": { "from": "Draft|Locked|Advance1Released|CheckpointPassed|Advance2Released|ReadyForDelivery", "to": "Cancelled" },
  "auth_requirement": "buyer_and_cooperative"
}
```

*Mutual cancellation — PRD §7: "Defined unwind: advance settled per agreed schedule, remaining escrow returned, no penalty, logged." Allowed from any pre-delivery state. Requires both buyer's and cooperative's auth in the same call.*

### 29. `reassign_buyer`

```json
{
  "name": "reassign_buyer",
  "args": [
    { "name": "new_buyer", "type": "Address" }
  ],
  "returns": "Result<(), Error>",
  "errors": ["InvalidState"],
  "state_transition": null,
  "auth_requirement": "buyer_cooperative_and_new_buyer"
}
```

*Buyer-position assignability (PRD §4.8): transfers `buyer` to `new_buyer`. Requires three signatures: current buyer, cooperative, and new buyer.*

### 30. `reassign_operator`

```json
{
  "name": "reassign_operator",
  "args": [
    { "name": "new_operator", "type": "Address" }
  ],
  "returns": "Result<(), Error>",
  "errors": ["InvalidState"],
  "state_transition": null,
  "auth_requirement": "buyer_cooperative_and_new_operator"
}
```

*Replaces `warehouse_operator` with `new_operator` before delivery. Requires three signatures: buyer, cooperative, and the new operator.*

### 31. `flag_dispute`

```json
{
  "name": "flag_dispute",
  "args": [
    { "name": "flagger", "type": "Address" },
    { "name": "reason_code", "type": "Option<u32>" },
    { "name": "evidence_hash", "type": "Option<BytesN<32>>" }
  ],
  "returns": "Result<(), Error>",
  "errors": ["InvalidState", "NotAParty", "DisputeCapReached", "EvidenceCapReached"],
  "state_transition": { "from": "Locked|Advance1Released|CheckpointPassed|Advance2Released|ReadyForDelivery|Delivered", "to": "Disputed" },
  "auth_requirement": "flagger"
}
```

*Dispute flagging (PRD's must-have "dispute flagging with defined escalation"). Any one of the three named parties can freeze the commitment by moving it to `Status::Disputed`, optionally recording an application-defined `reason_code` and anchoring an initial 32-byte `evidence_hash` (#445).*

### 32. `add_evidence`

```json
{
  "name": "add_evidence",
  "args": [
    { "name": "caller", "type": "Address" },
    { "name": "evidence_hash", "type": "BytesN<32>" }
  ],
  "returns": "Result<(), Error>",
  "errors": ["InvalidState", "NotAParty", "EvidenceCapReached"],
  "state_transition": null,
  "auth_requirement": "caller"
}
```

*Anchors an additional 32-byte dispute evidence digest on chain while `Disputed` (#445). Callable by any named party (`buyer`, `cooperative`, or `warehouse_operator`), capped at `MAX_DISPUTE_EVIDENCE` digests per commitment. Emits `EvidenceAdded`.*

### 33. `get_dispute_evidence`

```json
{
  "name": "get_dispute_evidence",
  "args": [],
  "returns": "Result<Vec<DisputeEvidence>, Error>",
  "errors": ["NotInitialized"],
  "state_transition": null,
  "auth_requirement": "permissionless"
}
```

*No auth required — read-only view returning all anchored `DisputeEvidence` entries for this commitment (#445).*

### 34. `resolve_dispute`

```json
{
  "name": "resolve_dispute",
  "args": [],
  "returns": "Result<(), Error>",
  "errors": ["InvalidState"],
  "state_transition": { "from": "Disputed", "to": "<previous_status>" },
  "auth_requirement": "buyer_cooperative_warehouse_operator"
}
```

*Resolves a dispute by unanimous consent — all three named parties' auth. Restores `status` to exactly whatever it was the moment `flag_dispute` ran. If arbitration fees or an arbiter bond were escrowed, refunds fees to payers and returns the bond to the arbiter (#446). Deadline-free on purpose.*

### 35. `resolve_dispute_split`

```json
{
  "name": "resolve_dispute_split",
  "args": [
    { "name": "cooperative_bps", "type": "u32" }
  ],
  "returns": "Result<(), Error>",
  "errors": ["InvalidState", "InvalidBps"],
  "state_transition": { "from": "Disputed", "to": "SettledBySplit" },
  "auth_requirement": "buyer_and_cooperative"
}
```

*Terminates a disputed commitment by dividing the remaining escrow balance by `cooperative_bps` (`floor(escrow * cooperative_bps / 10_000)` to cooperative, remainder to buyer) (#443). If arbitration fees or an arbiter bond were escrowed before early settlement, refunds fees to payers and returns the bond to the arbiter (#446). Requires buyer and cooperative auth.*

### 36. `expire_dispute_window`

```json
{
  "name": "expire_dispute_window",
  "args": [],
  "returns": "Result<(), Error>",
  "errors": ["InvalidState", "ArbitrationActive", "DisputeWindowNotPassed"],
  "state_transition": { "from": "Disputed", "to": "<previous_status>" },
  "auth_requirement": "permissionless"
}
```

*The dispute-side escape hatch: permissionless, deadline-gated. Refuses with `ArbitrationActive` while an accepted arbiter holds an active bond; refunds any unaccepted arbitration fee funding before restoring the pre-dispute status and incrementing `dispute_count`.*

### 37. `configure_arbitration`

```json
{
  "name": "configure_arbitration",
  "args": [
    { "name": "config", "type": "ArbiterConfig" }
  ],
  "returns": "Result<(), Error>",
  "errors": ["InvalidState", "ArbiterAlreadyConfigured", "InvalidArbiterConfig"],
  "state_transition": null,
  "auth_requirement": "buyer_and_cooperative"
}
```

*One-time configuration of optional arbitration parameters (`arbiter`, `fee_amount`, `buyer_fee_bps`, `bond_amount`, `ruling_window_secs`) in `Draft` before `lock` (#446). Requires buyer and cooperative auth. Emits `ArbiterConfigured`.*

### 38. `get_escalation_config`

```json
{
  "name": "get_escalation_config",
  "args": [],
  "returns": "Result<Option<ArbiterConfig>, Error>",
  "errors": ["NotInitialized"],
  "state_transition": null,
  "auth_requirement": "permissionless"
}
```

*No auth required — read-only view returning the configured `ArbiterConfig`, if any (#446).*

### 39. `get_arbitration_state`

```json
{
  "name": "get_arbitration_state",
  "args": [],
  "returns": "Result<ArbitrationState, Error>",
  "errors": ["NotInitialized"],
  "state_transition": null,
  "auth_requirement": "permissionless"
}
```

*No auth required — read-only view returning current arbitration phase, paid fee amounts, bond held, and ruling deadline (#446).*

### 40. `fund_arbiter_fee`

```json
{
  "name": "fund_arbiter_fee",
  "args": [
    { "name": "payer", "type": "Address" }
  ],
  "returns": "Result<(), Error>",
  "errors": ["InvalidState", "ArbiterNotConfigured", "NotAParty", "ArbiterFeeAlreadyFunded"],
  "state_transition": null,
  "auth_requirement": "payer"
}
```

*Escrows `payer`'s agreed share of `ArbiterConfig::fee_amount` while `Disputed` (#446). Once both buyer and cooperative shares are satisfied, transitions arbitration phase to `FeeFunded`. Emits `ArbiterFeeFunded`.*

### 41. `accept_arbitration`

```json
{
  "name": "accept_arbitration",
  "args": [],
  "returns": "Result<(), Error>",
  "errors": ["InvalidState", "ArbiterNotConfigured", "ArbiterFeeNotFunded", "ArbitrationAlreadyAccepted"],
  "state_transition": null,
  "auth_requirement": "arbiter"
}
```

*Configured arbiter accepts a fee-funded dispute, posts `bond_amount`, opens `ruling_deadline = now + ruling_window_secs`, and extends `dispute_deadline` to at least `ruling_deadline` (#446). Emits `ArbiterAccepted`.*

### 42. `arbiter_rule_split`

```json
{
  "name": "arbiter_rule_split",
  "args": [
    { "name": "cooperative_bps", "type": "u32" }
  ],
  "returns": "Result<(), Error>",
  "errors": ["InvalidState", "ArbiterNotConfigured", "ArbitrationNotAccepted", "RulingWindowPassed", "InvalidBps"],
  "state_transition": { "from": "Disputed", "to": "SettledBySplit" },
  "auth_requirement": "arbiter"
}
```

*Configured arbiter issues a binding partial-split ruling within `ruling_deadline` (inclusive), receiving the escrowed fee plus their returned bond and splitting the remaining escrow balance by `cooperative_bps` (#443, #446).*

### 43. `forfeit_arbiter_bond`

```json
{
  "name": "forfeit_arbiter_bond",
  "args": [],
  "returns": "Result<(), Error>",
  "errors": ["InvalidState", "ArbiterNotConfigured", "ArbitrationNotAccepted", "RulingWindowNotPassed"],
  "state_transition": null,
  "auth_requirement": "permissionless"
}
```

*Permissionless no-show penalty callable strictly after `ruling_deadline`: refunds paid arbitration fees to buyer and cooperative, splits the forfeited arbiter bond 50/50 between buyer and cooperative (buyer receives the odd stroop), and clears arbitration state while keeping `Status::Disputed` (#446). Emits `ArbiterBondForfeited`.*

### 44. `configure_yield`

```json
{
  "name": "configure_yield",
  "args": [
    { "name": "config", "type": "YieldConfig" }
  ],
  "returns": "Result<(), Error>",
  "errors": ["NotInitialized", "InvalidState", "YieldAlreadyConfigured", "InvalidYieldConfig"],
  "state_transition": null,
  "auth_requirement": "buyer_and_cooperative"
}
```

*One-time, `Draft`-only agreement of the optional yield strategy (#429): the lending-pool adapter `pool`, `max_utilisation_bps` (share of the deposit that may be supplied), the yield distribution policy `recipient` (`Buyer` / `Cooperative` / `Split(bps)`, #430) and the insolvency `loss_bearer` (`Buyer` / `Cooperative` / `ProRata`, #431). Requires buyer and cooperative auth. Off by default — without it nothing is ever supplied. Emits `YieldConfigured`. See `docs/yield-and-receivables.md`.*

### 45. `get_yield_config`

```json
{
  "name": "get_yield_config",
  "args": [],
  "returns": "Result<Option<YieldConfig>, Error>",
  "errors": ["NotInitialized"],
  "state_transition": null,
  "auth_requirement": "permissionless"
}
```

*No auth required — read-only view returning the agreed `YieldConfig`, if any (#429).*

### 46. `get_yield_state`

```json
{
  "name": "get_yield_state",
  "args": [],
  "returns": "Result<YieldState, Error>",
  "errors": ["NotInitialized"],
  "state_transition": null,
  "auth_requirement": "permissionless"
}
```

*No auth required — read-only view of the yield accounting: `principal_supplied`, `yield_held`, the `pending` withdrawal queue, and running `yield_distributed` / `loss_realized` totals (#429, #431).*

### 47. `retry_withdrawal`

```json
{
  "name": "retry_withdrawal",
  "args": [],
  "returns": "Result<(), Error>",
  "errors": ["NotInitialized", "YieldNotConfigured", "NoPendingWithdrawal"],
  "state_transition": null,
  "auth_requirement": "permissionless"
}
```

*Permissionless retry of payouts queued because the pool could not return funds (#431). Not status-gated: works in every status, terminal included. On a terminal commitment it also unwinds what is left in the pool, writes an insolvency loss off the owed legs per the `LossBearer` (`YieldLossRealized`), pays pending entries oldest first (`Payout`), and distributes late yield (`YieldDistributed`).*

### 48. `assign_receivable`

```json
{
  "name": "assign_receivable",
  "args": [
    { "name": "lender", "type": "Address" },
    { "name": "amount_cap", "type": "i128" }
  ],
  "returns": "Result<(), Error>",
  "errors": ["NotInitialized", "InvalidState", "ReceivableAlreadyAssigned", "InvalidReceivable"],
  "state_transition": null,
  "auth_requirement": "cooperative_and_lender"
}
```

*Assigns the cooperative's terminal payout to `lender` (#432), legal `Draft`..=`Delivered`. Requires cooperative and lender auth; the buyer is notified by the `ReceivableAssigned` event. Every later terminal payout to the cooperative (`coop_pay`, `spl_coop`, `exp_rem`, `exp_fx`) pays the lender first up to `amount_cap` in total (`ReceivablePaid`), the rest to the cooperative. Advance tranches are never assigned.*

### 49. `revoke_receivable`

```json
{
  "name": "revoke_receivable",
  "args": [],
  "returns": "Result<(), Error>",
  "errors": ["NotInitialized", "InvalidState", "ReceivableNotAssigned"],
  "state_transition": null,
  "auth_requirement": "cooperative_and_lender"
}
```

*Releases the receivable assignment, only with the lender's consent (#432): requires cooperative and lender auth, legal `Draft`..=`Delivered`. Emits `ReceivableRevoked`.*

### 50. `get_receivable`

```json
{
  "name": "get_receivable",
  "args": [],
  "returns": "Result<Option<ReceivableAssignment>, Error>",
  "errors": ["NotInitialized"],
  "state_transition": null,
  "auth_requirement": "permissionless"
}
```

*No auth required — read-only view of the receivable assignment on record (`lender`, `amount_cap`, `paid`), if any (#432).*

### 51. `get_status`

```json
{
  "name": "get_status",
  "args": [],
  "returns": "Result<Status, Error>",
  "errors": ["NotInitialized"],
  "state_transition": null,
  "auth_requirement": "permissionless"
}
```

*No auth required — read-only view, callable by anyone.*

### 52. `get_commitment`

```json
{
  "name": "get_commitment",
  "args": [],
  "returns": "Result<Commitment, Error>",
  "errors": ["NotInitialized"],
  "state_transition": null,
  "auth_requirement": "permissionless"
}
```

*No auth required — read-only view, returns the full commitment state.*

---

### 53. `get_commitment_view`

```json
{
  "name": "get_commitment_view",
  "args": [],
  "returns": "Result<CommitmentView, Error>",
  "errors": ["NotInitialized"],
  "state_transition": null,
  "auth_requirement": "permissionless"
}
```

*No auth required — the versioned read model (#256): `schema_version` (currently 5, #411), `status`, `created_at`, `meta` (`CommitmentMeta`), and the `parties` / `terms` / `tranches` / `funding` / `delivery` / `fx` / `dispute` sub-structs. Storage-layout changes to `Commitment` do not change this shape; only a `schema_version` bump does. `fx.configured` distinguishes a commitment with no oracle from one resolved with zero values.*

---

### 54. `available_actions`

```json
{
  "name": "available_actions",
  "args": [],
  "returns": "Vec<Action>",
  "errors": [],
  "state_transition": null,
  "auth_requirement": "permissionless"
}
```

*No auth required — read-only view, callable by anyone. Returns every state-changing call the current commitment currently permits, each as an `Action { function, auth, deadline }` where `function` is the Soroban symbol to invoke, `auth` is the party whose `require_auth()` the call needs (or `Anyone` for permissionless calls), and `deadline` bounds the call by timestamp (`None` when no timing gate applies, `Inclusive(T)` when legal up to and including `T`, `Exclusive(T)` when legal only strictly after `T`).*

*Every entry is produced by the same private guard predicate (`can_lock`, `can_claim_tranche`, `can_settle`, …) the real method calls, so the view cannot drift from the checks that actually authorize the call. `initialize` is deliberately excluded (there is no commitment to derive actions from before it runs — an empty list is returned), and the read-only getters/`oracle_rate` are excluded (they do not change state and are always callable). Oracle-backed actions are advertised purely from local state (a configured oracle and an unresolved FX step); quote freshness is an external read, so an advertised `resolve_fx_shortfall` can still return `Error::OracleStale` until the oracle publishes a fresh quote — the `fx_quote_stale` flag on `get_commitment` is the companion "waiting on a fresh quote" signal.*

### 55. `claim_all_open_tranches`

```json
{
  "name": "claim_all_open_tranches",
  "args": [],
  "returns": "Result<(), Error>",
  "errors": ["InvalidState", "NotYetOpened", "AlreadyClaimed", "AlreadyExpired", "ClaimWindowPassed"],
  "state_transition": null,
  "auth_requirement": "cooperative"
}
```

*Claims every currently open, unclaimed tranche in one call (#457), reusing the individual claims' guards. Requires cooperative auth — once for the whole batch; never a sponsor or relayer signature (#458). Atomic: a failing tranche reverts the whole call.*

---

### 56. `get_metadata`

```json
{
  "name": "get_metadata",
  "args": [],
  "returns": "Result<CommitmentMeta, Error>",
  "errors": ["NotInitialized"],
  "state_transition": null,
  "auth_requirement": "permissionless"
}
```

*No auth required — returns the immutable `CommitmentMeta` (`crop`, `region`, `season`, `agreement_hash`) set at `initialize` (#456).*

---

### 57. `get_price_index_config`

```json
{
  "name": "get_price_index_config",
  "args": [],
  "returns": "Result<Option<PriceIndexConfig>, Error>",
  "errors": ["NotInitialized"],
  "state_transition": null,
  "auth_requirement": "permissionless"
}
```

*No auth required — returns the optional index-linked price-adjustment config set at `initialize` (#455), or `None` for a fixed-price deal.*

---

### 58. `get_price_index_base`

```json
{
  "name": "get_price_index_base",
  "args": [],
  "returns": "Result<Option<i128>, Error>",
  "errors": ["NotInitialized"],
  "state_transition": null,
  "auth_requirement": "permissionless"
}
```

*No auth required — returns the index value snapshotted at `lock` (#455), or `None` when no index is configured or the quote was stale/missing at lock time.*

---

### 59. `initialize_rollover`

```json
{
  "name": "initialize_rollover",
  "args": [
    { "name": "previous_escrow", "type": "Address" },
    { "name": "buyer", "type": "Address" },
    { "name": "cooperative", "type": "Address" },
    { "name": "warehouse_operator", "type": "Address" },
    { "name": "token", "type": "Address" },
    { "name": "terms", "type": "CommitmentTerms" },
    { "name": "oracle_config", "type": "Option<OracleConfig>" }
  ],
  "returns": "Result<(), Error>",
  "errors": ["AlreadyInitialized", "ZeroAmount", "AmountTooLarge", "InvalidBps", "InvalidWindow", "InvalidQuantity", "InvalidGradeSchedule", "GradeScheduleTooLong", "InvalidFloorPrice", "InvalidCallerBounty", "InvalidOracleConfig", "PredecessorNotSettled", "RolloverPartyMismatch"],
  "state_transition": { "from": "Draft", "to": "Draft" },
  "auth_requirement": "buyer_and_cooperative"
}
```

*Creates a new season's commitment in `Draft` linked to a settled predecessor escrow (#450). Verifies `previous_escrow` is in `Status::Settled` with matching `buyer` and `cooperative`, records `Commitment::previous_escrow`, requires both `buyer` and `cooperative` auth, and emits `EscrowRolledOver`.*

### 60. `get_previous_escrow`

```json
{
  "name": "get_previous_escrow",
  "args": [],
  "returns": "Result<Option<Address>, Error>",
  "errors": ["NotInitialized"],
  "state_transition": null,
  "auth_requirement": "permissionless"
}
```

*No auth required — read-only view returning `Commitment::previous_escrow` for walking multi-season rollover history (#450).*

### 61. `configure_arbiter`

```json
{
  "name": "configure_arbiter",
  "args": [
    { "name": "config", "type": "ArbiterConfig" }
  ],
  "returns": "Result<(), Error>",
  "errors": ["NotInitialized", "InvalidState", "ArbiterAlreadyConfigured", "InvalidWindow"],
  "state_transition": null,
  "auth_requirement": "buyer_and_cooperative"
}
```

*Configures an optional arbiter and negotiation window (`negotiation_window_secs > 0`) once by mutual buyer + cooperative consent from any active pre-dispute status (`Draft` through `Delivered`) (#444).*

### 62. `get_arbiter_config`

```json
{
  "name": "get_arbiter_config",
  "args": [],
  "returns": "Result<Option<ArbiterConfig>, Error>",
  "errors": ["NotInitialized"],
  "state_transition": null,
  "auth_requirement": "permissionless"
}
```

*No auth required — read-only view returning the configured `ArbiterConfig`, if any (#444).*

### 63. `flag_dispute_with_reason`

```json
{
  "name": "flag_dispute_with_reason",
  "args": [
    { "name": "flagger", "type": "Address" },
    { "name": "reason", "type": "DisputeReason" }
  ],
  "returns": "Result<(), Error>",
  "errors": ["NotInitialized", "InvalidState", "NotAParty", "DisputeCapReached", "GradeDisputeUseOperatorAppeals"],
  "state_transition": { "from": "Locked|Advance1Released|CheckpointPassed|Advance2Released|ReadyForDelivery|Delivered", "to": "Disputed" },
  "auth_requirement": "flagger"
}
```

*Flags a dispute with an explicit `DisputeReason` (#449). Rejects `DisputeReason::Grade` with `GradeDisputeUseOperatorAppeals` per `docs/dispute-scope.md`. Records `DisputeContext` including `escalation_deadline` when an arbiter is configured.*

### 64. `get_dispute_context`

```json
{
  "name": "get_dispute_context",
  "args": [],
  "returns": "Result<Option<DisputeContext>, Error>",
  "errors": ["NotInitialized"],
  "state_transition": null,
  "auth_requirement": "permissionless"
}
```

*No auth required — read-only view returning the active dispute's `DisputeContext` (`reason`, `escalation_deadline`, `escalated`), or `None` when not disputed (#444, #449).*

### 65. `escalate_dispute`

```json
{
  "name": "escalate_dispute",
  "args": [],
  "returns": "Result<(), Error>",
  "errors": ["NotInitialized", "InvalidState", "ArbiterNotConfigured", "NegotiationWindowNotPassed", "DisputeAlreadyEscalated"],
  "state_transition": null,
  "auth_requirement": "permissionless"
}
```

*Permissionless — marks an active dispute escalated once `now > escalation_deadline` and emits `DisputeEscalated` (#444). Party resolution via `resolve_dispute` remains allowed afterwards.*

### 66. `arbiter_rule`

```json
{
  "name": "arbiter_rule",
  "args": [
    { "name": "outcome", "type": "RulingOutcome" },
    { "name": "coop_bps", "type": "u32" }
  ],
  "returns": "Result<(), Error>",
  "errors": ["NotInitialized", "InvalidState", "ArbiterNotConfigured", "NegotiationWindowNotPassed", "DisallowedDisputeOutcome", "InvalidBps", "DeliveryNotAttested", "TrancheUnresolved", "FxNotResolved", "FxShortfallUnfunded", "FloorTopupUnfunded", "PegHoldActive", "DepegDetected", "OracleUnavailable", "OraclePriceUnavailable", "OraclePriceInvalid", "OracleTimestampInFuture", "OracleStale"],
  "state_transition": { "from": "Disputed", "to": "<previous_status>|Cancelled|Forfeited|Defaulted|Settled" },
  "auth_requirement": "arbiter"
}
```

*Requires the configured arbiter's auth. Allowed only strictly after `escalation_deadline` (`now > escalation_deadline`). Enforces the per-reason `DisputeReason::allows_outcome` matrix (#449), strictly conserves escrowed funds within `{buyer, cooperative}` (#448), emits `DisputeEscalated` (if not already emitted), any `Payout` legs, and `DisputeRuled`.*

---

### 67. `expire_draft`

```json
{
  "name": "expire_draft",
  "args": [],
  "returns": "Result<(), Error>",
  "errors": ["NotInitialized", "InvalidState", "DraftExpiryNotSet", "DraftNotExpired"],
  "state_transition": { "from": "Draft", "to": "Cancelled" },
  "auth_requirement": "permissionless"
}
```

*Permissionless Draft expiry (#454): closes an unlocked `Draft` strictly after `draft_deadline` (`now > draft_deadline`), removes any pre-lock `DataKey::Allocation` persistent entry, transitions `Draft -> Cancelled`, and emits `StatusChanged` and `DraftExpired`. No funds move.*

---

### 68. `expire_remainder_with_bounty`

```json
{
  "name": "expire_remainder_with_bounty",
  "args": [
    { "name": "caller", "type": "Address" }
  ],
  "returns": "Result<(), Error>",
  "errors": ["NotInitialized", "InvalidState", "RemainderAlreadyFunded", "RemainderWindowNotPassed", "InvalidBountyRecipient"],
  "state_transition": { "from": "ReadyForDelivery", "to": "Defaulted" },
  "auth_requirement": "permissionless"
}
```

*Permissionless buyer-default expiry with optional caller bounty (#453): identical guard and transition to `expire_remainder_window`, paying `caller_bounty_bps` (<= 100 bps) of the swept balance to `caller` and the rest to the cooperative.*

---

### 69. `expire_delivery_with_bounty`

```json
{
  "name": "expire_delivery_with_bounty",
  "args": [
    { "name": "caller", "type": "Address" }
  ],
  "returns": "Result<(), Error>",
  "errors": ["NotInitialized", "InvalidState", "DeliveryGraceWindowNotPassed", "InvalidBountyRecipient"],
  "state_transition": { "from": "Locked|Advance1Released|CheckpointPassed|Advance2Released|ReadyForDelivery", "to": "Forfeited" },
  "auth_requirement": "permissionless"
}
```

*Permissionless forfeiture fallback with optional caller bounty (#453): identical guard (`now > delivery_deadline + remainder_window_secs`) and transition to `expire_delivery_window`, paying `caller_bounty_bps` of the swept balance to `caller` and the rest to the buyer.*

---

### 70. `fund_floor_topup`

```json
{
  "name": "fund_floor_topup",
  "args": [],
  "returns": "Result<(), Error>",
  "errors": ["NotInitialized", "InvalidState", "NoFloorTopup", "FloorTopupAlreadyFunded", "FloorTopupWindowPassed"],
  "state_transition": null,
  "auth_requirement": "buyer"
}
```

*Buyer funds the floor-price top-up owed at settlement (#451). Deadline-inclusive (`now <= floor_topup_deadline`). Emits `FloorTopupFunded`.*

---

### 71. `expire_floor_topup_window`

```json
{
  "name": "expire_floor_topup_window",
  "args": [
    { "name": "caller", "type": "Option<Address>" }
  ],
  "returns": "Result<(), Error>",
  "errors": ["NotInitialized", "InvalidState", "NoFloorTopup", "FloorTopupAlreadyFunded", "FloorTopupWindowNotPassed", "InvalidBountyRecipient"],
  "state_transition": { "from": "Delivered", "to": "Defaulted" },
  "auth_requirement": "permissionless"
}
```

*Permissionless buyer-default expiry when a floor-price top-up goes unfunded strictly past `floor_topup_deadline` (#451, #453). Sweeps escrow to the cooperative (paying optional `caller_bounty_bps` to `caller` when `Some`) and transitions `Delivered -> Defaulted`.*

---

### 72. `expire_fx_shortfall_with_bounty`

```json
{
  "name": "expire_fx_shortfall_with_bounty",
  "args": [
    { "name": "caller", "type": "Address" }
  ],
  "returns": "Result<(), Error>",
  "errors": ["NotInitialized", "InvalidState", "FxNotResolved", "NoFxShortfall", "FxShortfallAlreadyFunded", "FxShortfallWindowNotPassed", "InvalidBountyRecipient"],
  "state_transition": { "from": "Delivered", "to": "Defaulted" },
  "auth_requirement": "permissionless"
}
```

*Permissionless FX-shortfall buyer-default expiry with optional caller bounty (#453): identical guard and transition to `expire_fx_shortfall_window`, paying `caller_bounty_bps` of the swept balance to `caller` and the rest to the cooperative.*

---

### 73. `cancel_with_unwind`

```json
{
  "name": "cancel_with_unwind",
  "args": [
    { "name": "unwind", "type": "UnwindTerms" }
  ],
  "returns": "Result<(), Error>",
  "errors": ["NotInitialized", "InvalidState", "InvalidUnwindTerms"],
  "state_transition": { "from": "Draft|Locked|Advance1Released|CheckpointPassed|Advance2Released|ReadyForDelivery", "to": "Cancelled" },
  "auth_requirement": "buyer_and_cooperative"
}
```

*Mutual cancellation with the PRD §7 defined unwind schedule (#452): requires buyer and cooperative auth, records `UnwindTerms` (`Forgiven`, `OffsetAgainstSuccessor(Address)`, or `RepaidByDate(u64)`), returns remaining escrow to the buyer, sets `Cancelled` (no reputation penalty), and emits `CancelledWithUnwind`.*

---

### 74. `get_unwind_terms`

```json
{
  "name": "get_unwind_terms",
  "args": [],
  "returns": "Result<Option<UnwindTerms>, Error>",
  "errors": ["NotInitialized"],
  "state_transition": null,
  "auth_requirement": "permissionless"
}
```

*No auth required — read-only view returning the `UnwindTerms` recorded by `cancel_with_unwind`, or `None` if not cancelled with unwind terms (#452).*

---

### 75. `get_receivable_view`

```json
{
  "name": "get_receivable_view",
  "args": [],
  "returns": "Result<Receivable, Error>",
  "errors": ["NotInitialized"],
  "state_transition": null,
  "auth_requirement": "permissionless"
}
```

*No auth required — what the cooperative has been paid and can still be paid (#433), for a lender pricing the payment stream. Amounts are in the settlement token's smallest unit.*

| field | type | meaning |
|---|---|---|
| `min` | `i128` | the least the cooperative can still receive, over every terminal status still reachable now. Always `0` before `Delivered`, because a cancellation or forfeiture returns the escrow to the buyer |
| `max` | `Option<i128>` | the most it can still receive. `None` while an unresolved FX rate decides the amount, because the buyer's top-up has no known ceiling before `resolve_fx_shortfall` |
| `settled` | `i128` | what it has already been paid, advances included |
| `assigned_to` | `Option<Address>` | always `None` until the receivable can be assigned (#432) |
| `at_risk_reasons` | `Vec<RiskReason>` | why the payment is uncertain; when empty, `min == max` |

*`RiskReason` is one of `Disputed`, `NotFunded`, `AdvanceUnresolved`, `RemainderUnfunded`, `DeliveryUnconfirmed`, `DeliveryOverdue`, `FxUnresolved`, `FxShortfallUnfunded`. The bounds say nothing about timing: a buyer who never reclaims a lapsed advance delays settlement without changing what it pays. Tokens sent to the contract outside its entry points are not counted.*

---

### 76. `set_buyer_approval`

```json
{
  "name": "set_buyer_approval",
  "args": [
    { "name": "candidate", "type": "Address" },
    { "name": "approved", "type": "bool" }
  ],
  "returns": "Result<(), Error>",
  "errors": ["NotInitialized", "InvalidState"],
  "state_transition": null,
  "auth_requirement": "cooperative"
}
```

*Adds an address to the list `transfer_buyer` accepts, or removes it (#434). Legal from `Draft` through `ReadyForDelivery` and while `Disputed`. An approval lasts until it is revoked and applies to this commitment only.*

---

### 77. `is_buyer_approved`

```json
{
  "name": "is_buyer_approved",
  "args": [
    { "name": "candidate", "type": "Address" }
  ],
  "returns": "bool",
  "errors": [],
  "state_transition": null,
  "auth_requirement": "permissionless"
}
```

*No auth required — whether the cooperative currently approves this address for `transfer_buyer`.*

---

### 78. `transfer_buyer`

```json
{
  "name": "transfer_buyer",
  "args": [
    { "name": "new_buyer", "type": "Address" }
  ],
  "returns": "Result<(), Error>",
  "errors": ["NotInitialized", "InvalidState", "BuyerNotApproved", "InvalidArbiterConfig"],
  "state_transition": null,
  "auth_requirement": "buyer_and_new_buyer"
}
```

*`reassign_buyer` with the cooperative's recorded approval in place of its live signature (#434). Requires two signatures: current buyer and new buyer. Same statuses, effect and `buyer_reassigned` event. The position token in `contracts/position` calls this on every transfer.*

---

### 79. `set_cover`

```json
{
  "name": "set_cover",
  "args": [
    { "name": "cover", "type": "Option<Address>" }
  ],
  "returns": "Result<(), Error>",
  "errors": ["NotInitialized", "InvalidState"],
  "state_transition": null,
  "auth_requirement": "buyer_and_cooperative"
}
```

*Attaches, replaces or (with `None`) detaches a parametric cover contract while in `Draft` (#435). Once one is attached, `lock` puts it in force and takes the premium from the buyer in the same transaction, or fails with `CoverNotActivated`. See [parametric-cover.md](./parametric-cover.md).*

---

### 80. `get_cover`

```json
{
  "name": "get_cover",
  "args": [],
  "returns": "Option<Address>",
  "errors": [],
  "state_transition": null,
  "auth_requirement": "permissionless"
}
```

*No auth required — the attached parametric cover, if any.*

----

### 81. `agree_fallback_rate`

```json
{
  "name": "agree_fallback_rate",
  "args": [
    { "name": "rate", "type": "i128" },
    { "name": "source_ref_hash", "type": "BytesN<32>" }
  ],
  "returns": "Result<(), Error>",
  "errors": ["InvalidState", "OracleNotConfigured", "FallbackGraceNotPassed", "FreshOracleAvailable", "FallbackRateAlreadySet", "InvalidBps"],
  "state_transition": null,
  "auth_requirement": "buyer_cooperative_and_warehouse_operator"
}
```

*Delivered-only, three-party manual fallback agreement. The parties may set a positive, nonzero-reference fallback rate only after the stale-oracle grace window strictly passes and only while no fresh oracle quote is available.*

---

### 82. `get_fx_health`

```json
{
  "name": "get_fx_health",
  "args": [],
  "returns": "Result<FxHealth, Error>",
  "errors": ["NotInitialized"],
  "state_transition": null,
  "auth_requirement": "permissionless"
}
```

*No auth required; reports live oracle freshness, divergence from the delivery-attested peg, collar membership, and overall peg health.*

---

### 83. `settle_with_options`

```json
{
  "name": "settle_with_options",
  "args": [
    { "name": "payout_asset", "type": "Option<Address>" },
    { "name": "max_slippage_bps", "type": "Option<u32>" }
  ],
  "returns": "Result<(), Error>",
  "errors": ["InvalidState", "TrancheUnresolved", "FxNotResolved", "FxShortfallUnfunded", "FloorTopupUnfunded", "InvalidSlippageBps", "SwapNotConfigured"],
  "state_transition": { "from": "Delivered", "to": "Settled" },
  "auth_requirement": "permissionless"
}
```

*Permissionless settlement with an optional payout asset and slippage bound.*

---

### 84. `configure_arbiter_panel`

```json
{
  "name": "configure_arbiter_panel",
  "args": [
    { "name": "config", "type": "PanelConfig" }
  ],
  "returns": "Result<(), Error>",
  "errors": ["NotInitialized", "InvalidState", "ArbiterAlreadyConfigured", "InvalidArbiterConfig", "InvalidWindow"],
  "state_transition": null,
  "auth_requirement": "buyer_and_cooperative"
}
```

*Optional, one-time k-of-n arbiter panel (#442). `Draft` only. Excludes `configure_arbiter` and `configure_arbitration`, and they exclude it.*

---

### 85. `get_panel_config`

```json
{
  "name": "get_panel_config",
  "args": [],
  "returns": "Result<Option<PanelConfig>, Error>",
  "errors": ["NotInitialized"],
  "state_transition": null,
  "auth_requirement": "permissionless"
}
```

*Read-only view (#442).*

---

### 86. `get_panel_state`

```json
{
  "name": "get_panel_state",
  "args": [],
  "returns": "Result<Option<PanelState>, Error>",
  "errors": ["NotInitialized"],
  "state_transition": null,
  "auth_requirement": "permissionless"
}
```

*Read-only view of the active dispute's voting windows and ballots (#442); `None` outside a panel dispute.*

---

### 87. `commit_panel_vote`

```json
{
  "name": "commit_panel_vote",
  "args": [
    { "name": "arbiter", "type": "Address" },
    { "name": "commitment", "type": "BytesN<32>" }
  ],
  "returns": "Result<(), Error>",
  "errors": ["NotInitialized", "InvalidState", "ArbiterNotConfigured", "NegotiationWindowNotPassed", "PanelCommitClosed", "PanelVoteAlreadyCast", "NotAPanelArbiter"],
  "state_transition": null,
  "auth_requirement": "arbiter"
}
```

*Commits a hidden vote while `commit_opens < now <= commit_deadline` (#442). Final once sent. Emits `PanelVoteCommitted`.*

---

### 88. `reveal_panel_vote`

```json
{
  "name": "reveal_panel_vote",
  "args": [
    { "name": "arbiter", "type": "Address" },
    { "name": "vote", "type": "PanelVote" },
    { "name": "salt", "type": "BytesN<32>" }
  ],
  "returns": "Result<(), Error>",
  "errors": ["NotInitialized", "InvalidState", "ArbiterNotConfigured", "PanelRevealNotOpen", "PanelRevealClosed", "NotAPanelArbiter", "PanelVoteNotCommitted", "PanelVoteAlreadyCast", "PanelCommitmentMismatch", "DisallowedDisputeOutcome", "InvalidBps", "DeliveryNotAttested"],
  "state_transition": null,
  "auth_requirement": "arbiter"
}
```

*Opens a committed vote while `commit_deadline < now <= reveal_deadline` (#442). Emits `PanelVoteRevealed`.*

---

### 89. `tally_panel`

```json
{
  "name": "tally_panel",
  "args": [],
  "returns": "Result<(), Error>",
  "errors": ["NotInitialized", "InvalidState", "ArbiterNotConfigured", "PanelVotingOpen", "PanelNoRuling"],
  "state_transition": { "from": "Disputed", "to": "<previous_status>|Cancelled|Forfeited|Defaulted|Settled" },
  "auth_requirement": "permissionless"
}
```

*Applies the panel's ruling once every committed vote is revealed or `reveal_deadline` has passed (#442). With no winner it fails with `PanelNoRuling` and `expire_dispute_window` ends the dispute. Emits any `Payout` legs and `PanelRuled`.*

---

### 90. `add_tranche`

```json
{
  "name": "add_tranche",
  "args": [
    { "name": "bps", "type": "u32" },
    { "name": "claim_window_secs", "type": "u64" }
  ],
  "returns": "Result<u32, Error>",
  "errors": ["InvalidState", "TrancheCapReached", "InvalidBps", "InvalidWindow"],
  "state_transition": null,
  "auth_requirement": "buyer_and_cooperative"
}
```

*Adds a consented mid-season advance tranche (#440) while the commitment is active (`Locked` through `ReadyForDelivery`) and under `MAX_TRANCHES`. Requires both buyer and cooperative auth. Transfers `bps * total_amount / 10_000` from the buyer into escrow in the same call, opens the tranche's claim window immediately, and returns its 1-based index (3, 4, ...). Emits `TrancheAdded`.*

### 91. `claim_advance`

```json
{
  "name": "claim_advance",
  "args": [
    { "name": "tranche", "type": "u32" }
  ],
  "returns": "Result<(), Error>",
  "errors": ["InvalidState", "InvalidTranche", "NotYetOpened", "AlreadyClaimed", "AlreadyExpired", "ClaimWindowPassed"],
  "state_transition": null,
  "auth_requirement": "cooperative"
}
```

*Cooperative claims any advance tranche by its 1-based index (1/2 fixed, 3+ added by `add_tranche`), within the inclusive deadline boundary. Requires cooperative auth.*

### 92. `reclaim_advance`

```json
{
  "name": "reclaim_advance",
  "args": [
    { "name": "tranche", "type": "u32" }
  ],
  "returns": "Result<(), Error>",
  "errors": ["InvalidState", "InvalidTranche", "NotYetOpened", "AlreadyClaimed", "AlreadyExpired", "ClaimWindowNotPassed"],
  "state_transition": null,
  "auth_requirement": "buyer"
}
```

*Buyer reclaims any advance tranche by its 1-based index after its claim window has passed unclaimed (strictly after the deadline). Requires buyer auth.*

### 93. `configure_depeg_breaker`

```json
{
  "name": "configure_depeg_breaker",
  "args": [
    { "name": "config", "type": "DepegConfig" }
  ],
  "returns": "Result<(), Error>",
  "errors": ["NotInitialized", "InvalidState", "DepegAlreadyConfigured", "InvalidDepegConfig"],
  "state_transition": null,
  "auth_requirement": "buyer_and_cooperative"
}
```

*One-time, `Draft`-only agreement of the depeg circuit breaker (#417, PRD §16.3): the oracle feed for the settlement token (exactly one of `price_asset` / `stellar_asset`), `peg_price`, `depeg_threshold_bps` (`1..=10_000`), `max_hold_secs` (`1..=MAX_PEG_HOLD_SECS`) and the loss-allocation rule `buyer_loss_share_bps` (`0..=10_000`). Requires buyer and cooperative auth. Emits `DepegBreakerConfigured`. See `docs/fx.md` §"Depeg circuit breaker".*

### 94. `get_depeg_config`

```json
{
  "name": "get_depeg_config",
  "args": [],
  "returns": "Result<Option<DepegConfig>, Error>",
  "errors": ["NotInitialized"],
  "state_transition": null,
  "auth_requirement": "permissionless"
}
```

*Read-only view of the agreed depeg circuit breaker, if any (#417). No auth required.*

### 95. `get_peg_hold`

```json
{
  "name": "get_peg_hold",
  "args": [],
  "returns": "Result<Option<PegHold>, Error>",
  "errors": ["NotInitialized"],
  "state_transition": null,
  "auth_requirement": "permissionless"
}
```

*Read-only view of the commitment's peg hold, if `check_peg` ever opened one (#417): `started_at`, `expires_at`, the last off-peg `observed_price`, and whether it is still `active`. No auth required.*

### 96. `check_peg`

```json
{
  "name": "check_peg",
  "args": [],
  "returns": "Result<(), Error>",
  "errors": ["NotInitialized", "InvalidState", "DepegNotConfigured"],
  "state_transition": null,
  "auth_requirement": "permissionless"
}
```

*Permissionless peg probe in `Delivered` (#417). With no hold yet, an off-peg — or unreadable — quote opens the commitment's one hold until `now + max_hold_secs` (`PegHoldEntered`); with a hold open, a fresh in-band quote closes it (`PegHoldRecovered`) and an off-peg one refreshes `observed_price`. The expiry never moves and no second hold is opened, so a depeg delays `settle` by at most `max_hold_secs`. Moves no funds.*

### 97. `set_allocation_root`

```json
{
  "name": "set_allocation_root",
  "args": [
    { "name": "root", "type": "BytesN<32>" }
  ],
  "returns": "Result<(), Error>",
  "errors": ["NotInitialized", "InvalidState", "PayoutRungMismatch", "AllocationRootAlreadySet", "AllocationNotSet"],
  "state_transition": { "from": "Draft", "to": "Draft" },
  "auth_requirement": "cooperative"
}
```

*Commits the Merkle root over the member wallet list (Rung 2/3, #388/#389; leaf encoding in `docs/transparency-ladder.md` §5). Requires `set_allocation` first; `member_count` and `total_share_bps` are copied from the recorded allocation. `Draft` only, once, cooperative auth, and only on a commitment that agreed `MemberClaims` or `DirectByDefault` at `initialize` (#378). Emits `AllocationRootSet`.*

### 98. `get_allocation_root`

```json
{
  "name": "get_allocation_root",
  "args": [],
  "returns": "Result<Option<AllocationCommitment>, Error>",
  "errors": ["NotInitialized"],
  "state_transition": null,
  "auth_requirement": "permissionless"
}
```

*No auth required — read-only view of the committed `AllocationCommitment { root, member_count, total_share_bps }`, if any.*

### 99. `get_member_pool`

```json
{
  "name": "get_member_pool",
  "args": [],
  "returns": "Result<Option<MemberPool>, Error>",
  "errors": ["NotInitialized"],
  "state_transition": null,
  "auth_requirement": "permissionless"
}
```

*No auth required — read-only view of the claimable member pool in Rungs 2/3: `remaining`, `claim_deadline`, `claimed_count`. Each advance claimed (#384) and `settle` pay into it. `None` until the first of those and after the sweep.*

### 100. `has_claimed`

```json
{
  "name": "has_claimed",
  "args": [
    { "name": "member_hash", "type": "BytesN<32>" }
  ],
  "returns": "bool",
  "errors": [],
  "state_transition": null,
  "auth_requirement": "permissionless"
}
```

*No auth required — whether this member has been paid in full, by a claim made after the commitment ended or by `push_shares`. A claim of advance shares before then (#384) does not set it.*

### 101. `get_member_entitlement`

```json
{
  "name": "get_member_entitlement",
  "args": [
    { "name": "member_hash", "type": "BytesN<32>" }
  ],
  "returns": "Result<MemberEntitlement, Error>",
  "errors": ["NotInitialized", "AllocationNotSet", "MemberNotInAllocation"],
  "state_transition": null,
  "auth_requirement": "permissionless"
}
```

*No auth required — one member's entitlement computed live (#385): `share_bps`, `payout_rung`, `advance_received` (their share of the advances claimed so far), `projected_settlement_min`/`max` (what they are still owed on top: a range bounded by the grade schedule before delivery, exact once delivery is attested and every tranche resolved, `max` `None` while an unresolved FX rate decides it) and `claimed` (what the contract has paid them; 0 at Rung 1, where the cooperative pays off chain). Uses the contract's own payout arithmetic. Answers in every status.*

### 102. `quote_share`

```json
{
  "name": "quote_share",
  "args": [
    { "name": "share_bps", "type": "u32" }
  ],
  "returns": "Result<i128, Error>",
  "errors": ["NotInitialized"],
  "state_transition": null,
  "auth_requirement": "permissionless"
}
```

*No auth required — what a member with `share_bps` is paid from the funded pool: `member_share(funded, share_bps, total_share_bps)`, floored (#377). `0` when no pool is funded.*

### 103. `claim_share`

```json
{
  "name": "claim_share",
  "args": [
    { "name": "member_hash", "type": "BytesN<32>" },
    { "name": "share_bps", "type": "u32" },
    { "name": "wallet", "type": "Address" },
    { "name": "proof", "type": "Vec<BytesN<32>>" }
  ],
  "returns": "Result<i128, Error>",
  "errors": ["NotInitialized", "InvalidState", "AllocationRootNotSet", "InvalidProof", "MemberAlreadyClaimed", "NothingToClaim", "ClaimWindowClosed"],
  "state_transition": null,
  "auth_requirement": "member_wallet"
}
```

*A member pulls their share (Rung 2, and underneath Rung 3). Requires `wallet`'s auth — the wallet in the leaf. Rebuilds the leaf and walks the sorted-pair proof to the committed root. Pays the member's floored share of everything funded so far, less what they have already been paid: before the commitment ends that is their share of the advances (#384), refused with `NothingToClaim` when nothing is new; once it has ended, the rest, once, inside the claim window. Emits `ShareClaimed`.*

### 104. `sweep_member_pool`

```json
{
  "name": "sweep_member_pool",
  "args": [],
  "returns": "Result<i128, Error>",
  "errors": ["NotInitialized", "InvalidState", "AllocationRootNotSet", "ClaimWindowClosed", "ClaimWindowOpen"],
  "state_transition": null,
  "auth_requirement": "permissionless"
}
```

*Permissionless, once the commitment has ended (settled, or cancelled, defaulted or forfeited after an advance funded the pool, #384) and the claim window has closed: pays everything still in the pool — unclaimed shares plus the rounding remainder — to the cooperative. Emits `AllocationRemainder` (#377) with the remainder part, then `MemberPoolSwept`.*

### 105. `push_shares`

```json
{
  "name": "push_shares",
  "args": [
    { "name": "entries", "type": "Vec<MemberShare>" }
  ],
  "returns": "Result<u32, Error>",
  "errors": ["NotInitialized", "InvalidState", "PayoutRungMismatch", "PushBatchTooLarge", "AllocationRootNotSet", "ClaimWindowClosed"],
  "state_transition": null,
  "auth_requirement": "permissionless"
}
```

*Permissionless Rung 3 push crank (#378): pays up to `MAX_PUSH_SHARES` (20) leaves, each given with its proof. A leaf is paid when its proof checks, it is unpaid, and its wallet is either the member's bound wallet (`SharePushed`) or the cooperative's own address — the fallback for a member with no wallet (`ShareToCooperative`). Anything else, including a failed transfer, is skipped and stays claimable. Returns how many were paid.*

### 106. `bind_member_wallet`

```json
{
  "name": "bind_member_wallet",
  "args": [
    { "name": "member_hash", "type": "BytesN<32>" },
    { "name": "wallet", "type": "Address" }
  ],
  "returns": "Result<(), Error>",
  "errors": ["NotInitialized", "InvalidState", "PayoutRungMismatch", "InvalidMemberWallet", "WalletRebindTooSoon"],
  "state_transition": null,
  "auth_requirement": "cooperative_and_member_wallet"
}
```

*Rung 3 push opt-in (#379). Requires both `wallet`'s and the cooperative's auth. Routes no money: `push_shares` only pays a leaf whose own wallet is the bound one. Re-binding needs both signatures again and `wallet_rebind_cooldown_secs`. Not this contract or the cooperative. `Draft` through `Settled`. Emits `MemberWalletBound`.*

### 107. `get_member_wallet`

```json
{
  "name": "get_member_wallet",
  "args": [
    { "name": "member_hash", "type": "BytesN<32>" }
  ],
  "returns": "Option<MemberWallet>",
  "errors": [],
  "state_transition": null,
  "auth_requirement": "permissionless"
}
```

*No auth required — the member's bound `MemberWallet { wallet, bound_at }`, if any (#379).*

### 108. `set_member_registry`

```json
{
  "name": "set_member_registry",
  "args": [
    { "name": "registry", "type": "Address" }
  ],
  "returns": "Result<(), Error>",
  "errors": ["NotInitialized", "InvalidState", "MemberRegistryAlreadySet"],
  "state_transition": null,
  "auth_requirement": "buyer_and_cooperative"
}
```

*Agrees the cross-commitment member-uniqueness registry (#391). Requires buyer and cooperative auth; `Draft` only, once. With one configured, `set_allocation` registers every member and is refused (`MemberAlreadyCommitted`) if another live commitment counts one.*

### 109. `get_member_registry`

```json
{
  "name": "get_member_registry",
  "args": [],
  "returns": "Result<Option<Address>, Error>",
  "errors": ["NotInitialized"],
  "state_transition": null,
  "auth_requirement": "permissionless"
}
```

*No auth required — the configured member-uniqueness registry, if any (#391).*

### 110. `consent_multi_commitment`

```json
{
  "name": "consent_multi_commitment",
  "args": [
    { "name": "member_hash", "type": "BytesN<32>" },
    { "name": "other", "type": "Address" }
  ],
  "returns": "Result<(), Error>",
  "errors": ["NotInitialized", "MemberRegistryNotSet"],
  "state_transition": null,
  "auth_requirement": "cooperative"
}
```

*Cooperative-gated half of the two-party override that lets one member be counted by this commitment and `other` at once (legitimate multi-crop membership, #391).*

### 111. `release_members`

```json
{
  "name": "release_members",
  "args": [
    { "name": "offset", "type": "u32" },
    { "name": "limit", "type": "u32" }
  ],
  "returns": "Result<u32, Error>",
  "errors": ["NotInitialized", "MemberReleaseNotTerminal", "MemberRegistryNotSet", "AllocationNotSet"],
  "state_transition": null,
  "auth_requirement": "permissionless"
}
```

## Summary

| Total Methods | 111 public methods |
|---|---|
| Auth-gated | 53 methods require explicit auth (buyer/cooperative/warehouse_operator/new buyer/new operator/flagger/arbiter/lender/member wallet) |
| Permissionless | 58 methods are permissionless reads or state transitions that don't require auth |
| State transitions | 32 methods declare a `state_transition`, 32 are read-only views |
| Error variants | 129 distinct `Error` variants across all methods |

*`.github/scripts/check_interface_spec.sh` (run in CI) fails if a `pub fn` in the `#[contractimpl]` block has no section here, a section names a method that doesn't exist, or the counts above stop matching the JSON blocks.*

*This specification is deliberately JSON-structured so that SDK generators, test-harness automata, or a second independent client implementation can programmatically discover and validate every call site against the contract's actual interface, without needing to parse Rust doc comments or guess at argument ordering.*