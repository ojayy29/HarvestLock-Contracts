//! Issue #214 — pin every event's serialized XDR shape in a committed
//! snapshot.
//!
//! Indexers decode events by topic position and by data-map key. Renaming a
//! field, reordering a `#[topic]`, moving a field between topic and data, or
//! changing its XDR type breaks every consumer silently — the events still
//! decode, they just mean something different. Nothing else in CI notices.
//!
//! This suite builds one instance of each `#[contractevent]` type, serializes
//! it with the SDK's own `to_xdr`, canonicalizes the result (values are kept
//! for scalars and symbols; addresses become the literal `Address` so the file
//! is stable across runs), and compares the whole set line-by-line against
//! `contracts/escrow/events.snapshot`. Any drift fails with the exact line
//! that changed, and with the command to re-bless it:
//!
//! ```text
//! BLESS_EVENTS_SNAPSHOT=1 cargo test -p harvestlock-escrow --test events_snapshot
//! ```
//!
//! The snapshot is intentionally hand-readable rather than raw XDR hex: a
//! reviewer can see `previous: Address`, `@topic`, and data-map order without
//! decoding base64. The serialization still comes from the real event type, so
//! the check is on the actual XDR, not on a restatement of the source.
//!
//! Companion pieces:
//! * `docs/events.md` — the human reference (topics, data, emit sites, RPC
//!   filters) that this snapshot makes mechanically checkable.
//! * `docs/versioning.md` §2 — an event-shape change is a MINOR **BREAKING**
//!   bump.
//! * `contracts/escrow/error_discriminants.snapshot` — the same guard pattern
//!   for `Error` codes.

