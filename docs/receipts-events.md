# Receipt registry events and an indexer schema

The warehouse receipt registry (`contracts/receipts`) publishes one event
for every lot transition. An indexer that follows these events can rebuild
every lot, its status and its pledge history without reading contract
storage. This page lists the events, their exact shapes and a suggested
Postgres schema. It follows the pattern of [`events.md`](events.md), which
covers the escrow.

The serialized shapes are pinned in
[`contracts/receipts/events.snapshot`](../contracts/receipts/events.snapshot)
and checked by `contracts/receipts/tests/events_snapshot.rs`. A change to that
file is an event-shape change and breaks indexers.

## Lifecycle

```text
  issue_lot ──► Stored ──pledge──► Pledged ──deliver──► Delivered
                 │  ▲                 │
                 │  └──release_pledge─┘
                 ├──split──► (Stored, smaller) + a new Stored lot
                 ├──release (operator, untokenized) ──► Released
                 └──redeem (holder, tokenized) ─────► Released
```

`Delivered` and `Released` are terminal.

## Events

Every event's first topic is its name as a `Symbol`. All data payloads are
maps (`data_format = "map"`), so a decoder reads fields by name. Map keys are
sorted, as XDR requires.

| Event | Emitted by | Topics after the name | Data |
| --- | --- | --- | --- |
| `lot_issued` | `issue_lot` | `lot_id: u64`, `operator: Address` | `commodity: Symbol`, `depositor: Address`, `evidence_hash: BytesN<32>`, `grade: u32`, `intake_at: u64`, `quantity: i128` |
| `lot_pledged` | `pledge` | `lot_id: u64`, `pledgee: Address` | `pledged_by: Address`, `quantity: i128` |
| `lot_unpledged` | `release_pledge` | `lot_id: u64`, `pledgee: Address` | `owner: Address` |
| `lot_delivered` | `deliver` | `lot_id: u64`, `pledgee: Address` | `quantity: i128` |
| `lot_released` | `release`, `redeem` | `lot_id: u64` | `quantity: i128`, `redeemed: bool`, `to: Address` |
| `lot_split` | `split` | `lot_id: u64`, `new_lot_id: u64` | `quantity: i128`, `remaining: i128` |
| `lot_tokenized` | `tokenize` | `lot_id: u64`, `token: Address` | `holder: Address`, `quantity: i128` |
| `operator_set` | `set_operator` | `operator: Address` | `enabled: bool` |

Notes for decoders:

- `lot_split` is the only record of the new lot. The new lot copies the
  parent's operator, depositor, commodity, grade, intake time and evidence
  hash. Its quantity is the event's `quantity`, and the parent keeps
  `remaining`. No `lot_issued` is published for it.
- `lot_released.redeemed` is `true` when the holder of a tokenized lot's
  supply redeemed it, and `false` when the operator released an untokenized
  lot to its depositor.
- For a tokenized lot, `quantity` in `lot_pledged`, `lot_delivered` and
  `lot_released` is the outstanding token supply. It can be below the issued
  quantity if holders burned tokens.
- A tokenized lot's ownership changes through the receipt token's SEP-41
  `transfer` events, not through registry events. Follow the token address
  named in `lot_tokenized`.

To subscribe with `getEvents`, filter on the registry's contract ID, and on
topic 0 for one event type, for example `["lot_pledged", "*", "*"]`.

## Cost

`contracts/receipts/tests/event_cost.rs` measures each transition on the
in-process test host and checks that each one publishes exactly one registry
event. It also checks that no lifecycle event is larger than `lot_issued`,
which carries every lot attribute. Print the table with:

```sh
cargo test -p harvestlock-receipts --test event_cost -- --nocapture
```

These are host CPU instructions, memory bytes and event bytes, not network
fees. [`gas-costs.md`](gas-costs.md) explains the difference.

## Suggested Postgres schema

```sql
-- One row per lot, current state. Rebuilt by replaying events in ledger order.
CREATE TABLE lots (
  registry_id    TEXT        NOT NULL,          -- C... registry contract
  lot_id         NUMERIC(20) NOT NULL,          -- u64
  operator       TEXT        NOT NULL,
  depositor      TEXT        NOT NULL,
  commodity      TEXT        NOT NULL,
  quantity       NUMERIC(39) NOT NULL,          -- i128; current, after splits
  grade          INTEGER     NOT NULL,
  intake_at      TIMESTAMPTZ NOT NULL,
  evidence_hash  BYTEA       NOT NULL CHECK (length(evidence_hash) = 32),
  status         TEXT        NOT NULL CHECK (status IN ('stored','pledged','delivered','released')),
  pledgee        TEXT,                          -- set while pledged
  pledged_by     TEXT,
  token_id       TEXT,                          -- set once tokenized
  parent_lot_id  NUMERIC(20),                   -- set for lots created by a split
  issued_ledger  INTEGER     NOT NULL,
  updated_ledger INTEGER     NOT NULL,
  PRIMARY KEY (registry_id, lot_id),
  CHECK ((status = 'pledged') = (pledgee IS NOT NULL))
);
CREATE INDEX lots_by_status  ON lots (registry_id, status);
CREATE INDEX lots_by_pledgee ON lots (pledgee) WHERE pledgee IS NOT NULL;
CREATE INDEX lots_by_token   ON lots (token_id) WHERE token_id IS NOT NULL;

-- Every event, append-only, for audit and replay.
CREATE TABLE lot_events (
  registry_id TEXT        NOT NULL,
  ledger      INTEGER     NOT NULL,
  tx_hash     BYTEA       NOT NULL,
  event_index INTEGER     NOT NULL,             -- position within the transaction
  lot_id      NUMERIC(20),                      -- NULL for operator_set
  event       TEXT        NOT NULL,             -- lot_issued, lot_pledged, ...
  data        JSONB       NOT NULL,             -- decoded topics and data
  PRIMARY KEY (tx_hash, event_index)
);
CREATE INDEX lot_events_by_lot ON lot_events (registry_id, lot_id, ledger);

-- Registered operators.
CREATE TABLE lot_operators (
  registry_id    TEXT    NOT NULL,
  operator       TEXT    NOT NULL,
  enabled        BOOLEAN NOT NULL,
  updated_ledger INTEGER NOT NULL,
  PRIMARY KEY (registry_id, operator)
);
```

How each event updates `lots`:

| Event | Update |
| --- | --- |
| `lot_issued` | Insert with `status = 'stored'`. |
| `lot_split` | Set the parent's `quantity = remaining`. Insert the new lot as a copy of the parent with `quantity`, `parent_lot_id = lot_id` and `status = 'stored'`. |
| `lot_pledged` | Set `status = 'pledged'`, `pledgee`, `pledged_by`. |
| `lot_unpledged` | Set `status = 'stored'`; clear `pledgee` and `pledged_by`. |
| `lot_delivered` | Set `status = 'delivered'`. |
| `lot_released` | Set `status = 'released'`. |
| `lot_tokenized` | Set `token_id`. |

Write each event and its `lots` update in one database transaction, keyed by
`(tx_hash, event_index)`, so a replayed event is a no-op.
