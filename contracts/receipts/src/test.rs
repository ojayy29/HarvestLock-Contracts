#![cfg(test)]
extern crate std;

use super::*;
use harvestlock_receipt_token::{ReceiptTokenContract, ReceiptTokenContractClient};
use soroban_sdk::testutils::{Address as _, AuthorizedFunction, Events as _};
use soroban_sdk::{symbol_short, token, Event, String};

const LOT: u64 = 7;
const QUANTITY: i128 = 10_000;

struct World<'a> {
    env: Env,
    registry: ReceiptRegistryContractClient<'a>,
    admin: Address,
    operator: Address,
    depositor: Address,
}

fn evidence(env: &Env) -> BytesN<32> {
    BytesN::from_array(env, &[9; 32])
}

fn world() -> World<'static> {
    let env = Env::default();
    env.mock_all_auths();
    let admin = Address::generate(&env);
    let id = env.register(ReceiptRegistryContract, (admin.clone(),));
    let registry = ReceiptRegistryContractClient::new(&env, &id);
    let operator = Address::generate(&env);
    registry.set_operator(&operator, &true);
    let depositor = Address::generate(&env);
    World {
        env,
        registry,
        admin,
        operator,
        depositor,
    }
}

fn issue(w: &World, lot_id: u64) {
    w.registry.issue_lot(
        &w.operator,
        &lot_id,
        &w.depositor,
        &symbol_short!("maize"),
        &QUANTITY,
        &2,
        &1_767_225_600,
        &evidence(&w.env),
    );
}

fn deploy_token<'a>(w: &World<'a>, lot_id: u64) -> ReceiptTokenContractClient<'a> {
    let id = w.env.register(
        ReceiptTokenContract,
        (
            w.registry.address.clone(),
            lot_id,
            String::from_str(&w.env, "Maize lot 7"),
            String::from_str(&w.env, "RCPT7"),
        ),
    );
    ReceiptTokenContractClient::new(&w.env, &id)
}

/// The function the last call required `who` to authorize, if any.
fn required_auth(w: &World, who: &Address) -> Option<Symbol> {
    w.env.auths().into_iter().find_map(|(addr, inv)| {
        if &addr != who {
            return None;
        }
        match inv.function {
            AuthorizedFunction::Contract((_, name, _)) => Some(name),
            _ => None,
        }
    })
}

#[test]
fn issue_lot_records_every_attribute() {
    let w = world();
    issue(&w, LOT);
    assert_eq!(
        required_auth(&w, &w.operator),
        Some(Symbol::new(&w.env, "issue_lot"))
    );
    let lot = w.registry.get_lot(&LOT);
    assert_eq!(
        lot,
        Lot {
            operator: w.operator.clone(),
            depositor: w.depositor.clone(),
            commodity: symbol_short!("maize"),
            quantity: QUANTITY,
            grade: 2,
            intake_at: 1_767_225_600,
            evidence_hash: evidence(&w.env),
            status: LotStatus::Stored,
            pledgee: None,
            pledged_by: None,
            token: None,
            parent: None,
        }
    );
    assert!(w.registry.transferable(&LOT));
}

#[test]
fn issue_lot_refuses_bad_input() {
    let w = world();
    let stranger = Address::generate(&w.env);
    let commodity = symbol_short!("maize");
    let ev = evidence(&w.env);
    let zero = BytesN::from_array(&w.env, &[0; 32]);
    let cases: [(&Address, i128, &BytesN<32>, ReceiptError); 4] = [
        (&stranger, QUANTITY, &ev, ReceiptError::NotOperator),
        (&w.operator, 0, &ev, ReceiptError::InvalidQuantity),
        (&w.operator, -1, &ev, ReceiptError::InvalidQuantity),
        (&w.operator, QUANTITY, &zero, ReceiptError::InvalidEvidence),
    ];
    for (operator, quantity, hash, want) in cases {
        let got = w.registry.try_issue_lot(
            operator,
            &LOT,
            &w.depositor,
            &commodity,
            &quantity,
            &0,
            &0,
            hash,
        );
        assert_eq!(got, Err(Ok(want)));
    }
    issue(&w, LOT);
    let again = w.registry.try_issue_lot(
        &w.operator,
        &LOT,
        &w.depositor,
        &commodity,
        &QUANTITY,
        &0,
        &0,
        &ev,
    );
    assert_eq!(again, Err(Ok(ReceiptError::LotExists)));
}

