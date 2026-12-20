//! #409 — pin every receipt registry event's serialized XDR shape in a
//! committed snapshot, the same guard `contracts/escrow/tests/events_snapshot.rs`
//! puts on the escrow's events.
//!
//! An indexer following lots (`docs/receipts-events.md`) decodes by topic
//! position and data-map key. A renamed field, a reordered `#[topic]` or a
//! changed type would still decode, and mean something else. This suite
//! serializes one instance of each `#[contractevent]` with the SDK's own
//! `to_xdr`, renders it canonically (addresses become `Address`, every other
//! value is kept), and compares the result with
//! `contracts/receipts/events.snapshot`. Re-bless an intended change with:
//!
//! ```text
//! BLESS_EVENTS_SNAPSHOT=1 cargo test -p harvestlock-receipts --test events_snapshot
//! ```

use harvestlock_receipts::{
    LotDelivered, LotIssued, LotPledged, LotReleased, LotSplit, LotTokenized, LotUnpledged,
    OperatorSet, ReceiptRegistryContract,
};
use soroban_sdk::testutils::{Address as _, EnvTestConfig};
use soroban_sdk::xdr::{ContractEventBody, ScMap, ScVal};
use soroban_sdk::{symbol_short, Address, BytesN, Env, Event};

const SNAPSHOT_PATH: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/events.snapshot");

/// The canonical, line-oriented rendering of one `ScVal`.
///
/// Scalars and symbols keep their values so a changed enum discriminant or a
/// renamed data key is caught. Addresses are replaced by their type name: the
/// values are random per run, and their *type and position* is what an indexer
/// depends on. Any future event field of another type falls into the explicit
/// arms below; the fallback is `{:?}` so an unexpected type still produces a
/// stable-enough line to review by hand.
fn canonical(value: &ScVal) -> String {
    match value {
        ScVal::Void => "Void".to_string(),
        ScVal::Bool(b) => format!("Bool({b})"),
        ScVal::U32(n) => format!("U32({n})"),
        ScVal::I32(n) => format!("I32({n})"),
        ScVal::U64(n) => format!("U64({n})"),
        ScVal::I64(n) => format!("I64({n})"),
        ScVal::Timepoint(n) => format!("Timepoint({})", n.0),
        ScVal::Duration(n) => format!("Duration({})", n.0),
        ScVal::U128(parts) => format!("U128({},{})", parts.hi, parts.lo),
        ScVal::I128(parts) => format!("I128({},{})", parts.hi, parts.lo),
        ScVal::Bytes(bytes) => format!("Bytes(<{} bytes>)", bytes.len()),
        ScVal::String(s) => format!("String({})", String::from_utf8_lossy(s.as_ref())),
        ScVal::Symbol(s) => format!("Symbol({})", String::from_utf8_lossy(s.as_ref())),
        ScVal::Address(_) => "Address".to_string(),
        ScVal::Vec(Some(values)) => {
            let inner: std::vec::Vec<String> = values.iter().map(|v| canonical(v)).collect();
            format!("Vec([{}])", inner.join(", "))
        }
        ScVal::Vec(None) => "Vec(None)".to_string(),
        ScVal::Map(Some(map)) => canonical_map(map),
        ScVal::Map(None) => "Map(None)".to_string(),
        other => format!("{other:?}"),
    }
}

fn canonical_map(map: &ScMap) -> String {
    let entries: std::vec::Vec<String> = map
        .iter()
        .map(|entry| format!("{}: {}", canonical(&entry.key), canonical(&entry.val)))
        .collect();
    format!("Map({{{}}})", entries.join(", "))
}

/// Serialize one event instance and return its snapshot line.
fn line(env: &Env, contract: &Address, event: impl Event) -> String {
    let serialized = event.to_xdr(env, contract);
    let ContractEventBody::V0(body) = &serialized.body;
    let topics: std::vec::Vec<String> = body.topics.iter().map(|t| canonical(t)).collect();
    let name = match body.topics.first() {
        Some(ScVal::Symbol(s)) => String::from_utf8_lossy(s.as_ref()).to_string(),
        other => panic!("event topic 0 is not a Symbol: {other:?}"),
    };
    format!(
        "{} topics=[{}] data={}",
        name,
        topics.join(", "),
        canonical(&body.data)
    )
}

