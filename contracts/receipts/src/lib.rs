//! HarvestLock warehouse receipt registry — the on-chain object for a lot of
//! stored grain.
//!
//! A lot is issued by a registered warehouse operator when grain is taken in:
//! who deposited it, the commodity, quantity, grade, intake time and a hash of
//! the intake evidence. From then on the registry records what happens to it:
//!
//! ```text
//!   issue_lot ──► Stored ──pledge──► Pledged ──deliver──► Delivered
//!                  │  ▲                 │
//!                  │  └──release_pledge─┘
//!                  ├──split──► (Stored, smaller) + a new Stored lot
//!                  ├──release (operator, untokenized) ──► Released
//!                  └──redeem (holder, tokenized) ─────► Released
//! ```
//!
//! `Delivered` and `Released` are terminal. Every transition publishes one
//! event (`docs/receipts-events.md`), so an indexer can rebuild every lot
//! from the event stream alone.
//!
//! ## Tokenized lots (#408)
//!
//! A lot can be bound once to a receipt token (`contracts/receipt-token`),
//! which mints the lot's quantity to the depositor as a SEP-41 balance. From
//! then on ownership is the token balance: whoever holds the whole
//! outstanding supply may pledge or redeem the lot, and the token refuses
//! transfers unless the lot is `Stored` ([`ReceiptRegistryContract::transferable`]).
//! Delivery under a pledge and redemption retire the outstanding supply.
//!
//! ## What the registry does not prove
//!
//! Physical truth still rests on the operator. The registry proves who
//! attested to what and when, and that a lot cannot be pledged twice or
//! redeemed while pledged. It cannot prove the grain exists, weighs what was
//! recorded, or is of the recorded grade.

#![no_std]

use soroban_sdk::{
    contract, contractclient, contracterror, contractevent, contractimpl, contracttype, Address,
    BytesN, Env, Symbol,
};

/// Where a lot is in its life.
#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LotStatus {
    /// In the warehouse and free: it can be pledged, split, transferred (as
    /// tokens) or released.
    Stored,
    /// Collateral for `Lot::pledgee`. Nothing moves until the pledge is
    /// released or the lot is delivered.
    Pledged,
    /// Handed over under the pledge. Terminal.
    Delivered,
    /// Taken out of the warehouse by its owner. Terminal.
    Released,
}

/// One lot of stored grain.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Lot {
    /// The warehouse operator that issued the lot and attests to it.
    pub operator: Address,
    /// Who deposited the grain. For an untokenized lot this is the owner.
    pub depositor: Address,
    pub commodity: Symbol,
    /// Quantity in the commodity's base unit (for example kilograms).
    pub quantity: i128,
    /// Index into the operator's grade schedule.
    pub grade: u32,
    /// Unix seconds when the grain was taken in.
    pub intake_at: u64,
    /// Hash of the intake evidence (weighbridge ticket, grading sheet).
    pub evidence_hash: BytesN<32>,
    pub status: LotStatus,
    /// The escrow (or other party) the lot is pledged to, while `Pledged`.
    pub pledgee: Option<Address>,
    /// Who pledged the lot, while `Pledged`: the depositor, or for a
    /// tokenized lot the holder of the whole supply.
    pub pledged_by: Option<Address>,
    /// The receipt token, once the lot is tokenized.
    pub token: Option<Address>,
    /// The lot this one was split from, if any.
    pub parent: Option<u64>,
}

#[contracttype]
#[derive(Clone)]
pub enum DataKey {
    /// `Address` — may register and remove operators.
    Admin,
    /// `bool` — a registered warehouse operator.
    Operator(Address),
    /// `Lot` (persistent).
    Lot(u64),
}

