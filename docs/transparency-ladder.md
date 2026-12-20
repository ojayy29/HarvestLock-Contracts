# The transparency ladder — Rung 1 → 2 → 3 (#388)

PRD §4.9 describes a ladder: how much of a member farmer's entitlement is
*visible* on chain, and how much of it is actually *paid* on chain. Rung 1 ships
today, Rung 2 landed with it (#389), and Rung 3 followed (#376–#379, §14). The ladder spans
the contract, the API (SDP, SMS, vouchers) and three frontends — which is
exactly why this document exists alongside the code rather than after it. Without one spec, each contributor picks their own payout
model, rounding rule and event shapes, and the three sides disagree in
production rather than in review.

This is the specification every Rung 2/3 implementation issue references by
section. Where it disagrees with shipped code, the code is right and this
document is wrong — say so in the PR and fix it here.

## Contents

- [1. The three rungs](#1-the-three-rungs)
- [2. What each party sees, by rung](#2-what-each-party-sees-by-rung)
- [3. Push versus pull — the decision](#3-push-versus-pull--the-decision)
- [4. Storage layout](#4-storage-layout)
- [5. The allocation commitment: leaves, root and proofs](#5-the-allocation-commitment-leaves-root-and-proofs)
- [6. Member wallet binding](#6-member-wallet-binding)
- [7. Rounding policy](#7-rounding-policy)
- [8. Departed members, and members who never claim](#8-departed-members-and-members-who-never-claim)
- [9. Events](#9-events)
- [10. Failure modes](#10-failure-modes)
- [11. Sequence: a Rung 2 settlement](#11-sequence-a-rung-2-settlement)
- [12. Sequence: a member claim](#12-sequence-a-member-claim)
- [13. What this does not specify](#13-what-this-does-not-specify)
- [14. Rung 3 and the rounding disclosure, as built (#376–#379)](#14-rung-3-and-the-rounding-disclosure-as-built-376379)

## 1. The three rungs

| Rung | Entitlement visible on chain | Payment path | Status |
|---|---|---|---|
| **1** | Yes — `set_allocation` records `(member_hash, share_bps)` per member | `settle` pays the cooperative wallet one lump sum; the cooperative distributes off chain and the API sends each member an SMS | **Shipped.** The v1 default by PRD §4.9's own wording, not a deferral |
| **2** | Yes, plus a commitment to the member wallet list | The member's share is held by the contract and the member **pulls** it with a Merkle proof | **Shipped** (#389): `set_allocation_root`, `claim_share`, `sweep_member_pool` |
| **3** | As Rung 2 | The cooperative keeps only its agreed margin; anyone may **push** members' shares to their bound wallets in bounded pages after settlement; anything unpushed stays pullable | **Shipped** (#378, #379): `coop_margin_bps`, `push_shares`, `bind_member_wallet` — see §14 |

Rung 2 is not a replacement for Rung 1, and Rung 3 is not a replacement for
Rung 2. A commitment opts in to a rung at `initialize` (`CommitmentTerms.payout_rung`,
#378 — the buyer signs the rung with the rest of the terms) and a commitment
that opts in to nothing behaves exactly as it does today — that constraint is what keeps the
ladder from being a breaking change to every commitment already on the network.
Rung 3 is Rung 2 plus a push crank; the pull path stays live underneath it,
because a push that cannot reach a member must not strand that member's money.

## 2. What each party sees, by rung

| | Rung 1 | Rung 2 | Rung 3 |
|---|---|---|---|
| **Member** | An SMS stating their share. On chain, their hash and bps, which they cannot act on | The same, plus a claim they can make themselves from a phone wallet. Their payment is their own transaction, settled when they choose | Their share arrives without them doing anything, if they bound a wallet; otherwise exactly Rung 2 |
| **Cooperative** | Receives the whole payout and owes each member off chain | Receives only its own residual. Sees who has claimed and who has not | The same, plus it (or a keeper) pays the gas for the push |
| **Buyer** | Pays once, sees a lump-sum transfer | Pays once. Sees the member pool as a separate transfer the contract holds | The same |
| **Auditor / public** | Can read entitlements but cannot check that any member was paid | Can check every claim against the committed root, and see exactly which members remain unpaid | The same, with most payments visible as contract-initiated transfers |

The step that matters is Rung 1 → 2: it is the first rung at which *a member can
be shown to have been paid* rather than *shown to be owed*. That is the whole
point of the ladder, and the reason pull comes before push.

## 3. Push versus pull — the decision

**Rung 2 is pull. Push is Rung 3, and is an optimisation on top of pull, never
a replacement for it.**

The deciding constraint is a hard one. `MAX_ALLOCATION_MEMBERS` is 200, and a
push pays each member with a token transfer. A Stellar transaction allows one
`InvokeHostFunctionOp`, so all 200 transfers would have to fit inside one
`settle` invocation, against the pinned host's per-transaction limits — the same
limits `docs/gas-costs.md §Worst-case inputs` already measures the current
settlement against. Settlement is the one call in this contract that must not
become unlandable: a commitment that cannot settle is a commitment whose funds
are stuck. Making its cost scale with cooperative size trades a solved problem
for an unsolved one.

The other three reasons, in order of weight:

1. **A member without a wallet cannot be pushed to.** Rung 1 exists because
   many members are reachable by SMS and not by Stellar address. A push-only
   design has to decide what to do with their share inside `settle`, and every
   answer is bad: hold it (so push did not actually finish), send it to the
   cooperative (Rung 1 with extra steps), or burn it.
2. **Fee incidence.** Pull makes each member pay for their own claim — a
   fraction of a cent — instead of the cooperative paying 200 fees at
   settlement, including for members who never needed the transfer.
3. **Failure isolation.** One member's frozen trustline fails one claim. In a
   push, the same trustline fails the settlement of the whole cooperative,
   because the transfers share an invocation that either commits or does not.

What pull costs, stated plainly: a member who never claims is not paid, and the
contract holds their money until the sweep in §8. Rung 3 exists precisely to
shrink that population, and the push-with-pull-underneath shape means it can do
so without inheriting any of the four problems above.

## 4. Storage layout

Rung 2 adds four entries to the escrow and changes none that exist.

| Key | Storage | Type | Written by | Lifetime |
|---|---|---|---|---|
| `AllocationRoot` | instance | `AllocationCommitment { root, member_count, total_share_bps }` | `set_allocation_root`, `Draft` only, cooperative-gated | For the commitment's life |
| `MemberPoolFunded` | instance | `i128` | each advance claim (#384), `settle` | For the commitment's life — the running total every claim divides |
| `MemberPool` | instance | `MemberPool { remaining, claim_deadline, claimed_count }` | each advance claim, `settle`, each `claim_share` | From the first payment into it; removed by `sweep_member_pool` |
| `MemberClaimed(member_hash)` | persistent | `bool` | `claim_share` once the commitment has ended, `push_shares` | One entry per member who has been paid in full |
| `MemberPaid(member_hash)` | persistent | `i128` | `claim_share` before the commitment ends (#384) | One entry per member who claimed an advance share early |
| `MemberEarlyClaims` | instance | `bool` | the first early claim (#384) | Set once; until then final claims and pushes skip the `MemberPaid` read |

Rung 3 adds two more, and the rung itself is a term (#378, #379):

| Key | Storage | Type | Written by | Lifetime |
|---|---|---|---|---|
| `PayoutTerms` | instance | `PayoutTerms { payout_rung, coop_margin_bps, wallet_rebind_cooldown_secs }` | `initialize`, only when not the Rung 1 defaults | For the commitment's life; immutable |
| `MemberWallet(member_hash)` | persistent | `MemberWallet { wallet, bound_at }` | `bind_member_wallet` | One entry per member who opted in to pushes |

An earlier draft of this section had a `PushCursor` walking the member list.
It was not built: the contract never sees the member *wallets* — only the root
commits to them — so it cannot walk a list it does not hold. `push_shares`
takes leaves with their proofs instead, exactly the values `claim_share`
takes, and the `MemberClaimed` marker is what stops a member being paid twice
(§14).

Four deliberate choices:

- **The funded total is stored separately from what is left.** A claim is a
  share of `MemberPoolFunded`, not of `MemberPool.remaining`, so the amount a
  member receives does not depend on how many others claimed first. Deriving it
  from the remaining balance would make the same member's share change
  depending on when they showed up, which is exactly the property §7 is written
  to prevent.

- **`Claimed` is one entry per claimant, not a bitmap in the instance entry.**
  A bitmap would be a single hot value every claim rewrites, which serialises
  claims against each other and grows the instance entry every commitment loads
  on every call. One entry per claimant is written once, by the claimant, and
  read by nobody else.
- **The member pool is a number, not a second escrow.** `settle` already holds
  the settlement balance; Rung 2 records how much of it is spoken for rather
  than moving it anywhere. One balance, one accounting entry.
- **The root does not replace the allocation list.** `set_allocation` keeps
  recording `(member_hash, share_bps)` and keeps being readable. The root is a
  commitment to the *wallet* list, which the list alone does not carry (§5), and
  having both is what lets an auditor check a proof against a published list.

TTL follows `docs/storage-ttl.md`: each entry is extended to the network maximum
once it has run down to half, on write and on read. A `Claimed` entry is write-
once and read-once, so it is the one entry here that genuinely depends on the
keeper rather than on its own traffic.

## 5. The allocation commitment: leaves, root and proofs

A leaf commits to one member's whole claim:

```
leaf_i = sha256( 0x00 || member_hash_i || be32(share_bps_i) || xdr(wallet_i) )
```

- `member_hash_i` — the same 32-byte salted reference the allocation ledger
  already stores, stable across commitments (see
  [`allocation-salt-analysis.md`](./allocation-salt-analysis.md#cross-commitment-stability--reviewed-for-the-uniqueness-registry-391)).
- `share_bps_i` — big-endian `u32`, the same value as in the allocation ledger.
- `wallet_i` — the member's address, as its XDR encoding (`Address::to_xdr`)
  rather than raw key bytes, so a contract address (a smart wallet) commits as
  cleanly as a plain account.

Interior nodes:

```
node = sha256( 0x01 || left || right )
```

Three rules that exist to close known Merkle attacks, and which an
implementation must not relax:

1. **Domain separation.** Leaves are prefixed `0x00` and interior nodes `0x01`,
   so no leaf preimage can be presented as an interior node. Without it, a
   64-byte "member" can be forged as an internal node — the second-preimage
   attack every Merkle airdrop has to defend against.
2. **Sorted leaves.** Leaves are sorted by `member_hash` ascending before the
   tree is built. The order is therefore a function of the data, so two honest
   builders produce the same root and a verifier can reject a duplicate
   `member_hash` by construction.
3. **Odd nodes are promoted, not duplicated.** A level with an odd count carries
   the last node up unchanged. Duplicating it instead makes two distinct trees
   share a root, which is the classic CVE-2012-2459 shape.

Proofs are a `Vec<BytesN<32>>` of siblings, bottom-up. The verifier recomputes
the root and compares; it does not need the leaf index, because the sibling at
each level is combined in the order the two hashes sort. Sorted-pair hashing
costs nothing here and removes the index from the proof entirely.

The root is set in `Draft`, by the cooperative, and is immutable once set — the
same rule and the same reasoning as `set_allocation`: a root that can change
after `lock` is a root the buyer did not agree to.

## 6. Member wallet binding

**The wallet is in the leaf. There is no separate binding registry.**

The alternative — a `member_hash → wallet` map the cooperative writes — was
rejected for two reasons. It is N more ledger entries for data the root already
has to commit to, and more importantly it lets the cooperative repoint a
member's wallet *after* the buyer agreed the terms, which is precisely the
capability the immutable root exists to deny.

Consequences an implementer must handle:

- **A member with no wallet at `Draft` has no leaf.** The cooperative publishes
  a root over the members who have one. The rest stay Rung 1: their share is
  part of the cooperative's residual and is settled off chain. This is a
  property of the design, not a bug to fix — the ladder is per member, not only
  per commitment.
- **A lost key is a lost claim.** The share stays in the pool and is swept per
  §8. Recovery is an off-chain matter between the member and the cooperative,
  and the contract must not offer a cooperative-signed re-route, because that is
  indistinguishable from the cooperative taking the share.
- **The claim is authorized by the wallet in the leaf**, and by nothing else.
  `claim_share` calls `wallet.require_auth()`; a correct proof from the wrong
  signer is refused.

## 7. Rounding policy

Shares are basis points, payouts are integers, and `sum(share_bps) <= 10_000`
rather than `== 10_000` (the current `set_allocation` already allows a
cooperative to keep a residual). So:

```
part(payment) = payment * sum(share_bps) / 10_000                // floor (Rung 3: payment - margin)
member_pool   = part(advance_1) + part(advance_2) + ... + part(settlement_payment)
claim_i       = member_pool * share_bps_i / sum(share_bps)       // floor
cooperative   = each payment - part(payment)                     // exact
```

Each payment to the cooperative's side — every advance tranche as it is
claimed, and the settlement — is split by the same rule, and the members'
parts accumulate in one pool (§7a). `settlement_payment` is what `settle`
pays: the remainder after the advance tranches, not `total_amount`.

**Every division floors, and the remainder stays in the pool.** Three
properties follow, and all three are required:

1. `sum(claim_i) <= member_pool` always, so the last claimant can never find the
   pool short. A policy that rounded any claim up would make the final claim of
   a 200-member cooperative fail for a reason the member could not understand or
   fix.
2. The dust — at most 199 stroops for a 200-member allocation, bounded by
   `members - 1` — is never paid twice and never destroyed. It sits in the pool
   and is swept per §8.
3. `claim_i` depends only on `member_pool` and the committed `share_bps`, not on
   claim order. Two members claiming in either order get the same amounts, which
   is what makes a claim independently checkable from the published list.

Note the second division is by `sum(share_bps)`, not by `10_000`: a cooperative
keeping a residual must not also dilute its members' shares of what it did
allocate.

### 7a. Advances are paid per member too (#384)

Advances are the money farmers need most, before harvest, and PRD "Lead
absconds with advance" names tranching as the mitigation. So at Rungs 2 and 3
the advance follows the same split as the settlement: claiming a tranche pays
the cooperative its part and keeps the members' part in the contract, in the
same pool. An earlier version of this section said `settle` could not
re-allocate the advances because they had already left escrow; that is still
true, which is why the split happens when the tranche is claimed instead.

- **One running pool, not one pool per payment.** `MemberPoolFunded` is the
  total of every payment's members' part, and a member's entitlement is
  `floor(MemberPoolFunded × share_bps / sum(share_bps))` at any moment. A
  claim pays that less what the member has already been paid
  (`MemberPaid`). So claiming early, late, once or three times ends in the
  same total, and properties 1–3 above hold across the whole season rather
  than per payment: the floor is taken once, over the total.
- **Claiming before the end.** `claim_share` works from the first advance
  claim on. Before the commitment ends a claim pays the member's share of the
  advances funded so far and does not mark them claimed; with nothing new it
  is refused with `NothingToClaim`. The first claim after the commitment has
  ended is the member's last. Push (§14) also pays only the rest.
- **The tranche is still "claimed".** `claimed_by_coop`, the settlement
  formula and `get_receivable_view` count the whole tranche, because the
  cooperative's side was paid it; only where it went changed.
  `TrancheClaimed.amount` is the whole tranche, preceded by
  `MemberAdvanceFunded` with the members' part.
- **Never principal.** Tokens held for members are left out of every
  principal formula (`escrow_principal`, `liquid_principal`), so a
  cancellation, default, forfeiture or split after an advance pays out the
  deal's principal and leaves the members' part where it is.
- **Rung 1 is unchanged.** Without a root the whole tranche goes to the
  cooperative, as before.

**Vouchers.** The API's voucher design (HarvestLock `docs/voucher-proposal.md`
§3.2) issues per-member vouchers when it observes an advance claim, sized
`tranche_amount × share_bps / 10_000`, backed by the advance in the
cooperative's wallet. At Rungs 2/3 that backing is no longer in the
cooperative's wallet: each member can claim their part themselves. An API
following the proposal should read `MemberAdvanceFunded` alongside
`TrancheClaimed`, issue cooperative-backed vouchers only for
`TrancheClaimed.amount - MemberAdvanceFunded.amount`, and treat a member's
own part as claimable on chain (`get_member_entitlement`'s
`advance_received`). Rung 1, where the proposal's model is unchanged, is still
every commitment that has not opted in.

## 8. Departed members, and members who never claim

The root is fixed at `Draft`. A member who leaves the cooperative afterwards
still has a valid leaf, and **their claim stays valid**. That is deliberate: the
share was earned against a season the member was part of at agreement time, and
letting a cooperative invalidate a leaf post-hoc would hand it exactly the
power the immutable root denies. A cooperative that needs a different member set
publishes a different root — before `lock`, like every other term.

Unclaimed shares are therefore inevitable: departed members, lost keys, members
who simply never act. The policy:

- **A claim window of `claim_window_secs` from the end of the commitment**,
  reusing the window the commitment already carries rather than introducing a
  fourth duration. Normally the end is `settle`. A commitment that is
  cancelled, defaults or is forfeited after an advance funded the pool
  (§7a) ends too, and its members get the same window from that moment.
  Before the end nothing can be swept, so a claim is never refused for
  lateness.
- **After it closes, `sweep_member_pool` pays the remainder to the cooperative
  wallet.** Permissionless, because the recipient is fixed and anyone may
  finish the commitment's accounting. The cooperative then owes those members
  off chain — which is Rung 1, correctly, for the members the ladder could not
  reach.
- **The sweep emits `MemberPoolSwept` with the amount and the number of members
  who never claimed.** An auditor needs both to tell "everyone was paid" from
  "the window closed on forty people".

The alternative of holding unclaimed shares forever was rejected: it leaves a
commitment permanently unfinished, keeps its entries alive against the keeper
indefinitely, and gives the member nothing a sweep does not — after the window
their recourse is the cooperative either way.

## 9. Events

| Event | Topics | Data | Emitted by |
|---|---|---|---|
| `AllocationRootSet` | — | `root: BytesN<32>`, `member_count: u32` | `set_allocation_root` |
| `MemberPoolFunded` | — | `amount: i128`, `total_share_bps: u32` | `settle`, when a root is set |
| `MemberAdvanceFunded` | `tranche` | `amount: i128`, `pool_funded: i128` | each advance claim, when a root is set (§7a) |
| `ShareClaimed` | `member_hash`, `wallet` | `amount: i128`, `pool_remaining: i128` | `claim_share` |
| `SharePushed` | `member_hash`, `wallet` | `amount: i128` | `push_shares` (Rung 3) |
| `ShareToCooperative` | `member_hash` | `amount: i128` | `push_shares` (Rung 3), for a member whose leaf names the cooperative (§14) |
| `MemberWalletBound` | `member_hash` | `wallet: Address` | `bind_member_wallet` (Rung 3) |
| `AllocationRemainder` | — | `amount: i128`, `recipient: Address` | `sweep_member_pool`: the rounding part of the sweep (§7, #377) |
| `MemberPoolSwept` | — | `amount: i128`, `unclaimed_members: u32` | `sweep_member_pool` |

The pool-funding event's Rust type is `MemberPoolFundedEvent`, so its topic on
the wire is `member_pool_funded_event`, and `AllocationRootSet` also carries
`total_share_bps`. Filter on the topics in `contracts/escrow/events.snapshot`,
which pins every one of these shapes.

Conventions, following [`events.md`](./events.md): `#[contractevent]`, never the
deprecated tuple form; the member's hash and wallet are topics because an
indexer filters on them, amounts are data because nobody filters on an amount.
`ShareClaimed` carries `pool_remaining` so an indexer can reconcile without
replaying every prior claim, and `MemberPoolSwept` carries the unclaimed count
because the alternative is for every consumer to recompute it.

`AllocationRecorded` is unchanged. Rung 2 adds events; it renames and removes
none, so a Rung 1 indexer keeps working against a Rung 2 commitment.

## 10. Failure modes

| Condition | Result | Why that result |
|---|---|---|
| Proof does not reconstruct the root | `InvalidProof` | The only safe answer; the contract cannot tell a wrong proof from a wrong leaf |
| Correct proof, signer is not `wallet` | auth failure (host) | Refused before any state is read, by `wallet.require_auth()` |
| Member claims twice | `AlreadyClaimed` | `Claimed(member_hash)` is checked before the transfer, not after |
| Claim before any payment into the pool | `InvalidState` | There is no pool to draw on |
| Claim before the end with nothing new since the member's last claim | `NothingToClaim` | §7a; distinct from `AlreadyClaimed`, which is final |
| Sweep before the commitment has ended | `InvalidState` | Advance shares stay claimable for as long as the deal runs (§8) |
| Claim after the window | `ClaimWindowClosed` | Distinct from `AlreadyClaimed` so a member's wallet can tell them which happened |
| Claim after the sweep | `ClaimWindowClosed` | The pool entry is gone; the same error rather than a confusing `InvalidState` |
| `settle` with no root set | Rung 1 behaviour, no error | Opting out is the default, not a mistake |
| Root set, zero members | rejected at `set_allocation_root` | A root over nothing is a mistake every time |
| Rounding leaves dust | no error, dust swept | §7 |
| Member's trustline is missing or frozen | that one claim fails; others unaffected | §3, failure isolation |
| Push cannot reach a member (Rung 3) | skipped, stays claimable | A push that strands a member is worse than a push that skips one |
| Push entry with a bad proof, a paid member, or a wallet that is not the bound one | skipped, not failed | One bad entry must not cost the rest of the page |
| Push page over `MAX_PUSH_SHARES` (20) | `PushBatchTooLarge` | The cap is what keeps a page inside the per-transaction limits (§14) |
| Root on a Rung 1 commitment; push or binding outside Rung 3 | `PayoutRungMismatch` | The rung is a term the buyer agreed at `initialize` |
| `lock` in Rung 2/3 without a root | `AllocationRootRequired` | The root can only be committed in `Draft` |
| `coop_margin_bps` over 10,000, or non-zero outside Rung 3 | `InvalidCoopMargin` at `initialize` | §14 |
| Re-binding inside `wallet_rebind_cooldown_secs` | `WalletRebindTooSoon` | §14 |
| Binding the cooperative or this contract | `InvalidMemberWallet` | A binding is a member's own wallet |

Every error above is a new variant appended to the escrow's `Error` enum.
Error codes are append-only (`docs/versioning.md`): the frontend maps codes to
messages, so a renumbering is a silent mistranslation in three UIs.

## 11. Sequence: a Rung 2 settlement

```mermaid
sequenceDiagram
    autonumber
    actor Coop as Cooperative
    actor Buyer
    participant Escrow
    participant Token
    participant API

    Note over Coop,Escrow: Draft — before lock
    Coop->>API: member list (hash, bps, wallet)
    API-->>Coop: sorted leaves + root
    Coop->>Escrow: set_allocation(members)
    Escrow-->>Coop: AllocationRecorded
    Coop->>Escrow: set_allocation_root(root, member_count)
    Escrow-->>Coop: AllocationRootSet
    Note over Escrow: root is now immutable

    Note over Buyer,Token: ... lock, advances, delivery ...

    Buyer->>Escrow: settle()
    activate Escrow
    Escrow->>Escrow: member_pool = amount * sum(bps) / 10_000
    Escrow->>Token: transfer(escrow, cooperative, residual)
    Note right of Escrow: the member pool stays in the contract
    Escrow-->>Buyer: MemberPoolFunded, Settled
    deactivate Escrow

    API->>API: index MemberPoolFunded
    API->>Coop: "members may claim for claim_window_secs"
```

The settlement itself does exactly one transfer, as it does today. The only
change is that the amount is the cooperative's residual rather than the whole
settlement, and that an accounting entry records the difference.

## 12. Sequence: a member claim

```mermaid
sequenceDiagram
    autonumber
    actor Member
    participant Wallet as Phone wallet
    participant API
    participant RPC as Soroban RPC
    participant Escrow
    participant Token

    Member->>Wallet: open claim
    Wallet->>Escrow: get_allocation_root()
    Escrow-->>Wallet: root
    Wallet->>API: GET /allocation/{commitment}
    API-->>Wallet: full member list (hash, bps, wallet)
    Note over Wallet: rebuild the tree locally,<br/>check the root matches
    Wallet->>Wallet: build proof for this member

    Wallet->>RPC: simulate claim_share(hash, bps, wallet, proof)
    RPC-->>Wallet: amount, auth entry, fee
    Note over Member,Wallet: the member sees the amount<br/>before signing
    Member->>Wallet: sign
    Wallet->>RPC: send
    RPC->>Escrow: claim_share(...)
    activate Escrow
    Escrow->>Escrow: verify proof against root
    Escrow->>Escrow: Claimed(hash)? -> AlreadyClaimed
    Escrow->>Token: transfer(escrow, wallet, amount)
    Escrow-->>RPC: ShareClaimed
    deactivate Escrow
    RPC-->>Wallet: success
```

Two things this diagram is making a point of:

- **The wallet verifies the API before trusting it.** It rebuilds the tree from
  the list the API served and checks the root against the chain. A compromised
  or mistaken API cannot make a member claim the wrong amount; the worst it can
  do is serve a list whose root does not match, which the wallet detects.
- **Simulation shows the amount before the member signs.** The claim amount is
  derived on chain from the committed bps, so the number in the signing prompt
  is the number the contract will pay.

[`examples/ts/member-claim`](../examples/ts/member-claim/README.md) is this
diagram as runnable code.

## 13. What this does not specify

Deliberately out of scope, so that an implementation issue does not assume
these are decided:

- **SDP, SMS and voucher mechanics.** The API's delivery of claim links and
  notifications is the API's design; this document specifies only the data it
  must serve (§12) and the events it indexes (§9).
- **Who pays the member's transaction fee.** A sponsored reserve or fee-bump
  path is a real product question (`scripts/fee-bump-submit.mjs` exists), and
  Rung 2 works without it.
- **Rung 3's push scheduling.** The page size is now fixed by measurement
  (§14: at most 20 entries a call). Who cranks it and how often remain
  operational choices — the call is permissionless, so a keeper, the
  cooperative or a member can.
- **Anything about the uniqueness registry.** Cross-commitment member
  uniqueness is `contracts/member-registry` and
  [`allocation-salt-analysis.md`](./allocation-salt-analysis.md); it shares the
  `member_hash` and nothing else.

## 14. Rung 3 and the rounding disclosure, as built (#376–#379)

Where this section and an earlier one disagree, this one describes the code.

### The rung is a term (#378)

`CommitmentTerms` carries `payout_rung` (`Transparent` = 1, `MemberClaims` =
2, `DirectByDefault` = 3), `coop_margin_bps` and
`wallet_rebind_cooldown_secs`, fixed at `initialize` and shown in
`get_commitment_view` (view schema 4, `commitment-schema-history.md` §15). A
root can only be committed on a Rung 2/3 commitment (`PayoutRungMismatch`
otherwise), and a Rung 2/3 commitment cannot `lock` without one
(`AllocationRootRequired`). So the buyer sees the rung in the terms they sign
and the root before the money moves.

### Rung 3's split (#378)

```
margin      = settlement_payment * coop_margin_bps / 10_000             // floor
member_pool = settlement_payment - margin
claim_i     = member_pool * share_bps_i / sum(share_bps)               // floor, §7
```

The cooperative's whole cut in Rung 3 is its agreed margin, paid at `settle`;
the members split everything else by share. That is the difference from Rung
2, where the cooperative keeps the unallocated `10_000 - sum(share_bps)`
instead. `coop_margin_bps` must be `0..=10_000` and `0` outside Rung 3
(`InvalidCoopMargin`): a margin that silently means nothing is a term the
buyer could misread.

### Push (#378)

`push_shares(entries)` is permissionless and takes up to `MAX_PUSH_SHARES`
(20) leaves with their proofs. An entry is paid when its proof checks against
the root, the member is unpaid, and either:

- its wallet is the wallet the member **bound** (`SharePushed`), or
- its wallet is the **cooperative's own address** — the fallback for a member
  with no wallet. The cooperative commits itself as that member's wallet in
  the leaf at `Draft`, where the buyer can see it, and the push pays the
  cooperative with `ShareToCooperative` so an auditor can see exactly which
  members were paid through it. The cooperative then owes them off chain, as
  in Rung 1.

Anything else — a bad proof, an already-paid member, an unbound wallet, a
transfer that fails on a missing trustline — is skipped and stays claimable
with `claim_share`. The caller picks the order of payment, never the payee or
the amount.

The page cap is measured, not guessed (`docs/gas-costs.md`): a full page of
20 pushes against a 200-member root costs about 12.5M CPU instructions, 65
read and 42 write entries in the native test host — about 3% of the 400M
instruction limit and a fifth of the 200 write entries — leaving room for the
gap between native metering and real WASM cost.

### Binding is an opt-in, not a route (#379)

§6 stands: **the wallet is in the leaf**, and nothing re-routes a share.
`bind_member_wallet(member_hash, wallet)` records that the member's wallet is
live and agrees to receive pushes. It needs both the wallet's signature and
the cooperative's, from `Draft` through `Settled`, and re-binding needs both
again plus `wallet_rebind_cooldown_secs`. It cannot name the cooperative or
the escrow. `push_shares` pays a leaf only when the leaf's own wallet is the
bound one, so binding a different wallet only stops pushes; it can never send
a share anywhere the root does not already name
(`re_binding_cannot_redirect_a_share`). Only the salted hash, the wallet and
the binding time are stored (`MemberWalletBound`).

### The rounding remainder is disclosed (#377)

§7's rule is unchanged — every division floors and the remainder is swept to
the cooperative — and `sweep_member_pool` now emits `AllocationRemainder
{ amount, recipient }` with the part of the sweep that is rounding rather than
unclaimed shares. It is computed from the recorded allocation with the same
`member_share` every claim and push pays (`allocation_remainder`), so it is
always under one unit per member.

Why this policy rather than Hamilton's largest-remainder method, which would
hand the leftover units to the members with the largest fractions:

- **It is computable one member at a time.** Hamilton needs every member's
  fractional part, ranked, before the first payment. Here a claim or a push
  sees one leaf; nothing on chain holds the whole ranked list at claim time.
- **It is order-independent by construction.** `claim_i` reads no other
  member, no index and no claim order. Hamilton's ranking ties whenever two
  shares are equal (three members of 3,333 bps all have the same fraction), so
  it needs a tie-break, which is an order.
- **It is PRD §16.3's own policy**: largest remainder to the cooperative
  account, disclosed.
- **The cost to members is bounded and tiny**: each loses under one smallest
  unit — under 0.0000001 USDC — and the event says exactly how much went where.

Property tests in `contracts/escrow/tests/allocation_rounding.rs` check, over
random pools and allocations of up to 200 members, that no unit is created or
lost, that each member receives the floor of their exact share, and that
reordering the list changes nothing. The worked example is in
[`0003-lifecycle-narrative.md` §13](./0003-lifecycle-narrative.md).

### Cross-language fixtures (#376)

`examples/ts/member-claim/fixtures.ts` writes golden fixtures for 1, 2, 3, 7,
200 and 1,000 members — account and contract wallets — under
`contracts/escrow/tests/fixtures/allocation-merkle/`. The TypeScript test
checks they still match what `merkle.ts` builds; the Rust suite
`allocation_merkle_fixtures.rs` checks the contract computes the same leaves,
roots and proofs and pays claims made with them. `set_allocation` stays:
§4's reasoning holds, so the root is committed alongside the list, never
instead of it. That also caps on-chain claims at `MAX_ALLOCATION_MEMBERS`
(200), while proofs are checked at up to 1,000 members.
