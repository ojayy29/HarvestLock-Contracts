//! HarvestLock receipt token — one warehouse lot as a SEP-41 balance (#408).
//!
//! PRD roadmap Phase 4, "tokenized receipts as tradable RWA". Each token
//! contract stands for exactly one lot in the receipt registry
//! (`contracts/receipts`): one unit of balance is one unit of the lot's
//! quantity, so `decimals` is 0. Holding the whole supply is what lets a
//! holder pledge the lot to an escrow or redeem it for the grain.
//!
//! ## Who controls supply
//!
//! Only the registry the token was deployed for mints and retires. It mints
//! the lot's quantity once, to the depositor, when the lot is tokenized, and
//! retires the whole supply when the lot is redeemed or delivered under a
//! pledge. Both calls `require_auth` the registry, which the host satisfies
//! when the registry is the invoker; nobody else can satisfy it.
//!
//! ## Transfers are locked while the lot is pledged
//!
//! Every movement a holder starts (`transfer`, `transfer_from`, `burn`,
//! `burn_from`) first asks the registry whether the lot is transferable,
//! which is true only while it is `Stored`. A pledged lot is collateral: the
//! tokens must not leave the pledger, or the escrow would hold a pledge on
//! grain someone else can redeem. A delivered or released lot has no grain
//! behind it, so its tokens cannot move either. The registry never calls
//! back into this check while it is itself being called by the token, so the
//! check is never re-entrant.
//!
//! `burn` stays part of the interface because SEP-41 requires it, but burning
//! outside redemption gives up that share of the lot: redemption needs the
//! whole outstanding supply, and the registry releases the grain against what
//! is outstanding, not against what was minted.
//!
//! ## What this token does not prove
//!
//! The same as the registry: that the grain is in the warehouse, in the
//! quantity and grade recorded, rests on the operator's attestation. See
//! `docs/receipt-tokens.md`, including the note on receipt tokens and
//! securities regulation.

#![no_std]

use soroban_sdk::{
    contract, contractclient, contracterror, contractevent, contractimpl, contracttype,
    panic_with_error, token::TokenInterface, Address, Env, MuxedAddress, String,
};

#[contracttype]
#[derive(Clone)]
pub enum DataKey {
    /// `Address` — the registry this token belongs to.
    Registry,
    /// `u64` — the lot this token represents.
    LotId,
    /// `String` — SEP-41 name.
    Name,
    /// `String` — SEP-41 symbol.
    Symbol,
    /// `i128` — outstanding supply.
    Supply,
    /// `i128` — a holder's balance (persistent).
    Balance(Address),
    /// `Allowance` — a spender's allowance from a holder (temporary).
    Allowance(Address, Address),
}

/// An allowance and the ledger it lapses after.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Allowance {
    pub amount: i128,
    pub live_until_ledger: u32,
}

#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq, PartialOrd, Ord)]
#[repr(u32)]
pub enum TokenError {
    /// A negative amount.
    NegativeAmount = 1,
    /// The holder's balance is below the amount.
    InsufficientBalance = 2,
    /// The spender's allowance is below the amount.
    InsufficientAllowance = 3,
    /// `approve` with a non-zero amount and a `live_until_ledger` already
    /// past.
    InvalidExpiration = 4,
    /// The lot is pledged, delivered or released, so its tokens cannot move.
    LotLocked = 5,
    /// `mint` on a token that already has supply: a lot is minted once.
    AlreadyMinted = 6,
    /// A balance or supply would overflow `i128`.
    Overflow = 7,
}

/// SEP-41 `transfer` event.
#[contractevent(data_format = "single-value")]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Transfer {
    #[topic]
    pub from: Address,
    #[topic]
    pub to: Address,
    pub amount: i128,
}

/// SEP-41 `transfer` event for a transfer to a muxed address: the data is a
/// map carrying the amount and the destination's multiplexing id.
#[contractevent(topics = ["transfer"])]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TransferMuxed {
    #[topic]
    pub from: Address,
    #[topic]
    pub to: Address,
    pub amount: i128,
    pub to_muxed_id: u64,
}

/// SEP-41 `approve` event.
#[contractevent(data_format = "vec")]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Approve {
    #[topic]
    pub from: Address,
    #[topic]
    pub spender: Address,
    pub amount: i128,
    pub live_until_ledger: u32,
}

/// SEP-41 `mint` event: the lot's quantity, once, to the depositor.
#[contractevent(data_format = "single-value")]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Mint {
    #[topic]
    pub to: Address,
    pub amount: i128,
}

