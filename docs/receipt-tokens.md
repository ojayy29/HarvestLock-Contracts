# Tokenized warehouse receipts (Phase 4 groundwork)

Issue #408. PRD roadmap Phase 4: "Tokenized receipts as tradable RWA." A
lot in the receipt registry (`contracts/receipts`) can be bound to its own
SEP-41 token (`contracts/receipt-token`). The token makes a stored lot usable
as collateral or sale stock without moving the grain.

## How it works

1. A registered warehouse operator issues the lot at intake (`issue_lot`).
   The depositor owns it.
2. The operator or depositor deploys one `receipt-token` contract for that
   lot. Its constructor names the registry and the lot ID. Its decimals are
   0, so one unit is one unit of the lot's quantity.
3. The depositor calls `tokenize(lot_id, token)` on the registry. The
   registry checks that the token is bound to this registry and this lot and
   has no supply. It then mints the lot's quantity to the depositor, once.
4. From then on, ownership is the token balance. Tokens move with SEP-41
   `transfer`, `transfer_from` and `approve`, so wallets and DEXes can use
   them unchanged.
5. Whoever holds the **whole outstanding supply** can:
   - `pledge` the lot to an escrow. While the lot is pledged, the token
     refuses every holder-initiated movement (`transfer`, `transfer_from`,
     `burn`, `burn_from`). The escrow's collateral therefore cannot leave the
     pledger. The pledgee ends the pledge with `release_pledge`. Otherwise the
     operator records the handover with `deliver`, which retires the supply
     from the pledger.
   - `redeem` the lot. This retires the whole supply and marks the lot
     `Released`: the holder takes the grain out of the warehouse.

Only the registry can mint or retire. The token checks this with
`registry.require_auth()`, which the host satisfies only when the registry is
the caller. Before each holder-initiated movement, the token asks the registry
whether the lot is `Stored` (`transferable`). The registry never calls back
into the token during that check, so the check is not re-entrant.

`burn` exists because SEP-41 requires it. Burning outside redemption gives up
that share of the lot. Redemption and delivery act on the outstanding supply,
not the minted quantity.

A tokenized lot cannot be split or released by the operator. Split before
tokenizing, and redeem instead of releasing.

## Tests

- `contracts/receipts/tests/sep41.rs` drives the token only through
  `soroban_sdk::token::TokenClient`, the client generated from SEP-41's
  `TokenInterface`. It covers balances, allowances and their expiry, transfers
  to muxed addresses (with `to_muxed_id` in the event), burns, and the
  registry-only `mint` and `retire`.
- `contracts/receipts/src/test.rs` covers the pledge lock (every movement
  refused while pledged, resumed after `release_pledge`), pledging only with
  the whole supply, delivery and redemption retiring the supply, and the
  refusal of a token bound to another registry or lot.

## What a receipt token does not prove

The token is only as good as the lot behind it. Whether the grain is in the
warehouse, in the recorded quantity and grade, rests on the operator's
attestation, as it does for an untokenized lot. The registry records who
attested to what and when. It also guarantees that the lot cannot be pledged
twice or redeemed while pledged. It does not inspect the warehouse.

## Regulatory note: receipt tokens and securities

This is a design note for counsel to review, not legal advice. The
classification depends on the jurisdiction and on how the tokens are offered.

**Why a plain receipt token may not be a security.** A warehouse receipt is
usually treated as a document of title to goods. It gives the holder a claim
on a specific, existing quantity of a commodity, not a share in an
enterprise's profits. The token keeps that shape:

- One token contract per physical lot. Supply never exceeds the lot's
  quantity, and it falls when holders burn or redeem.
- It can be redeemed for the grain itself.
- It pays no yield, dividend or interest, and does not pool lots.
- The issuer (the warehouse operator) makes no promise of appreciation.

**What could make it one.** Many regulators look at substance, not form. In
the US, that is the *Howey* test for an "investment contract." Several African
regulators now treat digital assets as securities by default unless shown
otherwise. Nigeria's Investments and Securities Act 2025 and the SEC Nigeria
digital-asset rules are examples. Changes that would make a securities
classification more likely include:

- marketing the tokens as an investment with an expected return;
- pooling lots into a fund-like token or paying a yield on them, for
  example by lending them out;
- fractional sale to retail investors who have no use for the commodity;
- a secondary market run or promoted by the issuer.

Warehouse receipts may also fall under a separate regime, such as a
warehouse receipt system or commodity exchange regulator. That regime can
govern who may issue receipts and how they may be traded, whatever the
securities position.

**Custody separation (PRD §4.5).** No HarvestLock address holds any authority
over the token. Only the registry contract mints and retires. Registry
operators are registered by the registry's admin, chosen at deployment. To
keep the PRD §4.5 position, that admin should be the warehouse system's
regulator or its designated authority, never a HarvestLock key. Otherwise
HarvestLock would control who may issue receipts.

**Before mainnet**, get a written opinion for each target jurisdiction. It
should cover whether the tokens are securities or commodity documents of
title, who may issue and trade them, and whether pledging them into an escrow
needs a licence.