#[test]
fn set_operator_requires_the_admin_and_removal_stops_issuance() {
    let w = world();
    let other = Address::generate(&w.env);
    w.registry.set_operator(&other, &true);
    assert_eq!(
        required_auth(&w, &w.admin),
        Some(Symbol::new(&w.env, "set_operator"))
    );
    assert!(w.registry.is_operator(&other));
    w.registry.set_operator(&other, &false);
    assert!(!w.registry.is_operator(&other));
    let got = w.registry.try_issue_lot(
        &other,
        &LOT,
        &w.depositor,
        &symbol_short!("maize"),
        &QUANTITY,
        &0,
        &0,
        &evidence(&w.env),
    );
    assert_eq!(got, Err(Ok(ReceiptError::NotOperator)));
}

#[test]
fn missing_lot_is_not_found_and_not_transferable() {
    let w = world();
    assert_eq!(
        w.registry.try_get_lot(&1),
        Err(Ok(ReceiptError::LotNotFound))
    );
    assert!(!w.registry.transferable(&1));
    let escrow = Address::generate(&w.env);
    assert_eq!(
        w.registry.try_pledge(&w.depositor, &1, &escrow),
        Err(Ok(ReceiptError::LotNotFound))
    );
}

#[test]
fn pledge_release_pledge_and_deliver() {
    let w = world();
    issue(&w, LOT);
    let escrow = Address::generate(&w.env);

    w.registry.pledge(&w.depositor, &LOT, &escrow);
    assert_eq!(
        required_auth(&w, &w.depositor),
        Some(Symbol::new(&w.env, "pledge"))
    );
    let lot = w.registry.get_lot(&LOT);
    assert_eq!(lot.status, LotStatus::Pledged);
    assert_eq!(lot.pledgee, Some(escrow.clone()));
    assert_eq!(lot.pledged_by, Some(w.depositor.clone()));
    assert!(!w.registry.transferable(&LOT));

    // A pledged lot cannot be pledged again, split or released.
    let other = Address::generate(&w.env);
    assert_eq!(
        w.registry.try_pledge(&w.depositor, &LOT, &other),
        Err(Ok(ReceiptError::WrongStatus))
    );
    assert_eq!(
        w.registry.try_split(&LOT, &8, &1),
        Err(Ok(ReceiptError::WrongStatus))
    );
    assert_eq!(
        w.registry.try_release(&w.operator, &LOT),
        Err(Ok(ReceiptError::WrongStatus))
    );

    w.registry.release_pledge(&LOT);
    assert_eq!(
        required_auth(&w, &escrow),
        Some(Symbol::new(&w.env, "release_pledge"))
    );
    let lot = w.registry.get_lot(&LOT);
    assert_eq!(lot.status, LotStatus::Stored);
    assert_eq!(lot.pledgee, None);
    assert_eq!(lot.pledged_by, None);
    assert_eq!(
        w.registry.try_release_pledge(&LOT),
        Err(Ok(ReceiptError::WrongStatus))
    );
    assert_eq!(
        w.registry.try_deliver(&w.operator, &LOT),
        Err(Ok(ReceiptError::WrongStatus))
    );

    w.registry.pledge(&w.depositor, &LOT, &escrow);
    let stranger = Address::generate(&w.env);
    assert_eq!(
        w.registry.try_deliver(&stranger, &LOT),
        Err(Ok(ReceiptError::NotOperator))
    );
    w.registry.deliver(&w.operator, &LOT);
    assert_eq!(
        required_auth(&w, &w.operator),
        Some(Symbol::new(&w.env, "deliver"))
    );
    assert_eq!(w.registry.get_lot(&LOT).status, LotStatus::Delivered);
    assert!(!w.registry.transferable(&LOT));
    assert_eq!(
        w.registry.try_release_pledge(&LOT),
        Err(Ok(ReceiptError::WrongStatus))
    );
}

#[test]
fn only_the_depositor_pledges_an_untokenized_lot() {
    let w = world();
    issue(&w, LOT);
    let stranger = Address::generate(&w.env);
    let escrow = Address::generate(&w.env);
    assert_eq!(
        w.registry.try_pledge(&stranger, &LOT, &escrow),
        Err(Ok(ReceiptError::NotOwner))
    );
}

#[test]
fn release_is_operator_only_and_terminal() {
    let w = world();
    issue(&w, LOT);
    let stranger = Address::generate(&w.env);
    assert_eq!(
        w.registry.try_release(&stranger, &LOT),
        Err(Ok(ReceiptError::NotOperator))
    );
    w.registry.release(&w.operator, &LOT);
    assert_eq!(
        required_auth(&w, &w.operator),
        Some(Symbol::new(&w.env, "release"))
    );
    assert_eq!(w.registry.get_lot(&LOT).status, LotStatus::Released);
    let escrow = Address::generate(&w.env);
    assert_eq!(
        w.registry.try_pledge(&w.depositor, &LOT, &escrow),
        Err(Ok(ReceiptError::WrongStatus))
    );
    assert_eq!(
        w.registry.try_release(&w.operator, &LOT),
        Err(Ok(ReceiptError::WrongStatus))
    );
}