#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq, PartialOrd, Ord)]
#[repr(u32)]
pub enum ReceiptError {
    /// The caller is not a registered operator, or not the lot's operator.
    NotOperator = 1,
    /// A lot with this id already exists.
    LotExists = 2,
    /// No lot with this id.
    LotNotFound = 3,
    /// A quantity that is zero or negative, or a split that would leave
    /// nothing behind.
    InvalidQuantity = 4,
    /// An all-zero evidence hash: the lot would carry no evidence at all.
    InvalidEvidence = 5,
    /// The lot's status does not allow this call.
    WrongStatus = 6,
    /// The caller does not own the lot (the depositor of an untokenized lot,
    /// or the holder of the whole supply of a tokenized one).
    NotOwner = 7,
    /// The lot is already bound to a receipt token.
    AlreadyTokenized = 8,
    /// The token is bound to another registry or lot, or already has supply.
    TokenMismatch = 9,
    /// The call needs an untokenized lot (`release`, `split`) or a tokenized
    /// one (`redeem`).
    Tokenized = 10,
    /// `redeem` on a lot that is not tokenized.
    NotTokenized = 11,
}

/// A lot was issued at intake.
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LotIssued {
    #[topic]
    pub lot_id: u64,
    #[topic]
    pub operator: Address,
    pub depositor: Address,
    pub commodity: Symbol,
    pub quantity: i128,
    pub grade: u32,
    pub intake_at: u64,
    pub evidence_hash: BytesN<32>,
}

/// A lot became collateral for `pledgee`.
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LotPledged {
    #[topic]
    pub lot_id: u64,
    #[topic]
    pub pledgee: Address,
    pub pledged_by: Address,
    pub quantity: i128,
}

/// `pledgee` released its pledge; the lot is `Stored` again and `owner`'s,
/// the party that pledged it.
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LotUnpledged {
    #[topic]
    pub lot_id: u64,
    #[topic]
    pub pledgee: Address,
    pub owner: Address,
}

/// A pledged lot was handed over under its pledge. Terminal.
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LotDelivered {
    #[topic]
    pub lot_id: u64,
    #[topic]
    pub pledgee: Address,
    pub quantity: i128,
}

/// A lot left the warehouse to its owner. `redeemed` is true when it was a
/// tokenized lot redeemed by the holder of its supply. Terminal.
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LotReleased {
    #[topic]
    pub lot_id: u64,
    pub to: Address,
    pub quantity: i128,
    pub redeemed: bool,
}

/// `quantity` was split off `lot_id` into the new lot `new_lot_id`, leaving
/// `remaining`. The new lot copies every other attribute.
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LotSplit {
    #[topic]
    pub lot_id: u64,
    #[topic]
    pub new_lot_id: u64,
    pub quantity: i128,
    pub remaining: i128,
}

/// A lot was bound to its receipt token and its quantity minted to `holder`.
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LotTokenized {
    #[topic]
    pub lot_id: u64,
    #[topic]
    pub token: Address,
    pub holder: Address,
    pub quantity: i128,
}

/// An operator was registered (`enabled`) or removed.
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OperatorSet {
    #[topic]
    pub operator: Address,
    pub enabled: bool,
}

/// The receipt-token entry points the registry calls. Restated rather than
/// imported, for the reason the factory restates the escrow's types: linking
/// the token crate into this cdylib would export its entry points too.
#[allow(dead_code)]
#[contractclient(name = "ReceiptTokenClient")]
trait ReceiptToken {
    fn registry(env: Env) -> Address;
    fn lot_id(env: Env) -> u64;
    fn total_supply(env: Env) -> i128;
    fn balance(env: Env, id: Address) -> i128;
    fn mint(env: Env, to: Address, amount: i128);
    fn retire(env: Env, from: Address, amount: i128);
}

#[contract]
pub struct ReceiptRegistryContract;

#[contractimpl]
impl ReceiptRegistryContract {
    /// Auth: none — the deployer names the admin.
    pub fn __constructor(env: Env, admin: Address) {
        env.storage().instance().set(&DataKey::Admin, &admin);
    }

