//! Issue #411: quality evidence committed with the delivery attestation.
//!
//! `confirm_delivery_with_evidence` is `confirm_delivery` plus a
//! [`DeliveryEvidence`] — moisture in basis points, the aflatoxin result in
//! parts per billion, and the SHA-256 of the lab sheet. These tests pin:
//!
//! * the evidence reaches `get_commitment_view` (schema version 5) and the
//!   `DeliveryConfirmed` event, and is `None` on the plain path;
//! * the bounds — the largest possible reading is accepted, one past it is
//!   not, and an all-zero hash is not a document;
//! * a rejected call writes nothing and is checked before the operator's
//!   signature is asked for;
//! * the evidence changes nothing about the money: both paths settle the
//!   same commitment to the same balances.

#[path = "common/mod.rs"]
mod common;

use common::{advance_to_remainder_funded, world, World, CONTRACTED_QUANTITY, DELIVERY_WINDOW};
use harvestlock_escrow::{
    DeliveryConfirmed, DeliveryEvidence, Error, Status, COMMITMENT_VIEW_SCHEMA_VERSION,
    MAX_AFLATOXIN_PPB, MAX_MOISTURE_BP,
};
use soroban_sdk::testutils::{Events as _, Ledger as _};
use soroban_sdk::{BytesN, Env, Event as _};

fn evidence(env: &Env, moisture_bp: u32, aflatoxin_ppb: u32, hash: [u8; 32]) -> DeliveryEvidence {
    DeliveryEvidence {
        moisture_bp,
        aflatoxin_ppb,
        evidence_hash: BytesN::from_array(env, &hash),
    }
}

fn lab_sheet(env: &Env) -> DeliveryEvidence {
    evidence(env, 1_350, 8, [0x5Cu8; 32])
}

/// A locked commitment, driven to `ReadyForDelivery` with the remainder funded.
fn ready() -> World {
    let w = world(3_000, 2_000);
    w.contract.lock();
    advance_to_remainder_funded(&w);
    w
}

/// Whether the last invocation emitted exactly this `DeliveryConfirmed`.
fn emitted(w: &World, expected: DeliveryConfirmed) -> bool {
    let want = expected.to_xdr(&w.env, &w.contract.address);
    w.env
        .events()
        .all()
        .filter_by_contract(&w.contract.address)
        .events()
        .iter()
        .any(|e| *e == want)
}

#[test]
fn evidence_is_recorded_in_the_view_and_the_event() {
    let w = ready();
    let ev = lab_sheet(&w.env);

    w.contract
        .confirm_delivery_with_evidence(&CONTRACTED_QUANTITY, &1, &ev);

    let view = w.contract.get_commitment_view();
    assert_eq!(view.schema_version, 5);
    assert_eq!(view.schema_version, COMMITMENT_VIEW_SCHEMA_VERSION);
    assert_eq!(view.status, Status::Delivered);
    assert_eq!(view.delivery.delivered_quantity, CONTRACTED_QUANTITY);
    assert_eq!(view.delivery.grade_index, 1);
    assert_eq!(view.delivery.settlement_bps, 9_000);
    assert_eq!(view.delivery.evidence, Some(ev.clone()));
    assert!(emitted(
        &w,
        DeliveryConfirmed {
            grade_index: 1,
            delivered_quantity: CONTRACTED_QUANTITY,
            settlement_bps: 9_000,
            evidence: Some(ev),
        }
    ));
}

#[test]
fn plain_confirm_records_no_evidence() {
    let w = ready();
    assert_eq!(w.contract.get_commitment_view().delivery.evidence, None);

    w.contract.confirm_delivery(&CONTRACTED_QUANTITY, &0);

    let view = w.contract.get_commitment_view();
    assert_eq!(view.status, Status::Delivered);
    assert_eq!(view.delivery.evidence, None);
    assert!(emitted(
        &w,
        DeliveryConfirmed {
            grade_index: 0,
            delivered_quantity: CONTRACTED_QUANTITY,
            settlement_bps: 10_000,
            evidence: None,
        }
    ));
}

#[test]
fn the_largest_possible_readings_are_accepted() {
    let cases = [
        ("both readings zero", 0, 0, [0x01u8; 32]),
        ("moisture at 100%", MAX_MOISTURE_BP, 0, [0x01u8; 32]),
        (
            "aflatoxin at the whole sample",
            0,
            MAX_AFLATOXIN_PPB,
            [0x01u8; 32],
        ),
        ("a hash with one non-zero byte", 1_200, 4, {
            let mut h = [0u8; 32];
            h[31] = 1;
            h
        }),
    ];
    for (name, moisture_bp, aflatoxin_ppb, hash) in cases {
        let w = ready();
        let ev = evidence(&w.env, moisture_bp, aflatoxin_ppb, hash);
        let got = w
            .contract
            .try_confirm_delivery_with_evidence(&CONTRACTED_QUANTITY, &0, &ev);
        assert!(got.is_ok(), "{name}: {got:?}");
        assert_eq!(
            w.contract.get_commitment_view().delivery.evidence,
            Some(ev),
            "{name}"
        );
    }
}

