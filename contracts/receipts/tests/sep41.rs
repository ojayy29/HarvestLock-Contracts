//! #408 — the receipt token through the SEP-41 interface alone.
//!
//! Every call goes through `soroban_sdk::token::TokenClient`, the client
//! generated from the SEP-41 `TokenInterface` trait, so a missing function or
//! a changed signature fails here as it would for a wallet or a DEX. The
//! behavior checked is SEP-41's: balances, allowances with expiry, `transfer`
//! to a muxed address, burns, and the events each call publishes.

use harvestlock_receipt_token::{ReceiptTokenContract, ReceiptTokenContractClient};
use harvestlock_receipts::{ReceiptRegistryContract, ReceiptRegistryContractClient};
use soroban_sdk::testutils::{Address as _, Events as _, Ledger as _, MuxedAddress as _};
use soroban_sdk::{
    symbol_short, token::TokenClient, Address, BytesN, Env, Event, MuxedAddress, String,
};

const QUANTITY: i128 = 10_000;

struct World<'a> {
    env: Env,
    token: TokenClient<'a>,
    receipt: ReceiptTokenContractClient<'a>,
    holder: Address,
}

fn world() -> World<'static> {
    let env = Env::default();
    env.mock_all_auths();
    let admin = Address::generate(&env);
    let id = env.register(ReceiptRegistryContract, (admin,));
    let registry = ReceiptRegistryContractClient::new(&env, &id);
    let operator = Address::generate(&env);
    let holder = Address::generate(&env);
    registry.set_operator(&operator, &true);
    registry.issue_lot(
        &operator,
        &1,
        &holder,
        &symbol_short!("maize"),
        &QUANTITY,
        &0,
        &0,
        &BytesN::from_array(&env, &[1; 32]),
    );
    let token_id = env.register(
        ReceiptTokenContract,
        (
            id.clone(),
            1u64,
            String::from_str(&env, "Maize lot 1"),
            String::from_str(&env, "RCPT1"),
        ),
    );
    registry.tokenize(&1, &token_id);
    World {
        token: TokenClient::new(&env, &token_id),
        receipt: ReceiptTokenContractClient::new(&env, &token_id),
        env,
        holder,
    }
}

#[test]
fn metadata() {
    let w = world();
    assert_eq!(w.token.decimals(), 0);
    assert_eq!(w.token.name(), String::from_str(&w.env, "Maize lot 1"));
    assert_eq!(w.token.symbol(), String::from_str(&w.env, "RCPT1"));
    assert_eq!(w.token.balance(&w.holder), QUANTITY);
    assert_eq!(w.token.balance(&Address::generate(&w.env)), 0);
}

#[test]
fn transfer_moves_balance_and_publishes_transfer() {
    let w = world();
    let to = Address::generate(&w.env);
    w.token.transfer(&w.holder, &to, &400);
    assert_eq!(w.token.balance(&w.holder), QUANTITY - 400);
    assert_eq!(w.token.balance(&to), 400);
    let events = w.env.events().all().filter_by_contract(&w.token.address);
    assert_eq!(
        events,
        [harvestlock_receipt_token::Transfer {
            from: w.holder.clone(),
            to: to.clone(),
            amount: 400,
        }
        .to_xdr(&w.env, &w.token.address)]
    );
}

#[test]
fn transfer_to_a_muxed_address_credits_the_account_and_names_the_id() {
    let w = world();
    let muxed = MuxedAddress::generate(&w.env);
    let to = muxed.address();
    let id = muxed.id().unwrap();
    w.token.transfer(&w.holder, &muxed, &5);
    assert_eq!(w.token.balance(&to), 5);
    let events = w.env.events().all().filter_by_contract(&w.token.address);
    assert_eq!(
        events,
        [harvestlock_receipt_token::TransferMuxed {
            from: w.holder.clone(),
            to,
            amount: 5,
            to_muxed_id: id,
        }
        .to_xdr(&w.env, &w.token.address)]
    );
}