    /// Register (`enabled = true`) or remove a warehouse operator. Removing
    /// one stops new issuance; its existing lots keep it as their operator.
    ///
    /// Auth: the admin.
    pub fn set_operator(env: Env, operator: Address, enabled: bool) {
        let admin: Address = env.storage().instance().get(&DataKey::Admin).unwrap();
        admin.require_auth();
        let key = DataKey::Operator(operator.clone());
        if enabled {
            env.storage().persistent().set(&key, &true);
            extend(&env, &key);
        } else {
            env.storage().persistent().remove(&key);
        }
        OperatorSet { operator, enabled }.publish(&env);
    }

    /// Whether `operator` may issue lots. No auth required — read-only view.
    pub fn is_operator(env: Env, operator: Address) -> bool {
        env.storage().persistent().has(&DataKey::Operator(operator))
    }

    /// Issue lot `lot_id` at intake, `Stored`, owned by `depositor`.
    ///
    /// Auth: `operator`, which must be registered.
    #[allow(clippy::too_many_arguments)]
    pub fn issue_lot(
        env: Env,
        operator: Address,
        lot_id: u64,
        depositor: Address,
        commodity: Symbol,
        quantity: i128,
        grade: u32,
        intake_at: u64,
        evidence_hash: BytesN<32>,
    ) -> Result<(), ReceiptError> {
        operator.require_auth();
        if !Self::is_operator(env.clone(), operator.clone()) {
            return Err(ReceiptError::NotOperator);
        }
        if quantity <= 0 {
            return Err(ReceiptError::InvalidQuantity);
        }
        if evidence_hash.to_array() == [0u8; 32] {
            return Err(ReceiptError::InvalidEvidence);
        }
        if env.storage().persistent().has(&DataKey::Lot(lot_id)) {
            return Err(ReceiptError::LotExists);
        }
        let lot = Lot {
            operator: operator.clone(),
            depositor: depositor.clone(),
            commodity: commodity.clone(),
            quantity,
            grade,
            intake_at,
            evidence_hash: evidence_hash.clone(),
            status: LotStatus::Stored,
            pledgee: None,
            pledged_by: None,
            token: None,
            parent: None,
        };
        save(&env, lot_id, &lot);
        LotIssued {
            lot_id,
            operator,
            depositor,
            commodity,
            quantity,
            grade,
            intake_at,
            evidence_hash,
        }
        .publish(&env);
        Ok(())
    }

    /// The lot. No auth required — read-only view.
    pub fn get_lot(env: Env, lot_id: u64) -> Result<Lot, ReceiptError> {
        load(&env, lot_id)
    }

    /// Whether the lot's receipt tokens may move: only while it is `Stored`.
    /// The receipt token asks this before every holder-initiated movement.
    /// A missing lot is not transferable. No auth required — read-only view.
    pub fn transferable(env: Env, lot_id: u64) -> bool {
        matches!(load(&env, lot_id), Ok(lot) if lot.status == LotStatus::Stored)
    }

    /// Bind lot `lot_id` to `token` and mint the lot's quantity to the
    /// depositor. The token must be bound to this registry and this lot and
    /// have no supply yet. Once only.
    ///
    /// Auth: the depositor.
    pub fn tokenize(env: Env, lot_id: u64, token: Address) -> Result<(), ReceiptError> {
        let mut lot = load(&env, lot_id)?;
        lot.depositor.require_auth();
        if lot.status != LotStatus::Stored {
            return Err(ReceiptError::WrongStatus);
        }
        if lot.token.is_some() {
            return Err(ReceiptError::AlreadyTokenized);
        }
        let client = ReceiptTokenClient::new(&env, &token);
        if client.registry() != env.current_contract_address()
            || client.lot_id() != lot_id
            || client.total_supply() != 0
        {
            return Err(ReceiptError::TokenMismatch);
        }
        // Effects before the mint, as everywhere else in this repo.
        lot.token = Some(token.clone());
        save(&env, lot_id, &lot);
        client.mint(&lot.depositor, &lot.quantity);
        LotTokenized {
            lot_id,
            token,
            holder: lot.depositor,
            quantity: lot.quantity,
        }
        .publish(&env);
        Ok(())
    }