/// SEP-41 `burn` event, for holder burns and for the registry retiring the
/// supply on redemption or delivery.
#[contractevent(data_format = "single-value")]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Burn {
    #[topic]
    pub from: Address,
    pub amount: i128,
}

/// The one registry entry point this token calls.
#[allow(dead_code)]
#[contractclient(name = "RegistryClient")]
trait Registry {
    fn transferable(env: Env, lot_id: u64) -> bool;
}

#[contract]
pub struct ReceiptTokenContract;

#[contractimpl]
impl ReceiptTokenContract {
    /// Bind the token to `registry`'s lot `lot_id`. Supply starts at zero; the
    /// registry mints when it tokenizes the lot.
    ///
    /// Auth: none — the deployer chooses the arguments, and the registry
    /// refuses to tokenize a lot with a token bound to another registry or lot.
    pub fn __constructor(env: Env, registry: Address, lot_id: u64, name: String, symbol: String) {
        let s = env.storage().instance();
        s.set(&DataKey::Registry, &registry);
        s.set(&DataKey::LotId, &lot_id);
        s.set(&DataKey::Name, &name);
        s.set(&DataKey::Symbol, &symbol);
        s.set(&DataKey::Supply, &0i128);
    }

    /// The registry this token belongs to. No auth required — read-only view.
    pub fn registry(env: Env) -> Address {
        registry(&env)
    }

    /// The lot this token represents. No auth required — read-only view.
    pub fn lot_id(env: Env) -> u64 {
        env.storage().instance().get(&DataKey::LotId).unwrap()
    }

    /// Outstanding supply. No auth required — read-only view.
    pub fn total_supply(env: Env) -> i128 {
        supply(&env)
    }

    /// Mint the lot's quantity to `to`. Only once, when the lot is tokenized.
    ///
    /// Auth: the registry.
    pub fn mint(env: Env, to: Address, amount: i128) {
        registry(&env).require_auth();
        check_amount(&env, amount);
        if supply(&env) != 0 {
            panic_with_error!(&env, TokenError::AlreadyMinted);
        }
        add_balance(&env, &to, amount);
        set_supply(&env, amount);
        Mint { to, amount }.publish(&env);
    }

    /// Burn `amount` from `from` whatever the lot's status: the registry
    /// retiring the supply when the lot is redeemed or delivered.
    ///
    /// Auth: the registry.
    pub fn retire(env: Env, from: Address, amount: i128) {
        registry(&env).require_auth();
        check_amount(&env, amount);
        spend_balance(&env, &from, amount);
        set_supply(&env, supply(&env) - amount);
        Burn { from, amount }.publish(&env);
    }
}

#[contractimpl]
impl TokenInterface for ReceiptTokenContract {
    /// No auth required — read-only view.
    fn allowance(env: Env, from: Address, spender: Address) -> i128 {
        read_allowance(&env, &from, &spender).amount
    }

    /// Auth: `from`.
    fn approve(env: Env, from: Address, spender: Address, amount: i128, live_until_ledger: u32) {
        from.require_auth();
        check_amount(&env, amount);
        let ledger = env.ledger().sequence();
        if amount > 0 && live_until_ledger < ledger {
            panic_with_error!(&env, TokenError::InvalidExpiration);
        }
        let key = DataKey::Allowance(from.clone(), spender.clone());
        let temp = env.storage().temporary();
        temp.set(
            &key,
            &Allowance {
                amount,
                live_until_ledger,
            },
        );
        if amount > 0 {
            let live_for = live_until_ledger - ledger;
            temp.extend_ttl(&key, live_for, live_for);
        }
        Approve {
            from,
            spender,
            amount,
            live_until_ledger,
        }
        .publish(&env);
    }

    /// No auth required — read-only view.
    fn balance(env: Env, id: Address) -> i128 {
        balance(&env, &id)
    }

    /// Auth: `from`. Refused while the lot is not `Stored`.
    fn transfer(env: Env, from: Address, to: MuxedAddress, amount: i128) {
        from.require_auth();
        let to_address = to.address();
        move_balance(&env, &from, &to_address, amount);
        match to.id() {
            None => Transfer {
                from,
                to: to_address,
                amount,
            }
            .publish(&env),
            Some(to_muxed_id) => TransferMuxed {
                from,
                to: to_address,
                amount,
                to_muxed_id,
            }
            .publish(&env),
        }
    }