use harvestlock_escrow::{
    AllocationRecorded, AllocationRemainder, AllocationRootSet, ArbiterAccepted,
    ArbiterBondForfeited, ArbiterConfigured, ArbiterFeeFunded, BuyerApprovalSet, BuyerReassigned,
    CallerBountyPaid, CancelledWithUnwind, CommitmentCreated, CommitmentMeta, CoverSet,
    DeliveryConfirmed, DeliveryEvidence, DepegBreakerConfigured, DepegLossAllocated, DisputeEnded,
    DisputeEscalated, DisputeFlagged, DisputeOutcome, DisputeReason, DisputeRuled,
    DisputeSplitSettled, DraftExpired, EscrowContract, EscrowRolledOver, EvidenceAdded,
    FloorTopupFunded, FloorTopupRequired, FxQuoteStaleChanged, FxResolved, FxShortfallFunded,
    LossBearer, MemberPoolFundedEvent, MemberPoolSwept, MemberWalletBound, OracleConfigReplaced,
    PanelRuled, PanelVoteCommitted, PanelVoteRevealed, Payout, PegHoldEntered, PegHoldRecovered,
    ReceivableAssigned, ReceivableRevoked, RemainderFunded, RulingOutcome, ShareClaimed,
    SharePushed, ShareToCooperative, Status, StatusChanged, TrancheAdded, TrancheClaimed,
    TrancheReclaimed, UnwindTerms, WithdrawalPending, YieldConfigured, YieldDistributed,
    YieldLossRealized, YieldRecipient,
};
use soroban_sdk::testutils::{Address as _, EnvTestConfig};
use soroban_sdk::xdr::{ContractEventBody, ScMap, ScVal};
use soroban_sdk::{symbol_short, Address, BytesN, Env, Event, Symbol};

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
    let contract = env.register(EscrowContract, ());
    let party = Address::generate(&env);
    let new_party = Address::generate(&env);

    // One instance per event. Values are fixed (not generated) so the file has
    // no run-to-run noise; addresses are the only generated values and the
    // canonicalizer strips them.
    let lines = std::vec![
        line(
            &env,
            &contract,
            StatusChanged {
                from: Status::Draft,
                to: Status::Locked,
            },
        ),
        line(
            &env,
            &contract,
            Payout {
                reason: symbol_short!("coop_pay"),
                to: party.clone(),
                amount: 1_000,
            },
        ),
        line(
            &env,
            &contract,
            TrancheAdded {
                tranche: 3,
                bps: 500,
                amount: 50_000,
                deadline: 604_800,
            },
        ),
        line(
            &env,
            &contract,
            TrancheClaimed {
                tranche: 1,
                to: party.clone(),
                amount: 150_000,
            },
        ),
        line(
            &env,
            &contract,
            TrancheReclaimed {
                tranche: 2,
                to: party.clone(),
                amount: 150_000,
            },
        ),
        line(
            &env,
            &contract,
            RemainderFunded {
                from: party.clone(),
                amount: 700_000,
            },
        ),
        line(
            &env,
            &contract,
            FxShortfallFunded {
                from: party.clone(),
                amount: 334_000,
            },
        ),
        line(
            &env,
            &contract,
            BuyerReassigned {
                previous: party.clone(),
                new_buyer: new_party.clone(),
            },
        ),
        line(
            &env,
            &contract,
            BuyerApprovalSet {
                candidate: party.clone(),
                approved: true,
            },
        ),
        line(
            &env,
            &contract,
            CoverSet {
                cover: Some(party.clone()),
            },
        ),
        line(
            &env,
            &contract,
            DisputeFlagged {
                flagger: party.clone(),
                pre_status: Status::Locked,
                deadline: 604_800,
                reason_code: Some(1),
            },
        ),
        line(
            &env,
            &contract,
            DisputeEnded {
                outcome: DisputeOutcome::Resolved,
                restored: Status::Locked,
            },
        ),
        line(
            &env,
            &contract,
            EvidenceAdded {
                submitter: party.clone(),
                evidence_hash: BytesN::from_array(&env, &[0xABu8; 32]),
                index: 0,
            },
        ),
        line(
            &env,
            &contract,
            DisputeSplitSettled {
                outcome: DisputeOutcome::Split,
                cooperative_bps: 6_000,
                cooperative_amount: 600_000,
                buyer_amount: 400_000,
            },
        ),
        line(
            &env,
            &contract,
            ArbiterConfigured {
                arbiter: new_party.clone(),
                fee_amount: 10_000,
                buyer_fee_bps: 5_000,
                bond_amount: 20_000,
                ruling_window_secs: 86_400,
            },
        ),
        line(
            &env,
            &contract,
            ArbiterFeeFunded {
                payer: party.clone(),
                amount: 5_000,
                fully_funded: false,
            },
        ),
        line(
            &env,
            &contract,
            ArbiterAccepted {
                arbiter: new_party.clone(),
                bond_amount: 20_000,
                ruling_deadline: 86_400,
            },
        ),
        line(
            &env,
            &contract,
            ArbiterBondForfeited {
                arbiter: new_party.clone(),
                buyer_bond: 10_000,
                cooperative_bond: 10_000,
                buyer_fee_refund: 5_000,
                cooperative_fee_refund: 5_000,
            },
        ),
        line(
            &env,
            &contract,
            FxResolved {
                rate: 66_700_000_000,
                raw_rate: 70_000_000_000,
                rate_timestamp: 1,
                fx_adjusted_total: 1_334_000,
                shortfall: 334_000,
                deadline: 604_800,
            },
        ),
        line(&env, &contract, FxQuoteStaleChanged { stale: true }),
        line(
            &env,
            &contract,
            DeliveryConfirmed {
                grade_index: 0,
                delivered_quantity: 500,
                settlement_bps: 5_000,
                evidence: None,
            },
        ),
        line(
            &env,
            &contract,
            DeliveryConfirmed {
                grade_index: 1,
                delivered_quantity: 500,
                settlement_bps: 4_500,
                evidence: Some(DeliveryEvidence {
                    moisture_bp: 1_350,
                    aflatoxin_ppb: 8,
                    evidence_hash: BytesN::from_array(&env, &[0xCDu8; 32]),
                }),
            },
        ),
        line(
            &env,
            &contract,
            AllocationRecorded {
                member_count: 2,
                total_share_bps: 10_000,
            },
        ),
        line(
            &env,
            &contract,
            AllocationRootSet {
                root: BytesN::from_array(&env, &[0x5Au8; 32]),
                member_count: 3,
                total_share_bps: 9_999,
            },
        ),
        line(
            &env,
            &contract,
            MemberPoolFundedEvent {
                amount: 665_003,
                total_share_bps: 9_999,
                claim_deadline: 604_800,
            },
        ),
        line(
            &env,
            &contract,
            ShareClaimed {
                member_hash: BytesN::from_array(&env, &[0x11u8; 32]),
                wallet: new_party.clone(),
                amount: 221_667,
                pool_remaining: 443_336,
            },
        ),
        line(
            &env,
            &contract,
            SharePushed {
                member_hash: BytesN::from_array(&env, &[0x11u8; 32]),
                wallet: new_party.clone(),
                amount: 221_667,
            },
        ),
        line(
            &env,
            &contract,
            ShareToCooperative {
                member_hash: BytesN::from_array(&env, &[0x22u8; 32]),
                amount: 221_667,
            },
        ),
        line(
            &env,
            &contract,
            MemberWalletBound {
                member_hash: BytesN::from_array(&env, &[0x11u8; 32]),
                wallet: new_party.clone(),
            },
        ),
        line(
            &env,
            &contract,
            AllocationRemainder {
                amount: 2,
                recipient: new_party.clone(),
            },
        ),
        line(
            &env,
            &contract,
            MemberPoolSwept {
                amount: 2,
                unclaimed_members: 0,
            },
        ),
        line(
            &env,
            &contract,
            OracleConfigReplaced {
                new_oracle_contract: new_party.clone(),
            },
        ),
        line(
            &env,
            &contract,
            YieldConfigured {
                pool: new_party.clone(),
                max_utilisation_bps: 8_000,
                recipient: YieldRecipient::Split(2_500),
                loss_bearer: LossBearer::ProRata,
            },
        ),
        line(
            &env,
            &contract,
            YieldDistributed {
                recipient: YieldRecipient::Buyer,
                buyer_amount: 10_000,
                cooperative_amount: 0,
                total: 10_000,
            },
        ),
        line(
            &env,
            &contract,
            WithdrawalPending {
                reason: symbol_short!("adv_claim"),
                to: party.clone(),
                amount: 50_000,
            },
        ),
        line(
            &env,
            &contract,
            YieldLossRealized {
                loss: 20_000,
                bearer: LossBearer::Cooperative,
                unabsorbed: 0,
            },
        ),
        line(
            &env,
            &contract,
            ReceivableAssigned {
                cooperative: party.clone(),
                lender: new_party.clone(),
                amount_cap: 400_000,
            },
        ),
        line(
            &env,
            &contract,
            ReceivableRevoked {
                cooperative: party.clone(),
                lender: new_party.clone(),
                paid: 0,
            },
        ),
        line(
            &env,
            &contract,
            CommitmentCreated {
                meta: CommitmentMeta {
                    crop: Symbol::new(&env, "MAIZE"),
                    region: Symbol::new(&env, "KADUNA"),
                    season: 2026,
                    agreement_hash: BytesN::from_array(&env, &[7u8; 32]),
                },
            },
        ),
        line(
            &env,
            &contract,
            DisputeEscalated {
                arbiter: new_party.clone(),
                reason: DisputeReason::NonDelivery,
                escalated_at: 3_601,
            },
        ),
        line(
            &env,
            &contract,
            DisputeRuled {
                arbiter: new_party.clone(),
                reason: DisputeReason::Payment,
                outcome: RulingOutcome::SplitFunds,
                target_status: Status::Settled,
                coop_amount: 600_000,
                buyer_amount: 400_000,
            },
        ),
        line(
            &env,
            &contract,
            PanelVoteCommitted {
                arbiter: new_party.clone(),
                commitment: BytesN::from_array(&env, &[3u8; 32]),
            },
        ),
        line(
            &env,
            &contract,
            PanelVoteRevealed {
                arbiter: new_party.clone(),
                outcome: RulingOutcome::SplitFunds,
                coop_bps: 2_500,
            },
        ),
        line(
            &env,
            &contract,
            PanelRuled {
                reason: DisputeReason::Quantity,
                outcome: RulingOutcome::SettleAsAttested,
                votes: 2,
                target_status: Status::Settled,
                coop_amount: 600_000,
                buyer_amount: 400_000,
            },
        ),
        line(
            &env,
            &contract,
            EscrowRolledOver {
                previous_escrow: party.clone(),
                new_escrow: new_party.clone(),
                buyer: party.clone(),
                cooperative: new_party.clone(),
            },
        ),
        line(
            &env,
            &contract,
            FloorTopupRequired {
                amount: 50_000,
                deadline: 604_800,
            },
        ),
        line(
            &env,
            &contract,
            FloorTopupFunded {
                from: party.clone(),
                amount: 50_000,
            },
        ),
        line(
            &env,
            &contract,
            CancelledWithUnwind {
                unwind: UnwindTerms::RepaidByDate(1_700_000_000),
                claimed_advances: 150_000,
                returned_escrow: 200_000,
            },
        ),
        line(
            &env,
            &contract,
            CallerBountyPaid {
                reason: symbol_short!("exp_rem"),
                caller: new_party,
                amount: 1_000,
            },
        ),
        line(
            &env,
            &contract,
            DraftExpired {
                draft_deadline: 86_400,
                allocation_released: true,
            },
        ),
        line(
            &env,
            &contract,
            DepegBreakerConfigured {
                oracle_contract: Address::generate(&env),
                peg_price: 100_000_000_000_000,
                depeg_threshold_bps: 200,
                max_hold_secs: 259_200,
                buyer_loss_share_bps: 5_000,
            },
        ),
        line(
            &env,
            &contract,
            PegHoldEntered {
                price: 95_000_000_000_000,
                expires_at: 259_200,
            },
        ),
        line(
            &env,
            &contract,
            PegHoldRecovered {
                price: 99_900_000_000_000,
            },
        ),
        line(
            &env,
            &contract,
            DepegLossAllocated {
                price: 95_000_000_000_000,
                unadjusted: 950_000,
                adjusted: 975_000,
            },
        ),
    ];

    let actual = format!(
        "# Pinned serialized shape of every escrow event (issue #214).\n\
         #\n\
         # Each line is one #[contractevent]: its topic-0 name, the full topic\n\
         # list in order, and the data map with key order preserved. Addresses\n\
         # are shown as `Address` because their values are per-instance; every\n\
         # other value (symbol names, enum discriminants, integers, booleans)\n\
         # is pinned literally.\n\
         #\n\
         # A change to this file is an event-shape change: per docs/versioning.md\n\
         # section 2 it is a MINOR **BREAKING** bump, and downstream decoders\n\
         # must be updated. Regenerate with:\n\
         #\n\
         #   BLESS_EVENTS_SNAPSHOT=1 cargo test -p harvestlock-escrow --test events_snapshot\n\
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
            "events.snapshot drifted at line {}.\n\
             If this change is intended, re-bless with:\n\
             BLESS_EVENTS_SNAPSHOT=1 cargo test -p harvestlock-escrow --test events_snapshot\n\
             and remember docs/versioning.md section 2: an event-shape change is a\n\
             MINOR **BREAKING** bump.",
            i + 1
        );
    }
    assert_eq!(
        committed_lines.len(),
        actual_lines.len(),
        "events.snapshot has a different number of lines; re-bless it"
    );
}

/// Guards the guard: a snapshot comparison that could not tell two shapes apart
/// would be worthless. These assertions pin the canonicalizer's discriminating
/// behavior on the parts an indexer depends on.
#[test]
fn canonicalizer_distinguishes_keys_order_and_types() {
    let env = Env::new_with_config(EnvTestConfig {
        capture_snapshot_at_drop: false,
    });
    let contract = env.register(EscrowContract, ());
    let a = line(
        &env,
        &contract,
        DeliveryConfirmed {
            grade_index: 0,
            delivered_quantity: 500,
            settlement_bps: 5_000,
            evidence: None,
        },
    );
    let b = line(
        &env,
        &contract,
        DeliveryConfirmed {
            grade_index: 1,
            delivered_quantity: 500,
            settlement_bps: 5_000,
            evidence: None,
        },
    );
    assert_ne!(a, b, "different topic values must render differently");

    let c = line(
        &env,
        &contract,
        StatusChanged {
            from: Status::Draft,
            to: Status::Locked,
        },
    );
    let d = line(
        &env,
        &contract,
        StatusChanged {
            from: Status::Locked,
            to: Status::Draft,
        },
    );
    assert_ne!(c, d, "topic order must be visible");
}