    /// Pledge a `Stored` lot to `pledgee`, typically an escrow.
    ///
    /// Auth: `owner` — the depositor of an untokenized lot, or the holder of
    /// the whole outstanding supply of a tokenized one.
    pub fn pledge(
        env: Env,
        owner: Address,
        lot_id: u64,
        pledgee: Address,
    ) -> Result<(), ReceiptError> {
        owner.require_auth();
        let mut lot = load(&env, lot_id)?;
        if lot.status != LotStatus::Stored {
            return Err(ReceiptError::WrongStatus);
        }
        let quantity = owned_quantity(&env, &lot, &owner)?;
        lot.status = LotStatus::Pledged;
        lot.pledgee = Some(pledgee.clone());
        lot.pledged_by = Some(owner.clone());
        save(&env, lot_id, &lot);
        LotPledged {
            lot_id,
            pledgee,
            pledged_by: owner,
            quantity,
        }
        .publish(&env);
        Ok(())
    }

    /// End the pledge: the lot is `Stored` again and its owner's.
    ///
    /// Auth: the pledgee.
    pub fn release_pledge(env: Env, lot_id: u64) -> Result<(), ReceiptError> {
        let mut lot = load(&env, lot_id)?;
        if lot.status != LotStatus::Pledged {
            return Err(ReceiptError::WrongStatus);
        }
        let pledgee = lot.pledgee.clone().unwrap();
        pledgee.require_auth();
        let owner = lot.pledged_by.clone().unwrap();
        lot.status = LotStatus::Stored;
        lot.pledgee = None;
        lot.pledged_by = None;
        save(&env, lot_id, &lot);
        LotUnpledged {
            lot_id,
            pledgee,
            owner,
        }
        .publish(&env);
        Ok(())
    }

    /// Record that a pledged lot was handed over under its pledge. A
    /// tokenized lot's outstanding supply is retired from the pledger.
    ///
    /// Auth: the lot's operator, attesting to the handover.
    pub fn deliver(env: Env, operator: Address, lot_id: u64) -> Result<(), ReceiptError> {
        operator.require_auth();
        let mut lot = load(&env, lot_id)?;
        if lot.operator != operator {
            return Err(ReceiptError::NotOperator);
        }
        if lot.status != LotStatus::Pledged {
            return Err(ReceiptError::WrongStatus);
        }
        let pledgee = lot.pledgee.clone().unwrap();
        let pledger = lot.pledged_by.clone().unwrap();
        let mut quantity = lot.quantity;
        lot.status = LotStatus::Delivered;
        save(&env, lot_id, &lot);
        if let Some(token) = &lot.token {
            let client = ReceiptTokenClient::new(&env, token);
            quantity = client.total_supply();
            client.retire(&pledger, &quantity);
        }
        LotDelivered {
            lot_id,
            pledgee,
            quantity,
        }
        .publish(&env);
        Ok(())
    }

    /// Record that an untokenized `Stored` lot left the warehouse to its
    /// depositor. A tokenized lot is released through [`Self::redeem`].
    ///
    /// Auth: the lot's operator, attesting to the handover.
    pub fn release(env: Env, operator: Address, lot_id: u64) -> Result<(), ReceiptError> {
        operator.require_auth();
        let mut lot = load(&env, lot_id)?;
        if lot.operator != operator {
            return Err(ReceiptError::NotOperator);
        }
        if lot.status != LotStatus::Stored {
            return Err(ReceiptError::WrongStatus);
        }
        if lot.token.is_some() {
            return Err(ReceiptError::Tokenized);
        }
        lot.status = LotStatus::Released;
        save(&env, lot_id, &lot);
        LotReleased {
            lot_id,
            to: lot.depositor,
            quantity: lot.quantity,
            redeemed: false,
        }
        .publish(&env);
        Ok(())
    }