    /// Auth: `spender`, against `from`'s allowance. Refused while the lot is
    /// not `Stored`.
    fn transfer_from(env: Env, spender: Address, from: Address, to: Address, amount: i128) {
        spender.require_auth();
        check_amount(&env, amount);
        spend_allowance(&env, &from, &spender, amount);
        move_balance(&env, &from, &to, amount);
        Transfer { from, to, amount }.publish(&env);
    }

    /// Auth: `from`. Refused while the lot is not `Stored`.
    fn burn(env: Env, from: Address, amount: i128) {
        from.require_auth();
        burn_balance(&env, &from, amount);
    }

    /// Auth: `spender`, against `from`'s allowance. Refused while the lot is
    /// not `Stored`.
    fn burn_from(env: Env, spender: Address, from: Address, amount: i128) {
        spender.require_auth();
        check_amount(&env, amount);
        spend_allowance(&env, &from, &spender, amount);
        burn_balance(&env, &from, amount);
    }

    /// One unit is one unit of the lot's quantity. No auth required.
    fn decimals(_env: Env) -> u32 {
        0
    }

    /// No auth required — read-only view.
    fn name(env: Env) -> String {
        env.storage().instance().get(&DataKey::Name).unwrap()
    }

    /// No auth required — read-only view.
    fn symbol(env: Env) -> String {
        env.storage().instance().get(&DataKey::Symbol).unwrap()
    }
}

fn registry(env: &Env) -> Address {
    env.storage().instance().get(&DataKey::Registry).unwrap()
}

fn supply(env: &Env) -> i128 {
    env.storage().instance().get(&DataKey::Supply).unwrap_or(0)
}

fn set_supply(env: &Env, amount: i128) {
    env.storage().instance().set(&DataKey::Supply, &amount);
}

fn check_amount(env: &Env, amount: i128) {
    if amount < 0 {
        panic_with_error!(env, TokenError::NegativeAmount);
    }
}

/// Refuse a holder-initiated movement unless the registry says the lot is
/// `Stored`.
fn require_transferable(env: &Env) {
    let lot_id: u64 = env.storage().instance().get(&DataKey::LotId).unwrap();
    if !RegistryClient::new(env, &registry(env)).transferable(&lot_id) {
        panic_with_error!(env, TokenError::LotLocked);
    }
}

fn balance(env: &Env, id: &Address) -> i128 {
    env.storage()
        .persistent()
        .get(&DataKey::Balance(id.clone()))
        .unwrap_or(0)
}

fn write_balance(env: &Env, id: &Address, amount: i128) {
    let key = DataKey::Balance(id.clone());
    let storage = env.storage().persistent();
    storage.set(&key, &amount);
    let max_ttl = env.storage().max_ttl();
    storage.extend_ttl(&key, max_ttl / 2, max_ttl);
}

fn add_balance(env: &Env, id: &Address, amount: i128) {
    let Some(total) = balance(env, id).checked_add(amount) else {
        panic_with_error!(env, TokenError::Overflow);
    };
    write_balance(env, id, total);
}

fn spend_balance(env: &Env, id: &Address, amount: i128) {
    let have = balance(env, id);
    if have < amount {
        panic_with_error!(env, TokenError::InsufficientBalance);
    }
    write_balance(env, id, have - amount);
}

fn move_balance(env: &Env, from: &Address, to: &Address, amount: i128) {
    check_amount(env, amount);
    require_transferable(env);
    spend_balance(env, from, amount);
    add_balance(env, to, amount);
}

fn burn_balance(env: &Env, from: &Address, amount: i128) {
    check_amount(env, amount);
    require_transferable(env);
    spend_balance(env, from, amount);
    set_supply(env, supply(env) - amount);
    Burn {
        from: from.clone(),
        amount,
    }
    .publish(env);
}

fn read_allowance(env: &Env, from: &Address, spender: &Address) -> Allowance {
    let key = DataKey::Allowance(from.clone(), spender.clone());
    match env.storage().temporary().get::<_, Allowance>(&key) {
        Some(a) if a.live_until_ledger >= env.ledger().sequence() => a,
        _ => Allowance {
            amount: 0,
            live_until_ledger: 0,
        },
    }
}

fn spend_allowance(env: &Env, from: &Address, spender: &Address, amount: i128) {
    let a = read_allowance(env, from, spender);
    if a.amount < amount {
        panic_with_error!(env, TokenError::InsufficientAllowance);
    }
    if amount > 0 {
        env.storage().temporary().set(
            &DataKey::Allowance(from.clone(), spender.clone()),
            &Allowance {
                amount: a.amount - amount,
                live_until_ledger: a.live_until_ledger,
            },
        );
    }
}