#[test]
fn out_of_bounds_evidence_is_rejected_and_writes_nothing() {
    let cases = [
        ("moisture over 100%", MAX_MOISTURE_BP + 1, 0, [0x01u8; 32]),
        ("moisture at u32::MAX", u32::MAX, 0, [0x01u8; 32]),
        (
            "aflatoxin over the whole sample",
            0,
            MAX_AFLATOXIN_PPB + 1,
            [0x01u8; 32],
        ),
        ("aflatoxin at u32::MAX", 0, u32::MAX, [0x01u8; 32]),
        ("an all-zero evidence hash", 1_200, 4, [0u8; 32]),
    ];
    for (name, moisture_bp, aflatoxin_ppb, hash) in cases {
        let w = ready();
        let ev = evidence(&w.env, moisture_bp, aflatoxin_ppb, hash);
        assert_eq!(
            w.contract
                .try_confirm_delivery_with_evidence(&CONTRACTED_QUANTITY, &0, &ev),
            Err(Ok(Error::InvalidDeliveryEvidence)),
            "{name}"
        );
        let view = w.contract.get_commitment_view();
        assert_eq!(view.status, Status::ReadyForDelivery, "{name}");
        assert_eq!(view.delivery.evidence, None, "{name}");
        assert_eq!(view.delivery.delivered_quantity, 0, "{name}");
    }
}

#[test]
fn evidence_is_checked_before_the_operator_signs() {
    let w = ready();
    // From here on no authorization is mocked: any `require_auth` fails.
    w.env.set_auths(&[]);

    let bad = evidence(&w.env, MAX_MOISTURE_BP + 1, 0, [0x01u8; 32]);
    assert_eq!(
        w.contract
            .try_confirm_delivery_with_evidence(&CONTRACTED_QUANTITY, &0, &bad),
        Err(Ok(Error::InvalidDeliveryEvidence)),
        "bad evidence must fail before the signature is checked"
    );

    // The same call with good evidence reaches `require_auth` and fails there.
    let good = lab_sheet(&w.env);
    let got = w
        .contract
        .try_confirm_delivery_with_evidence(&CONTRACTED_QUANTITY, &0, &good);
    assert!(
        matches!(got, Err(Err(_))),
        "valid evidence without the operator's signature must fail auth, got {got:?}"
    );
    assert_eq!(
        w.contract.get_commitment_view().status,
        Status::ReadyForDelivery
    );
}

#[test]
fn the_existing_guards_run_before_the_evidence_check() {
    let bad = |env: &Env| evidence(env, MAX_MOISTURE_BP + 1, 0, [0u8; 32]);

    // Wrong state: the remainder is not funded yet.
    let w = world(3_000, 2_000);
    w.contract.lock();
    assert_eq!(
        w.contract
            .try_confirm_delivery_with_evidence(&CONTRACTED_QUANTITY, &0, &bad(&w.env)),
        Err(Ok(Error::InvalidState))
    );

    // Out-of-range grade.
    let w = ready();
    assert_eq!(
        w.contract
            .try_confirm_delivery_with_evidence(&CONTRACTED_QUANTITY, &99, &bad(&w.env)),
        Err(Ok(Error::InvalidGradeIndex))
    );

    // Delivery deadline strictly passed.
    let w = ready();
    let created_at = w.contract.get_commitment_view().created_at;
    w.env
        .ledger()
        .set_timestamp(created_at + DELIVERY_WINDOW + 1);
    assert_eq!(
        w.contract
            .try_confirm_delivery_with_evidence(&CONTRACTED_QUANTITY, &0, &lab_sheet(&w.env)),
        Err(Ok(Error::DeliveryDeadlinePassed))
    );
}

#[test]
fn evidence_cannot_be_replaced_after_delivery() {
    let w = ready();
    let first = lab_sheet(&w.env);
    w.contract
        .confirm_delivery_with_evidence(&CONTRACTED_QUANTITY, &0, &first);

    let second = evidence(&w.env, 900, 2, [0x77u8; 32]);
    assert_eq!(
        w.contract
            .try_confirm_delivery_with_evidence(&CONTRACTED_QUANTITY, &2, &second),
        Err(Ok(Error::InvalidState))
    );
    assert_eq!(
        w.contract.get_commitment_view().delivery.evidence,
        Some(first)
    );
}

#[test]
fn evidence_does_not_change_the_settlement() {
    let plain = ready();
    plain.contract.confirm_delivery(&800, &2);
    plain.contract.settle();

    let with_evidence = ready();
    with_evidence
        .contract
        .confirm_delivery_with_evidence(&800, &2, &lab_sheet(&with_evidence.env));
    with_evidence.contract.settle();

    let a = plain.contract.get_commitment_view();
    let b = with_evidence.contract.get_commitment_view();
    assert_eq!(a.status, Status::Settled);
    assert_eq!(b.status, Status::Settled);
    assert_eq!(a.delivery.settlement_bps, b.delivery.settlement_bps);
    assert_eq!(
        plain.token.balance(&plain.cooperative),
        with_evidence.token.balance(&with_evidence.cooperative)
    );
    assert_eq!(
        plain.token.balance(&plain.buyer),
        with_evidence.token.balance(&with_evidence.buyer)
    );
    // Settling does not drop the record.
    assert_eq!(b.delivery.evidence, Some(lab_sheet(&with_evidence.env)));
}