#[test]
fn split_moves_quantity_into_a_child_lot() {
    let w = world();
    issue(&w, LOT);
    w.registry.split(&LOT, &8, &2_500);
    assert_eq!(
        required_auth(&w, &w.depositor),
        Some(Symbol::new(&w.env, "split"))
    );
    let parent = w.registry.get_lot(&LOT);
    let child = w.registry.get_lot(&8);
    assert_eq!(parent.quantity, 7_500);
    assert_eq!(child.quantity, 2_500);
    assert_eq!(child.parent, Some(LOT));
    assert_eq!(child.depositor, parent.depositor);
    assert_eq!(child.operator, parent.operator);
    assert_eq!(child.grade, parent.grade);
    assert_eq!(child.evidence_hash, parent.evidence_hash);
    assert_eq!(child.status, LotStatus::Stored);

    for bad in [0, -5, 7_500, 7_501] {
        assert_eq!(
            w.registry.try_split(&LOT, &9, &bad),
            Err(Ok(ReceiptError::InvalidQuantity)),
            "split of {bad}"
        );
    }
    assert_eq!(
        w.registry.try_split(&LOT, &8, &1),
        Err(Ok(ReceiptError::LotExists))
    );
}

#[test]
fn tokenize_mints_the_quantity_to_the_depositor() {
    let w = world();
    issue(&w, LOT);
    let receipt = deploy_token(&w, LOT);
    w.registry.tokenize(&LOT, &receipt.address);
    assert_eq!(
        required_auth(&w, &w.depositor),
        Some(Symbol::new(&w.env, "tokenize"))
    );
    assert_eq!(
        w.registry.get_lot(&LOT).token,
        Some(receipt.address.clone())
    );
    let sep41 = token::TokenClient::new(&w.env, &receipt.address);
    assert_eq!(sep41.balance(&w.depositor), QUANTITY);
    assert_eq!(receipt.total_supply(), QUANTITY);

    assert_eq!(
        w.registry.try_tokenize(&LOT, &receipt.address),
        Err(Ok(ReceiptError::AlreadyTokenized))
    );
    // Untokenized-only paths refuse a tokenized lot.
    assert_eq!(
        w.registry.try_release(&w.operator, &LOT),
        Err(Ok(ReceiptError::Tokenized))
    );
    assert_eq!(
        w.registry.try_split(&LOT, &8, &1),
        Err(Ok(ReceiptError::Tokenized))
    );
}

#[test]
fn tokenize_refuses_a_token_bound_elsewhere() {
    let w = world();
    issue(&w, LOT);
    issue(&w, 8);
    // Bound to another lot of this registry.
    let wrong_lot = deploy_token(&w, 8);
    assert_eq!(
        w.registry.try_tokenize(&LOT, &wrong_lot.address),
        Err(Ok(ReceiptError::TokenMismatch))
    );
    // Bound to another registry.
    let other_registry = w.env.register(ReceiptRegistryContract, (w.admin.clone(),));
    let foreign = w.env.register(
        ReceiptTokenContract,
        (
            other_registry,
            LOT,
            String::from_str(&w.env, "x"),
            String::from_str(&w.env, "X"),
        ),
    );
    assert_eq!(
        w.registry.try_tokenize(&LOT, &foreign),
        Err(Ok(ReceiptError::TokenMismatch))
    );
    // Once a lot's token is minted, the lot cannot be tokenized again.
    let own = deploy_token(&w, 8);
    w.registry.tokenize(&8, &own.address);
    assert_eq!(own.total_supply(), QUANTITY);
    assert_eq!(
        w.registry.try_tokenize(&8, &own.address),
        Err(Ok(ReceiptError::AlreadyTokenized))
    );
}

#[test]
fn tokenize_needs_a_stored_lot() {
    let w = world();
    issue(&w, LOT);
    let escrow = Address::generate(&w.env);
    w.registry.pledge(&w.depositor, &LOT, &escrow);
    let receipt = deploy_token(&w, LOT);
    assert_eq!(
        w.registry.try_tokenize(&LOT, &receipt.address),
        Err(Ok(ReceiptError::WrongStatus))
    );
}