    /// Redeem a tokenized `Stored` lot: retire the whole outstanding supply
    /// from `holder` and release the lot to them.
    ///
    /// Auth: `holder`, who must hold the whole outstanding supply.
    pub fn redeem(env: Env, holder: Address, lot_id: u64) -> Result<(), ReceiptError> {
        holder.require_auth();
        let mut lot = load(&env, lot_id)?;
        if lot.status != LotStatus::Stored {
            return Err(ReceiptError::WrongStatus);
        }
        let Some(token) = lot.token.clone() else {
            return Err(ReceiptError::NotTokenized);
        };
        let quantity = owned_quantity(&env, &lot, &holder)?;
        lot.status = LotStatus::Released;
        save(&env, lot_id, &lot);
        ReceiptTokenClient::new(&env, &token).retire(&holder, &quantity);
        LotReleased {
            lot_id,
            to: holder,
            quantity,
            redeemed: true,
        }
        .publish(&env);
        Ok(())
    }

    /// Split `quantity` off an untokenized `Stored` lot into the new lot
    /// `new_lot_id`, for selling or pledging part of a deposit.
    ///
    /// Auth: the depositor.
    pub fn split(
        env: Env,
        lot_id: u64,
        new_lot_id: u64,
        quantity: i128,
    ) -> Result<(), ReceiptError> {
        let mut lot = load(&env, lot_id)?;
        lot.depositor.require_auth();
        if lot.status != LotStatus::Stored {
            return Err(ReceiptError::WrongStatus);
        }
        if lot.token.is_some() {
            return Err(ReceiptError::Tokenized);
        }
        if quantity <= 0 || quantity >= lot.quantity {
            return Err(ReceiptError::InvalidQuantity);
        }
        if env.storage().persistent().has(&DataKey::Lot(new_lot_id)) {
            return Err(ReceiptError::LotExists);
        }
        let mut child = lot.clone();
        child.quantity = quantity;
        child.parent = Some(lot_id);
        lot.quantity -= quantity;
        save(&env, lot_id, &lot);
        save(&env, new_lot_id, &child);
        LotSplit {
            lot_id,
            new_lot_id,
            quantity,
            remaining: lot.quantity,
        }
        .publish(&env);
        Ok(())
    }
}

/// The quantity `owner` controls: the lot's quantity for its depositor when
/// untokenized, or the whole outstanding supply when `owner` holds all of it.
fn owned_quantity(env: &Env, lot: &Lot, owner: &Address) -> Result<i128, ReceiptError> {
    match &lot.token {
        None if *owner == lot.depositor => Ok(lot.quantity),
        None => Err(ReceiptError::NotOwner),
        Some(token) => {
            let client = ReceiptTokenClient::new(env, token);
            let supply = client.total_supply();
            if supply > 0 && client.balance(owner) == supply {
                Ok(supply)
            } else {
                Err(ReceiptError::NotOwner)
            }
        }
    }
}

fn load(env: &Env, lot_id: u64) -> Result<Lot, ReceiptError> {
    env.storage()
        .persistent()
        .get(&DataKey::Lot(lot_id))
        .ok_or(ReceiptError::LotNotFound)
}

/// Lots live for a whole season, so every write extends the entry to the
/// network's maximum TTL (see `docs/storage-ttl.md`).
fn save(env: &Env, lot_id: u64, lot: &Lot) {
    let key = DataKey::Lot(lot_id);
    env.storage().persistent().set(&key, lot);
    extend(env, &key);
}

fn extend(env: &Env, key: &DataKey) {
    let max_ttl = env.storage().max_ttl();
    env.storage()
        .persistent()
        .extend_ttl(key, max_ttl / 2, max_ttl);
}

#[cfg(test)]
mod test;