#[test]
fn transfer_refuses_overdraft_and_negative_amounts() {
    let w = world();
    let to = Address::generate(&w.env);
    assert!(w
        .token
        .try_transfer(&w.holder, &to, &(QUANTITY + 1))
        .is_err());
    assert!(w.token.try_transfer(&w.holder, &to, &-1).is_err());
    assert_eq!(w.token.balance(&w.holder), QUANTITY);
}

#[test]
fn approve_allowance_and_transfer_from() {
    let w = world();
    let spender = Address::generate(&w.env);
    let to = Address::generate(&w.env);
    let until = w.env.ledger().sequence() + 1_000;
    w.token.approve(&w.holder, &spender, &300, &until);
    assert_eq!(w.token.allowance(&w.holder, &spender), 300);
    w.token.transfer_from(&spender, &w.holder, &to, &200);
    assert_eq!(w.token.allowance(&w.holder, &spender), 100);
    assert_eq!(w.token.balance(&to), 200);
    assert!(w
        .token
        .try_transfer_from(&spender, &w.holder, &to, &101)
        .is_err());
    // Re-approving replaces the allowance; zero revokes it.
    w.token.approve(&w.holder, &spender, &0, &0);
    assert_eq!(w.token.allowance(&w.holder, &spender), 0);
}

#[test]
fn allowance_lapses_after_its_ledger() {
    let w = world();
    let spender = Address::generate(&w.env);
    let until = w.env.ledger().sequence() + 10;
    w.token.approve(&w.holder, &spender, &300, &until);
    w.env.ledger().set_sequence_number(until + 1);
    assert_eq!(w.token.allowance(&w.holder, &spender), 0);
    let to = Address::generate(&w.env);
    assert!(w
        .token
        .try_transfer_from(&spender, &w.holder, &to, &1)
        .is_err());
}

#[test]
fn approve_with_a_past_expiry_is_refused() {
    let w = world();
    w.env.ledger().set_sequence_number(500);
    let spender = Address::generate(&w.env);
    assert!(w.token.try_approve(&w.holder, &spender, &1, &499).is_err());
}

#[test]
fn burn_and_burn_from_reduce_balance_and_supply() {
    let w = world();
    w.token.burn(&w.holder, &100);
    assert_eq!(w.token.balance(&w.holder), QUANTITY - 100);
    assert_eq!(w.receipt.total_supply(), QUANTITY - 100);
    let spender = Address::generate(&w.env);
    let until = w.env.ledger().sequence() + 100;
    w.token.approve(&w.holder, &spender, &50, &until);
    w.token.burn_from(&spender, &w.holder, &50);
    assert_eq!(w.token.balance(&w.holder), QUANTITY - 150);
    assert_eq!(w.token.allowance(&w.holder, &spender), 0);
    assert_eq!(w.receipt.total_supply(), QUANTITY - 150);
    assert!(w.token.try_burn(&w.holder, &(QUANTITY)).is_err());
}

#[test]
fn only_the_registry_mints_or_retires() {
    let env = Env::default();
    let registry = Address::generate(&env);
    let id = env.register(
        ReceiptTokenContract,
        (
            registry.clone(),
            1u64,
            String::from_str(&env, "x"),
            String::from_str(&env, "X"),
        ),
    );
    let receipt = ReceiptTokenContractClient::new(&env, &id);
    let anyone = Address::generate(&env);
    // No mocked auth: the registry has not authorized either call.
    assert!(receipt.try_mint(&anyone, &1).is_err());
    assert!(receipt.try_retire(&anyone, &0).is_err());
    assert_eq!(receipt.registry(), registry);
    assert_eq!(receipt.lot_id(), 1);
    assert_eq!(receipt.total_supply(), 0);
}

#[test]
fn a_lot_is_minted_once() {
    let w = world();
    // The registry already minted at tokenize; a second mint is refused even
    // with the registry's authorization.
    assert!(w.receipt.try_mint(&w.holder, &1).is_err());
}