#[test]
fn transfers_are_blocked_while_pledged() {
    let w = world();
    issue(&w, LOT);
    let receipt = deploy_token(&w, LOT);
    w.registry.tokenize(&LOT, &receipt.address);
    let sep41 = token::TokenClient::new(&w.env, &receipt.address);
    let buyer = Address::generate(&w.env);
    let escrow = Address::generate(&w.env);

    // Stored: tokens move freely. The buyer now holds the whole supply and
    // is the one who can pledge.
    sep41.transfer(&w.depositor, &buyer, &QUANTITY);
    assert_eq!(
        w.registry.try_pledge(&w.depositor, &LOT, &escrow),
        Err(Ok(ReceiptError::NotOwner))
    );
    w.registry.pledge(&buyer, &LOT, &escrow);
    assert_eq!(w.registry.get_lot(&LOT).pledged_by, Some(buyer.clone()));

    // Pledged: every holder-initiated movement is refused.
    let lender = Address::generate(&w.env);
    assert!(sep41.try_transfer(&buyer, &lender, &1).is_err());
    sep41.approve(&buyer, &lender, &10, &(w.env.ledger().sequence() + 100));
    assert!(sep41
        .try_transfer_from(&lender, &buyer, &lender, &1)
        .is_err());
    assert!(sep41.try_burn(&buyer, &1).is_err());
    assert!(sep41.try_burn_from(&lender, &buyer, &1).is_err());
    assert_eq!(sep41.balance(&buyer), QUANTITY);

    // Released from the pledge: movement resumes.
    w.registry.release_pledge(&LOT);
    sep41.transfer(&buyer, &lender, &1);
    assert_eq!(sep41.balance(&lender), 1);
}

#[test]
fn pledging_a_tokenized_lot_needs_the_whole_supply() {
    let w = world();
    issue(&w, LOT);
    let receipt = deploy_token(&w, LOT);
    w.registry.tokenize(&LOT, &receipt.address);
    let sep41 = token::TokenClient::new(&w.env, &receipt.address);
    let buyer = Address::generate(&w.env);
    let escrow = Address::generate(&w.env);
    sep41.transfer(&w.depositor, &buyer, &1);
    assert_eq!(
        w.registry.try_pledge(&w.depositor, &LOT, &escrow),
        Err(Ok(ReceiptError::NotOwner))
    );
    assert_eq!(
        w.registry.try_pledge(&buyer, &LOT, &escrow),
        Err(Ok(ReceiptError::NotOwner))
    );
    assert_eq!(
        w.registry.try_redeem(&w.depositor, &LOT),
        Err(Ok(ReceiptError::NotOwner))
    );
}

#[test]
fn delivering_a_tokenized_lot_retires_the_supply() {
    let w = world();
    issue(&w, LOT);
    let receipt = deploy_token(&w, LOT);
    w.registry.tokenize(&LOT, &receipt.address);
    let sep41 = token::TokenClient::new(&w.env, &receipt.address);
    let escrow = Address::generate(&w.env);
    w.registry.pledge(&w.depositor, &LOT, &escrow);
    w.registry.deliver(&w.operator, &LOT);
    assert_eq!(w.registry.get_lot(&LOT).status, LotStatus::Delivered);
    assert_eq!(sep41.balance(&w.depositor), 0);
    assert_eq!(receipt.total_supply(), 0);
    let anyone = Address::generate(&w.env);
    assert!(sep41.try_transfer(&w.depositor, &anyone, &0).is_err());
}

#[test]
fn redeem_burns_the_supply_and_releases_the_lot() {
    let w = world();
    issue(&w, LOT);
    // Redeem needs a tokenized lot.
    assert_eq!(
        w.registry.try_redeem(&w.depositor, &LOT),
        Err(Ok(ReceiptError::NotTokenized))
    );
    let receipt = deploy_token(&w, LOT);
    w.registry.tokenize(&LOT, &receipt.address);
    let sep41 = token::TokenClient::new(&w.env, &receipt.address);
    let buyer = Address::generate(&w.env);
    sep41.transfer(&w.depositor, &buyer, &QUANTITY);

    // Not while pledged.
    let escrow = Address::generate(&w.env);
    w.registry.pledge(&buyer, &LOT, &escrow);
    assert_eq!(
        w.registry.try_redeem(&buyer, &LOT),
        Err(Ok(ReceiptError::WrongStatus))
    );
    w.registry.release_pledge(&LOT);

    w.registry.redeem(&buyer, &LOT);
    assert_eq!(
        required_auth(&w, &buyer),
        Some(Symbol::new(&w.env, "redeem"))
    );
    let lot = w.registry.get_lot(&LOT);
    assert_eq!(lot.status, LotStatus::Released);
    assert_eq!(sep41.balance(&buyer), 0);
    assert_eq!(receipt.total_supply(), 0);
    assert_eq!(
        w.registry.try_redeem(&buyer, &LOT),
        Err(Ok(ReceiptError::WrongStatus))
    );
}