#[test]
fn every_event_matches_the_committed_snapshot() {
    let env = Env::new_with_config(EnvTestConfig {
        capture_snapshot_at_drop: false,
    });
    let contract = env.register(ReceiptRegistryContract, (Address::generate(&env),));
    let party = Address::generate(&env);
    let other = Address::generate(&env);

    let lines = std::vec![
        line(
            &env,
            &contract,
            LotIssued {
                lot_id: 7,
                operator: party.clone(),
                depositor: other.clone(),
                commodity: symbol_short!("maize"),
                quantity: 10_000,
                grade: 2,
                intake_at: 1_767_225_600,
                evidence_hash: BytesN::from_array(&env, &[9; 32]),
            },
        ),
        line(
            &env,
            &contract,
            LotPledged {
                lot_id: 7,
                pledgee: party.clone(),
                pledged_by: other.clone(),
                quantity: 10_000,
            },
        ),
        line(
            &env,
            &contract,
            LotUnpledged {
                lot_id: 7,
                pledgee: party.clone(),
                owner: other.clone(),
            },
        ),
        line(
            &env,
            &contract,
            LotDelivered {
                lot_id: 7,
                pledgee: party.clone(),
                quantity: 10_000,
            },
        ),
        line(
            &env,
            &contract,
            LotReleased {
                lot_id: 7,
                to: other.clone(),
                quantity: 10_000,
                redeemed: false,
            },
        ),
        line(
            &env,
            &contract,
            LotSplit {
                lot_id: 7,
                new_lot_id: 8,
                quantity: 2_500,
                remaining: 7_500,
            },
        ),
        line(
            &env,
            &contract,
            LotTokenized {
                lot_id: 7,
                token: party.clone(),
                holder: other.clone(),
                quantity: 10_000,
            },
        ),
        line(
            &env,
            &contract,
            OperatorSet {
                operator: party.clone(),
                enabled: true,
            },
        ),
    ];

    let actual = format!(
        "# Pinned serialized shape of every receipt registry event (issue #409).\n\
         #\n\
         # Each line is one #[contractevent]: its topic-0 name, the full topic\n\
         # list in order, and the data map with key order preserved. Addresses\n\
         # are shown as `Address`; every other value is pinned literally.\n\
         # docs/receipts-events.md describes each event and an indexer schema.\n\
         #\n\
         # A change to this file is an event-shape change and breaks indexers.\n\
         # Regenerate with:\n\
         #\n\
         #   BLESS_EVENTS_SNAPSHOT=1 cargo test -p harvestlock-receipts --test events_snapshot\n\
         #\n\
         {}\n",
        lines.join("\n")
    );

    if std::env::var("BLESS_EVENTS_SNAPSHOT").ok().as_deref() == Some("1") {
        std::fs::write(SNAPSHOT_PATH, &actual).expect("write events.snapshot");
        println!("BLESS_EVENTS_SNAPSHOT=1: wrote {SNAPSHOT_PATH}");
        return;
    }

    let committed = std::fs::read_to_string(SNAPSHOT_PATH)
        .unwrap_or_else(|e| panic!("read {SNAPSHOT_PATH}: {e}"));
    let actual_lines: std::vec::Vec<&str> = actual.lines().collect();
    let committed_lines: std::vec::Vec<&str> = committed.lines().collect();
    for (i, (want, got)) in committed_lines.iter().zip(actual_lines.iter()).enumerate() {
        assert_eq!(
            want,
            got,
            "events.snapshot drifted at line {}. If intended, re-bless with:\n\
             BLESS_EVENTS_SNAPSHOT=1 cargo test -p harvestlock-receipts --test events_snapshot",
            i + 1
        );
    }
    assert_eq!(
        committed_lines.len(),
        actual_lines.len(),
        "events.snapshot has a different number of lines; re-bless it"
    );
}