#[test]
fn redeem_after_a_holder_burn_releases_what_is_outstanding() {
    let w = world();
    issue(&w, LOT);
    let receipt = deploy_token(&w, LOT);
    w.registry.tokenize(&LOT, &receipt.address);
    let sep41 = token::TokenClient::new(&w.env, &receipt.address);
    sep41.burn(&w.depositor, &1_000);
    assert_eq!(receipt.total_supply(), QUANTITY - 1_000);
    w.registry.redeem(&w.depositor, &LOT);
    let released = w.env.events().all().filter_by_contract(&w.registry.address);
    assert_eq!(
        released,
        [LotReleased {
            lot_id: LOT,
            to: w.depositor.clone(),
            quantity: QUANTITY - 1_000,
            redeemed: true,
        }
        .to_xdr(&w.env, &w.registry.address)]
    );
}

#[test]
fn every_transition_publishes_its_event() {
    let w = world();
    let addr = w.registry.address.clone();
    let last = |w: &World| {
        w.env
            .events()
            .all()
            .filter_by_contract(&addr)
            .events()
            .last()
            .cloned()
    };
    issue(&w, LOT);
    assert_eq!(
        last(&w),
        Some(
            LotIssued {
                lot_id: LOT,
                operator: w.operator.clone(),
                depositor: w.depositor.clone(),
                commodity: symbol_short!("maize"),
                quantity: QUANTITY,
                grade: 2,
                intake_at: 1_767_225_600,
                evidence_hash: evidence(&w.env),
            }
            .to_xdr(&w.env, &addr)
        )
    );
    w.registry.split(&LOT, &8, &2_500);
    assert_eq!(
        last(&w),
        Some(
            LotSplit {
                lot_id: LOT,
                new_lot_id: 8,
                quantity: 2_500,
                remaining: 7_500,
            }
            .to_xdr(&w.env, &addr)
        )
    );
    let escrow = Address::generate(&w.env);
    w.registry.pledge(&w.depositor, &LOT, &escrow);
    assert_eq!(
        last(&w),
        Some(
            LotPledged {
                lot_id: LOT,
                pledgee: escrow.clone(),
                pledged_by: w.depositor.clone(),
                quantity: 7_500,
            }
            .to_xdr(&w.env, &addr)
        )
    );
    w.registry.release_pledge(&LOT);
    assert_eq!(
        last(&w),
        Some(
            LotUnpledged {
                lot_id: LOT,
                pledgee: escrow.clone(),
                owner: w.depositor.clone(),
            }
            .to_xdr(&w.env, &addr)
        )
    );
    w.registry.pledge(&w.depositor, &LOT, &escrow);
    w.registry.deliver(&w.operator, &LOT);
    assert_eq!(
        last(&w),
        Some(
            LotDelivered {
                lot_id: LOT,
                pledgee: escrow,
                quantity: 7_500,
            }
            .to_xdr(&w.env, &addr)
        )
    );
    w.registry.release(&w.operator, &8);
    assert_eq!(
        last(&w),
        Some(
            LotReleased {
                lot_id: 8,
                to: w.depositor.clone(),
                quantity: 2_500,
                redeemed: false,
            }
            .to_xdr(&w.env, &addr)
        )
    );
    issue(&w, 9);
    let receipt = deploy_token(&w, 9);
    w.registry.tokenize(&9, &receipt.address);
    assert_eq!(
        last(&w),
        Some(
            LotTokenized {
                lot_id: 9,
                token: receipt.address.clone(),
                holder: w.depositor.clone(),
                quantity: QUANTITY,
            }
            .to_xdr(&w.env, &addr)
        )
    );
    let op = Address::generate(&w.env);
    w.registry.set_operator(&op, &true);
    assert_eq!(
        last(&w),
        Some(
            OperatorSet {
                operator: op,
                enabled: true,
            }
            .to_xdr(&w.env, &addr)
        )
    );
}

#[test]
fn calls_without_auth_are_refused() {
    let env = Env::default();
    let admin = Address::generate(&env);
    let id = env.register(ReceiptRegistryContract, (admin,));
    let registry = ReceiptRegistryContractClient::new(&env, &id);
    let operator = Address::generate(&env);
    // No mocked auth: the admin has not signed.
    assert!(registry.try_set_operator(&operator, &true).is_err());
}
