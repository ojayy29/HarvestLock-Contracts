//! Integration tests for issues #429, #430, #431 and #432:
//! - #429: yield-bearing escrow — idle deposit supplied to a lending pool at
//!   `lock`, withdrawn just in time for tranche payouts and terminal paths,
//!   principal accounted for apart from yield, off by default.
//! - #430: yield distribution policy (`YieldRecipient`) applied on every
//!   terminal path, with a `YieldDistributed` event and conservation
//!   (principal + yield in == payouts out).
//! - #431: a pool that cannot return funds — partial liquidity (utilisation
//!   spike), a frozen pool, and insolvency under each `LossBearer` — with the
//!   `PendingWithdrawal` queue and the permissionless `retry_withdrawal`.
//! - #432: receivable financing — `assign_receivable` / `revoke_receivable`,
//!   lender paid first up to the cap on every terminal cooperative payout, and
//!   its interaction with allocation, disputes, cancellation and yield.

#[path = "common/mod.rs"]
mod common;

use common::{mock_oracle, world_in_with_terms, Terms, World, REMAINDER_WINDOW};
use harvestlock_escrow::testutils::test_meta;
use harvestlock_escrow::{
    AllocationMember, ArbiterConfig, DisputeReason, Error, EscalationConfig, LossBearer,
    OracleConfig, PayoutParty, PendingWithdrawal, ReceivableAssigned, ReceivableAssignment,
    RulingOutcome, Status, WithdrawalPending, YieldConfig, YieldDistributed, YieldLossRealized,
    YieldRecipient, MAX_TOTAL_AMOUNT,
};
use soroban_sdk::testutils::{
    Address as _, AuthorizedFunction, EnvTestConfig, Events as _, Ledger as _,
};
use soroban_sdk::xdr::ContractEvent;
use soroban_sdk::{symbol_short, Address, BytesN, Env, Symbol, Vec};
use std::cell::RefCell;

// ---------------------------------------------------------------------------
// Mock lending pool: the three-call adapter interface `YieldConfig` documents,
// plus test hooks for accrual, liquidity limits, freezing and insolvency.
// ---------------------------------------------------------------------------

mod pool {
    use soroban_sdk::{contract, contractimpl, contracttype, token, Address, Env};

    #[contracttype]
    enum K {
        Token,
        Pos(Address),
        Frozen,
        BalanceFails,
        Liquidity,
    }

    #[contract]
    pub struct MockPool;

    fn pos(env: &Env, id: &Address) -> i128 {
        env.storage()
            .instance()
            .get(&K::Pos(id.clone()))
            .unwrap_or(0)
    }

    fn set_pos(env: &Env, id: &Address, v: i128) {
        env.storage().instance().set(&K::Pos(id.clone()), &v);
    }

    fn token(env: &Env) -> token::Client<'_> {
        let t: Address = env.storage().instance().get(&K::Token).unwrap();
        token::Client::new(env, &t)
    }

    fn frozen(env: &Env) -> bool {
        env.storage().instance().get(&K::Frozen).unwrap_or(false)
    }

    #[contractimpl]
    impl MockPool {
        pub fn init(env: Env, token: Address) {
            env.storage().instance().set(&K::Token, &token);
        }

        pub fn supply(env: Env, from: Address, amount: i128) {
            from.require_auth();
            if frozen(&env) {
                panic!("pool frozen");
            }
            token(&env).transfer(&from, &env.current_contract_address(), &amount);
            set_pos(&env, &from, pos(&env, &from) + amount);
        }

        pub fn withdraw(env: Env, from: Address, to: Address, amount: i128) {
            from.require_auth();
            if frozen(&env) {
                panic!("pool frozen");
            }
            let me = env.current_contract_address();
            let liquidity: Option<i128> = env.storage().instance().get(&K::Liquidity);
            let send = amount
                .min(pos(&env, &from))
                .min(liquidity.unwrap_or(i128::MAX))
                .min(token(&env).balance(&me))
                .max(0);
            if send > 0 {
                token(&env).transfer(&me, &to, &send);
                set_pos(&env, &from, pos(&env, &from) - send);
                if let Some(l) = liquidity {
                    env.storage().instance().set(&K::Liquidity, &(l - send));
                }
            }
        }

        pub fn balance(env: Env, id: Address) -> i128 {
            if env
                .storage()
                .instance()
                .get(&K::BalanceFails)
                .unwrap_or(false)
            {
                panic!("pool cannot report");
            }
            pos(&env, &id)
        }

        // ---- test hooks ----

        /// Credits `amount` of yield to `id` (the test mints the tokens).
        pub fn accrue(env: Env, id: Address, amount: i128) {
            set_pos(&env, &id, pos(&env, &id) + amount);
        }

        /// Insolvency: `amount` of `id`'s position is lost — written off the
        /// position and the tokens leave the pool for good.
        pub fn haircut(env: Env, id: Address, amount: i128, sink: Address) {
            set_pos(&env, &id, pos(&env, &id) - amount);
            token(&env).transfer(&env.current_contract_address(), &sink, &amount);
        }

        pub fn set_frozen(env: Env, frozen: bool) {
            env.storage().instance().set(&K::Frozen, &frozen);
        }

        pub fn set_balance_fails(env: Env, fails: bool) {
            env.storage().instance().set(&K::BalanceFails, &fails);
        }

        /// Caps how much can leave the pool from now on (`None` = unlimited).
        pub fn set_liquidity(env: Env, liquidity: Option<i128>) {
            match liquidity {
                Some(l) => env.storage().instance().set(&K::Liquidity, &l),
                None => env.storage().instance().remove(&K::Liquidity),
            }
        }
    }
}

use pool::{MockPool, MockPoolClient};

// ---------------------------------------------------------------------------
// Harness
// ---------------------------------------------------------------------------

struct Y {
    w: World,
    pool: MockPoolClient<'static>,
    /// Receives tokens lost to a pool haircut.
    sink: Address,
    lender: Address,
    arbiter: Address,
    /// Every token ever minted into this world.
    minted: i128,
    /// Escrow events captured by [`Y::call`]. `events().all()` only holds the
    /// most recent top-level invocation, so a call's events are recorded
    /// before any balance or view read replaces them.
    log: RefCell<std::vec::Vec<ContractEvent>>,
}

impl Y {
    fn accrue(&mut self, amount: i128) {
        self.w.token_admin.mint(&self.pool.address, &amount);
        self.pool.accrue(&self.w.contract.address, &amount);
        self.minted += amount;
    }

    fn mint(&mut self, to: &Address, amount: i128) {
        self.w.token_admin.mint(to, &amount);
        self.minted += amount;
    }

    fn pos(&self) -> i128 {
        self.pool.balance(&self.w.contract.address)
    }

    fn bal(&self, a: &Address) -> i128 {
        self.w.token.balance(a)
    }

    /// Conservation: every minted token is held by a party, the escrow, the
    /// pool, or the insolvency sink — nothing created, nothing destroyed.
    fn assert_conserved(&self) {
        let held = self.bal(&self.w.buyer)
            + self.bal(&self.w.cooperative)
            + self.bal(&self.w.warehouse)
            + self.bal(&self.lender)
            + self.bal(&self.arbiter)
            + self.bal(&self.w.contract.address)
            + self.bal(&self.pool.address)
            + self.bal(&self.sink);
        assert_eq!(held, self.minted, "token conservation");
    }

    /// A fully unwound terminal commitment holds nothing and owes nothing.
    fn assert_drained(&self) {
        assert_eq!(self.bal(&self.w.contract.address), 0, "escrow balance");
        assert_eq!(self.pos(), 0, "pool position");
        let ys = self.w.contract.get_yield_state();
        assert_eq!(ys.principal_supplied, 0);
        assert_eq!(ys.yield_held, 0);
        assert!(ys.pending.is_empty());
    }

    /// Runs `f` and records the escrow events of the invocation it made.
    fn call<R>(&self, f: impl FnOnce() -> R) -> R {
        let r = f();
        let all = self.w.env.events().all();
        let mine = all.filter_by_contract(&self.w.contract.address);
        self.log.borrow_mut().extend(mine.events().iter().cloned());
        r
    }

    /// Whether `expected` was emitted by the most recent invocation or by any
    /// invocation recorded with [`Y::call`].
    fn has_event(&self, expected: impl soroban_sdk::Event) -> bool {
        let want = expected.to_xdr(&self.w.env, &self.w.contract.address);
        let all = self.w.env.events().all();
        let latest = all.filter_by_contract(&self.w.contract.address);
        latest.events().iter().any(|e| e == &want) || self.log.borrow().iter().any(|e| e == &want)
    }
}

fn fresh_env() -> Env {
    let env = Env::new_with_config(EnvTestConfig {
        capture_snapshot_at_drop: false,
    });
    env.mock_all_auths();
    env
}

/// A default-terms world with a pool registered (but no yield configured).
fn plain(terms: Terms) -> Y {
    let env = fresh_env();
    let buyer = Address::generate(&env);
    let cooperative = Address::generate(&env);
    let warehouse = Address::generate(&env);
    let w = world_in_with_terms(&env, buyer, cooperative, warehouse, terms);
    let pool_id = env.register(MockPool, ());
    let pool = MockPoolClient::new(&env, &pool_id);
    pool.init(&w.token.address);
    let minted = w.total_amount;
    Y {
        sink: Address::generate(&env),
        lender: Address::generate(&env),
        arbiter: Address::generate(&env),
        pool,
        minted,
        log: RefCell::default(),
        w,
    }
}

fn cfg(
    y: &Y,
    max_utilisation_bps: u32,
    recipient: YieldRecipient,
    bearer: LossBearer,
) -> YieldConfig {
    YieldConfig {
        pool: y.pool.address.clone(),
        max_utilisation_bps,
        recipient,
        loss_bearer: bearer,
    }
}

/// Default terms (1 000 000 total, 15 % + 15 % advances, so a 300 000
/// deposit with 150 000 idle after tranche 1) with yield configured.
fn yielding(recipient: YieldRecipient, bearer: LossBearer) -> Y {
    let y = plain(Terms::default());
    y.w.contract
        .configure_yield(&cfg(&y, 10_000, recipient, bearer));
    y
}

const DEPOSIT: i128 = 300_000;
const TRANCHE: i128 = 150_000;
const IDLE: i128 = 150_000;
const REMAINDER: i128 = 700_000;

/// Drives a locked commitment to `Delivered` with both tranches claimed.
fn drive_to_delivered(y: &Y) {
    let w = &y.w;
    w.contract.release_advance_1();
    w.contract.claim_advance_1();
    w.contract.mark_checkpoint();
    w.contract.release_advance_2();
    w.contract.claim_advance_2();
    w.contract.ready_for_delivery();
    w.contract.fund_remainder();
    w.contract
        .confirm_delivery(&common::CONTRACTED_QUANTITY, &common::FULL_PRICE_GRADE);
}

fn signers(env: &Env, contract_id: &Address) -> std::vec::Vec<Address> {
    env.auths()
        .into_iter()
        .filter(|(_, inv)| {
            matches!(
                &inv.function,
                AuthorizedFunction::Contract((id, _, _)) if id == contract_id
            )
        })
        .map(|(signer, _)| signer)
        .collect()
}

// ===========================================================================
// #429 — supply, just-in-time withdrawal, off by default
// ===========================================================================

#[test]
fn yield_is_off_by_default_and_rung1_flow_is_unchanged() {
    let y = plain(Terms::default());
    let w = &y.w;
    assert_eq!(w.contract.get_yield_config(), None);
    w.contract.lock();
    assert_eq!(y.pos(), 0, "nothing supplied without a strategy");
    assert_eq!(y.bal(&w.contract.address), DEPOSIT);
    drive_to_delivered(&y);
    w.contract.settle();
    assert_eq!(y.bal(&w.cooperative), w.total_amount);
    assert_eq!(y.bal(&w.buyer), 0);
    assert_eq!(w.contract.get_yield_state().pending.len(), 0);
    assert_eq!(
        w.contract.try_retry_withdrawal(),
        Err(Ok(Error::YieldNotConfigured))
    );
    y.assert_conserved();
}

#[test]
fn lock_supplies_the_deposit_not_needed_before_the_next_tranche() {
    let y = yielding(YieldRecipient::Buyer, LossBearer::Buyer);
    y.w.contract.lock();
    assert_eq!(y.pos(), IDLE);
    assert_eq!(
        y.bal(&y.w.contract.address),
        TRANCHE,
        "tranche 1 stays liquid"
    );
    let ys = y.w.contract.get_yield_state();
    assert_eq!(ys.principal_supplied, IDLE);
    assert_eq!(ys.yield_held, 0);
}

#[test]
fn max_utilisation_caps_the_supplied_share_of_the_deposit() {
    let y = plain(Terms::default());
    y.w.contract
        .configure_yield(&cfg(&y, 2_000, YieldRecipient::Buyer, LossBearer::Buyer));
    y.w.contract.lock();
    assert_eq!(y.pos(), DEPOSIT * 2_000 / 10_000);
    assert_eq!(y.bal(&y.w.contract.address), DEPOSIT - 60_000);
}

#[test]
fn nothing_is_supplied_when_the_whole_deposit_is_tranche_one() {
    let y = plain(Terms::default().advances(3_000, 0));
    y.w.contract
        .configure_yield(&cfg(&y, 10_000, YieldRecipient::Buyer, LossBearer::Buyer));
    y.w.contract.lock();
    assert_eq!(y.pos(), 0);
    assert_eq!(y.bal(&y.w.contract.address), DEPOSIT);
}

#[test]
fn a_failing_pool_at_lock_leaves_the_deposit_liquid_and_lock_succeeds() {
    let y = yielding(YieldRecipient::Buyer, LossBearer::Buyer);
    y.pool.set_frozen(&true);
    y.w.contract.lock();
    assert_eq!(y.w.status(), Status::Locked);
    assert_eq!(y.pos(), 0);
    assert_eq!(y.bal(&y.w.contract.address), DEPOSIT);
    assert_eq!(y.w.contract.get_yield_state().principal_supplied, 0);
}

#[test]
fn tranche_two_is_withdrawn_just_in_time_and_yield_stays_in_the_pool() {
    let mut y = yielding(YieldRecipient::Buyer, LossBearer::Buyer);
    y.w.contract.lock();
    y.accrue(9_000);
    y.w.contract.release_advance_1();
    y.w.contract.claim_advance_1();
    assert_eq!(
        y.pos(),
        IDLE + 9_000,
        "tranche 1 was paid from liquid funds"
    );
    y.w.contract.mark_checkpoint();
    y.w.contract.release_advance_2();
    y.w.contract.claim_advance_2();
    assert_eq!(y.bal(&y.w.cooperative), 2 * TRANCHE);
    // Exactly the principal came back; the accrued yield stays supplied.
    assert_eq!(y.pos(), 9_000);
    let ys = y.w.contract.get_yield_state();
    assert_eq!(ys.principal_supplied, 0);
    assert_eq!(ys.yield_held, 0);
    y.assert_conserved();
}

#[test]
fn reclaim_withdraws_just_in_time_for_the_buyer() {
    let y = yielding(YieldRecipient::Buyer, LossBearer::Buyer);
    y.w.contract.lock();
    y.w.contract.release_advance_1();
    y.w.contract.claim_advance_1();
    y.w.contract.mark_checkpoint();
    y.w.contract.release_advance_2();
    y.w.env
        .ledger()
        .with_mut(|l| l.timestamp += common::WINDOW + 1);
    y.w.contract.reclaim_advance_2();
    assert_eq!(y.bal(&y.w.buyer), y.w.total_amount - DEPOSIT + TRANCHE);
    assert_eq!(y.pos(), 0);
}

#[test]
fn configure_yield_is_draft_only_one_time_two_party_and_validated() {
    let y = plain(Terms::default());
    let w = &y.w;
    let good = cfg(&y, 5_000, YieldRecipient::Split(2_500), LossBearer::ProRata);

    for bad in [
        cfg(&y, 0, YieldRecipient::Buyer, LossBearer::Buyer),
        cfg(&y, 10_001, YieldRecipient::Buyer, LossBearer::Buyer),
        cfg(&y, 5_000, YieldRecipient::Split(10_001), LossBearer::Buyer),
        YieldConfig {
            pool: w.token.address.clone(),
            ..good.clone()
        },
        YieldConfig {
            pool: w.contract.address.clone(),
            ..good.clone()
        },
    ] {
        assert_eq!(
            w.contract.try_configure_yield(&bad),
            Err(Ok(Error::InvalidYieldConfig))
        );
    }

    w.contract.configure_yield(&good);
    let s = signers(&w.env, &w.contract.address);
    assert!(s.contains(&w.buyer) && s.contains(&w.cooperative));
    assert_eq!(w.contract.get_yield_config(), Some(good.clone()));
    assert_eq!(
        w.contract.try_configure_yield(&good),
        Err(Ok(Error::YieldAlreadyConfigured))
    );

    let y2 = plain(Terms::default());
    y2.w.contract.lock();
    assert_eq!(
        y2.w.contract.try_configure_yield(&cfg(
            &y2,
            5_000,
            YieldRecipient::Buyer,
            LossBearer::Buyer
        )),
        Err(Ok(Error::InvalidState))
    );
}

// ===========================================================================
// #430 — distribution policy on every terminal path, with conservation
// ===========================================================================

/// What each recipient policy should pay out of `y` units of yield, as
/// `(buyer, cooperative)`.
fn split_of(recipient: YieldRecipient, total: i128) -> (i128, i128) {
    let coop = match recipient {
        YieldRecipient::Buyer => 0,
        YieldRecipient::Cooperative => total,
        YieldRecipient::Split(bps) => total * i128::from(bps) / 10_000,
    };
    (total - coop, coop)
}

const POLICIES: [YieldRecipient; 3] = [
    YieldRecipient::Buyer,
    YieldRecipient::Cooperative,
    YieldRecipient::Split(3_333),
];
const YIELD: i128 = 12_345;

/// Runs `path` on a yield world with `YIELD` accrued, then checks the
/// `YieldDistributed` event, that each party received exactly its principal
/// entitlement plus its yield share, full conservation and a drained escrow.
fn check_terminal_path(
    name: &str,
    recipient: YieldRecipient,
    prepare: impl Fn(&mut Y),
    path: impl Fn(&Y),
    expected_status: Status,
) {
    let mut y = yielding(recipient, LossBearer::Buyer);
    prepare(&mut y);
    y.accrue(YIELD);
    let buyer_before = y.bal(&y.w.buyer);
    let coop_before = y.bal(&y.w.cooperative);
    let escrow_principal =
        y.bal(&y.w.contract.address) + y.w.contract.get_yield_state().principal_supplied;

    y.call(|| path(&y));

    assert_eq!(y.w.status(), expected_status, "{name}");
    let (buyer_yield, coop_yield) = split_of(recipient, YIELD);
    assert!(
        y.has_event(YieldDistributed {
            recipient,
            buyer_amount: buyer_yield,
            cooperative_amount: coop_yield,
            total: YIELD,
        }),
        "{name}: YieldDistributed"
    );
    let buyer_gain = y.bal(&y.w.buyer) - buyer_before;
    let coop_gain = y.bal(&y.w.cooperative) - coop_before;
    // Principal out == principal held; yield out == yield in.
    assert_eq!(
        buyer_gain + coop_gain,
        escrow_principal + YIELD,
        "{name}: principal + yield in == payouts out"
    );
    assert!(
        buyer_gain >= buyer_yield && coop_gain >= coop_yield,
        "{name}"
    );
    assert_eq!(y.w.contract.get_yield_state().yield_distributed, YIELD);
    y.assert_drained();
    y.assert_conserved();
}

#[test]
fn settle_distributes_yield_per_policy() {
    for r in POLICIES {
        check_terminal_path(
            "settle",
            r,
            |y| {
                y.w.contract.lock();
                drive_to_delivered(y);
            },
            |y| y.w.contract.settle(),
            Status::Settled,
        );
    }
}

#[test]
fn settle_pays_the_exact_principal_split_plus_yield() {
    let mut y = yielding(YieldRecipient::Split(5_000), LossBearer::Buyer);
    y.w.contract.lock();
    y.accrue(10_000);
    y.w.contract.release_advance_1();
    y.w.contract.claim_advance_1();
    y.w.contract.mark_checkpoint();
    y.w.contract.release_advance_2();
    y.w.contract.claim_advance_2();
    y.w.contract.ready_for_delivery();
    y.w.contract.fund_remainder();
    // Grade B (90 %): coop is owed 900 000 in total, 300 000 already claimed.
    y.w.contract
        .confirm_delivery(&common::CONTRACTED_QUANTITY, &1);
    y.w.contract.settle();
    assert_eq!(y.bal(&y.w.cooperative), 900_000 + 5_000);
    assert_eq!(y.bal(&y.w.buyer), 100_000 + 5_000);
    y.assert_drained();
    y.assert_conserved();
}

#[test]
fn cancel_distributes_yield_per_policy() {
    for r in POLICIES {
        check_terminal_path(
            "cancel",
            r,
            |y| y.w.contract.lock(),
            |y| y.w.contract.cancel(),
            Status::Cancelled,
        );
    }
}

#[test]
fn cancel_in_draft_emits_a_zero_distribution() {
    let y = yielding(YieldRecipient::Buyer, LossBearer::Buyer);
    y.w.contract.cancel();
    assert!(y.has_event(YieldDistributed {
        recipient: YieldRecipient::Buyer,
        buyer_amount: 0,
        cooperative_amount: 0,
        total: 0,
    }));
}

#[test]
fn buyer_default_distributes_yield_per_policy() {
    for r in POLICIES {
        check_terminal_path(
            "expire_remainder_window",
            r,
            |y| {
                y.w.contract.lock();
                y.w.contract.release_advance_1();
                y.w.contract.mark_checkpoint();
                y.w.contract.release_advance_2();
                y.w.contract.ready_for_delivery();
                y.w.env
                    .ledger()
                    .with_mut(|l| l.timestamp += REMAINDER_WINDOW + 1);
            },
            |y| y.w.contract.expire_remainder_window(),
            Status::Defaulted,
        );
    }
}

#[test]
fn nondelivery_forfeiture_distributes_yield_per_policy() {
    for r in POLICIES {
        check_terminal_path(
            "reclaim_on_nondelivery",
            r,
            |y| {
                y.w.contract.lock();
                y.w.env
                    .ledger()
                    .with_mut(|l| l.timestamp += common::DELIVERY_WINDOW + 1);
            },
            |y| y.w.contract.reclaim_on_nondelivery(),
            Status::Forfeited,
        );
    }
}

#[test]
fn expire_delivery_window_distributes_yield_per_policy() {
    for r in POLICIES {
        check_terminal_path(
            "expire_delivery_window",
            r,
            |y| {
                y.w.contract.lock();
                y.w.env
                    .ledger()
                    .with_mut(|l| l.timestamp += common::DELIVERY_WINDOW + REMAINDER_WINDOW + 1);
            },
            |y| y.w.contract.expire_delivery_window(),
            Status::Forfeited,
        );
    }
}

#[test]
fn dispute_split_distributes_yield_per_policy() {
    for r in POLICIES {
        check_terminal_path(
            "resolve_dispute_split",
            r,
            |y| {
                y.w.contract.lock();
                y.w.contract.flag_dispute(&y.w.buyer, &None, &None);
            },
            |y| y.w.contract.resolve_dispute_split(&4_000),
            Status::SettledBySplit,
        );
    }
}

#[test]
fn arbiter_ruling_distributes_yield_per_policy_and_pays_the_arbiter_untouched() {
    for r in POLICIES {
        let mut y = yielding(r, LossBearer::Buyer);
        let arbiter = y.arbiter.clone();
        y.w.contract.configure_arbitration(&ArbiterConfig {
            arbiter: arbiter.clone(),
            fee_amount: 1_000,
            buyer_fee_bps: 5_000,
            bond_amount: 2_000,
            ruling_window_secs: 3_600,
        });
        let coop = y.w.cooperative.clone();
        y.mint(&coop, 500);
        y.mint(&arbiter, 2_000);
        y.w.contract.lock();
        y.w.contract.flag_dispute(&y.w.buyer, &None, &None);
        y.w.contract.fund_arbiter_fee(&y.w.buyer);
        y.w.contract.fund_arbiter_fee(&y.w.cooperative);
        y.w.contract.accept_arbitration();
        y.accrue(YIELD);
        y.call(|| y.w.contract.arbiter_rule_split(&6_000));
        assert_eq!(y.w.status(), Status::SettledBySplit);
        // Arbiter: fee + own bond back, nothing more, nothing less.
        assert_eq!(y.bal(&arbiter), 1_000 + 2_000);
        let (by, cy) = split_of(r, YIELD);
        assert!(y.has_event(YieldDistributed {
            recipient: r,
            buyer_amount: by,
            cooperative_amount: cy,
            total: YIELD,
        }));
        // Coop paid 500 of the fee; principal split 60/40 of the 300 000.
        assert_eq!(y.bal(&y.w.cooperative), 180_000 + cy);
        assert_eq!(
            y.bal(&y.w.buyer),
            y.w.total_amount - DEPOSIT - 500 + 120_000 + by
        );
        y.assert_drained();
        y.assert_conserved();
    }
}

/// The FX-shortfall default path needs an oracle-configured commitment.
fn yielding_with_oracle(recipient: YieldRecipient) -> Y {
    let env = fresh_env();
    let buyer = Address::generate(&env);
    let cooperative = Address::generate(&env);
    let warehouse = Address::generate(&env);
    let w = world_in_with_terms(&env, buyer, cooperative, warehouse, Terms::default());
    // Re-initialize on a fresh contract with an oracle: the harness has no
    // oracle variant, so register a second escrow the same way it does.
    let oracle_id = env.register(mock_oracle::MockOracle, ());
    let oracle = mock_oracle::MockOracleClient::new(&env, &oracle_id);
    oracle.set_price(&175_000_000_000_000i128, &env.ledger().timestamp());
    let contract_id = env.register(harvestlock_escrow::EscrowContract, ());
    let contract = harvestlock_escrow::EscrowContractClient::new(&env, &contract_id);
    contract.initialize(
        &w.buyer,
        &w.cooperative,
        &w.warehouse,
        &w.token.address,
        &common::commitment_terms(&env, &Terms::default()),
        &test_meta(&env),
        &Some(OracleConfig {
            oracle_contract: oracle_id,
            price_asset: Some(Symbol::new(&env, "NGN")),
            stellar_asset: None,
            max_age_secs: u64::MAX / 4,
            denominated_amount: 1_000_000,
            secondary_oracle: None,
            secondary_price_asset: None,
            secondary_stellar_asset: None,
            max_divergence_bps: None,
            twap_records: None,
            twap_window_secs: None,
            fx_floor: None,
            fx_cap: None,
        }),
        &None,
    );
    let pool_id = env.register(MockPool, ());
    let pool = MockPoolClient::new(&env, &pool_id);
    pool.init(&w.token.address);
    let w = World { contract, ..w };
    let y = Y {
        sink: Address::generate(&env),
        lender: Address::generate(&env),
        arbiter: Address::generate(&env),
        pool,
        minted: w.total_amount,
        log: RefCell::default(),
        w,
    };
    y.w.contract
        .configure_yield(&cfg(&y, 10_000, recipient, LossBearer::Buyer));
    y
}

#[test]
fn fx_shortfall_default_distributes_yield_per_policy() {
    for r in POLICIES {
        let mut y = yielding_with_oracle(r);
        y.w.contract.lock();
        drive_to_delivered(&y);
        y.w.contract.resolve_fx_shortfall();
        assert!(y.w.contract.get_commitment().fx_shortfall_amount > 0);
        y.accrue(YIELD);
        y.w.env
            .ledger()
            .with_mut(|l| l.timestamp += REMAINDER_WINDOW + 1);
        let coop_before = y.bal(&y.w.cooperative);
        let buyer_before = y.bal(&y.w.buyer);
        y.call(|| y.w.contract.expire_fx_shortfall_window());
        assert_eq!(y.w.status(), Status::Defaulted);
        let (by, cy) = split_of(r, YIELD);
        assert!(y.has_event(YieldDistributed {
            recipient: r,
            buyer_amount: by,
            cooperative_amount: cy,
            total: YIELD,
        }));
        assert_eq!(y.bal(&y.w.cooperative) - coop_before, REMAINDER + cy);
        assert_eq!(y.bal(&y.w.buyer) - buyer_before, by);
        y.assert_drained();
        y.assert_conserved();
    }
}

// ===========================================================================
// #431 — pool cannot return funds: partial liquidity, frozen, insolvency
// ===========================================================================

#[test]
fn utilisation_spike_pays_what_is_liquid_and_queues_the_rest() {
    let y = yielding(YieldRecipient::Buyer, LossBearer::Buyer);
    y.w.contract.lock();
    y.w.contract.release_advance_1();
    y.w.contract.claim_advance_1();
    y.w.contract.mark_checkpoint();
    y.w.contract.release_advance_2();
    y.pool.set_liquidity(&Some(100_000));
    y.w.contract.claim_advance_2();
    assert!(y.has_event(WithdrawalPending {
        reason: symbol_short!("adv_claim"),
        to: y.w.cooperative.clone(),
        amount: 50_000,
    }));
    assert_eq!(y.bal(&y.w.cooperative), TRANCHE + 100_000);
    let ys = y.w.contract.get_yield_state();
    assert_eq!(ys.principal_supplied, 50_000);
    assert_eq!(
        ys.pending,
        Vec::from_array(
            &y.w.env,
            [PendingWithdrawal {
                party: PayoutParty::Cooperative,
                to: y.w.cooperative.clone(),
                amount: 50_000,
                reason: symbol_short!("adv_claim"),
            }]
        )
    );
    // The tranche itself is resolved: the claim succeeded, only payment lags.
    assert!(y.w.contract.get_commitment().advance2_claimed);

    // Still illiquid: a retry pays nothing more and keeps the entry.
    y.pool.set_liquidity(&Some(0));
    y.w.contract.retry_withdrawal();
    assert_eq!(y.bal(&y.w.cooperative), TRANCHE + 100_000);

    y.pool.set_liquidity(&None);
    y.w.contract.retry_withdrawal();
    assert_eq!(y.bal(&y.w.cooperative), 2 * TRANCHE);
    assert!(y.w.contract.get_yield_state().pending.is_empty());
    assert_eq!(
        y.w.contract.try_retry_withdrawal(),
        Err(Ok(Error::NoPendingWithdrawal))
    );
    y.assert_conserved();
}

#[test]
fn a_frozen_pool_queues_a_tranche_claim_and_a_later_payout_call_retries_it() {
    let y = yielding(YieldRecipient::Buyer, LossBearer::Buyer);
    y.w.contract.lock();
    y.w.contract.release_advance_1();
    y.w.contract.claim_advance_1();
    y.w.contract.mark_checkpoint();
    y.w.contract.release_advance_2();
    y.pool.set_frozen(&true);
    y.w.contract.claim_advance_2();
    assert_eq!(y.bal(&y.w.cooperative), TRANCHE);
    assert_eq!(y.w.contract.get_yield_state().pending_len(), 1);

    y.pool.set_frozen(&false);
    y.w.contract.ready_for_delivery();
    y.w.contract.fund_remainder();
    y.w.contract
        .confirm_delivery(&common::CONTRACTED_QUANTITY, &common::FULL_PRICE_GRADE);
    // `settle` pays the older pending claim first, then its own legs.
    y.w.contract.settle();
    assert_eq!(y.bal(&y.w.cooperative), y.w.total_amount);
    y.assert_drained();
    y.assert_conserved();
}

/// `pending.len()` without importing `Vec` into every assertion.
trait PendingLen {
    fn pending_len(&self) -> u32;
}
impl PendingLen for harvestlock_escrow::YieldState {
    fn pending_len(&self) -> u32 {
        self.pending.len()
    }
}

#[test]
fn a_frozen_pool_at_settlement_still_settles_and_retry_withdrawal_completes_it() {
    let mut y = yielding(YieldRecipient::Cooperative, LossBearer::Buyer);
    y.w.contract.lock();
    y.accrue(7_000);
    // Keep the principal in the pool until settlement: cancel is the terminal
    // path that finds it there.
    y.pool.set_frozen(&true);
    y.pool.set_balance_fails(&true);
    y.call(|| y.w.contract.cancel());
    assert_eq!(y.w.status(), Status::Cancelled);
    // Only the liquid tranche-1 funds could be paid.
    assert_eq!(y.bal(&y.w.buyer), y.w.total_amount - DEPOSIT + TRANCHE);
    let ys = y.w.contract.get_yield_state();
    assert_eq!(ys.pending_len(), 1);
    assert_eq!(ys.pending.get(0).unwrap().amount, IDLE);
    assert!(y.has_event(YieldDistributed {
        recipient: YieldRecipient::Cooperative,
        buyer_amount: 0,
        cooperative_amount: 0,
        total: 0,
    }));

    // Terminal: nothing else runs, but the retry does — permissionlessly.
    assert_eq!(y.w.contract.try_lock(), Err(Ok(Error::InvalidState)));
    y.pool.set_frozen(&false);
    y.pool.set_balance_fails(&false);
    y.call(|| y.w.contract.retry_withdrawal());
    assert_eq!(y.bal(&y.w.buyer), y.w.total_amount);
    assert_eq!(
        y.bal(&y.w.cooperative),
        7_000,
        "late yield follows the policy"
    );
    assert!(y.has_event(YieldDistributed {
        recipient: YieldRecipient::Cooperative,
        buyer_amount: 0,
        cooperative_amount: 7_000,
        total: 7_000,
    }));
    y.assert_drained();
    y.assert_conserved();
}

#[test]
fn partial_liquidity_at_a_terminal_path_is_paid_across_retries_then_yield() {
    let mut y = yielding(YieldRecipient::Buyer, LossBearer::Buyer);
    y.w.contract.lock();
    y.accrue(10_000);
    y.pool.set_liquidity(&Some(40_000));
    y.w.contract.cancel();
    assert_eq!(
        y.bal(&y.w.buyer),
        y.w.total_amount - DEPOSIT + TRANCHE + 40_000
    );
    assert_eq!(
        y.w.contract
            .get_yield_state()
            .pending
            .get(0)
            .unwrap()
            .amount,
        110_000
    );

    y.pool.set_liquidity(&Some(60_000));
    y.w.contract.retry_withdrawal();
    assert_eq!(
        y.w.contract
            .get_yield_state()
            .pending
            .get(0)
            .unwrap()
            .amount,
        50_000
    );

    y.pool.set_liquidity(&None);
    y.w.contract.retry_withdrawal();
    assert_eq!(y.bal(&y.w.buyer), y.w.total_amount + 10_000);
    y.assert_drained();
    y.assert_conserved();
}

/// Insolvency at a two-legged terminal path (a 50/50 dispute split of the
/// 300 000 deposit, 150 000 of it in the pool) with 50 000 lost.
fn insolvent_split(bearer: LossBearer) -> Y {
    let y = yielding(YieldRecipient::Buyer, bearer);
    y.w.contract.lock();
    y.pool.haircut(&y.w.contract.address, &50_000, &y.sink);
    y.w.contract.flag_dispute(&y.w.buyer, &None, &None);
    y.call(|| y.w.contract.resolve_dispute_split(&5_000));
    y
}

#[test]
fn insolvency_loss_falls_on_the_buyer_when_the_buyer_bears_it() {
    let y = insolvent_split(LossBearer::Buyer);
    assert_eq!(y.bal(&y.w.cooperative), 150_000);
    assert_eq!(y.bal(&y.w.buyer), y.w.total_amount - DEPOSIT + 100_000);
    assert!(y.has_event(YieldLossRealized {
        loss: 50_000,
        bearer: LossBearer::Buyer,
        unabsorbed: 0,
    }));
    assert_eq!(y.w.contract.get_yield_state().loss_realized, 50_000);
    y.assert_drained();
    y.assert_conserved();
}

#[test]
fn insolvency_loss_falls_on_the_cooperative_when_it_bears_it() {
    let y = insolvent_split(LossBearer::Cooperative);
    assert_eq!(y.bal(&y.w.cooperative), 100_000);
    assert_eq!(y.bal(&y.w.buyer), y.w.total_amount - DEPOSIT + 150_000);
    y.assert_drained();
    y.assert_conserved();
}

#[test]
fn insolvency_loss_is_shared_pro_rata() {
    let y = insolvent_split(LossBearer::ProRata);
    assert_eq!(y.bal(&y.w.cooperative), 125_000);
    assert_eq!(y.bal(&y.w.buyer), y.w.total_amount - DEPOSIT + 125_000);
    y.assert_drained();
    y.assert_conserved();
}

#[test]
fn a_loss_beyond_the_bearers_legs_spills_onto_the_other_side() {
    // Bearer is the cooperative, but cancel pays only the buyer: the
    // cooperative has nothing owed to absorb, so the buyer's refund takes it.
    let y = yielding(YieldRecipient::Buyer, LossBearer::Cooperative);
    y.w.contract.lock();
    y.pool.haircut(&y.w.contract.address, &30_000, &y.sink);
    y.w.contract.cancel();
    assert_eq!(y.bal(&y.w.buyer), y.w.total_amount - 30_000);
    assert_eq!(y.bal(&y.w.cooperative), 0);
    y.assert_drained();
    y.assert_conserved();
}

#[test]
fn insolvency_discovered_after_termination_writes_down_pending_payouts() {
    let y = yielding(YieldRecipient::Buyer, LossBearer::Buyer);
    y.w.contract.lock();
    y.pool.set_frozen(&true);
    y.pool.set_balance_fails(&true);
    y.w.contract.cancel();
    assert_eq!(
        y.w.contract
            .get_yield_state()
            .pending
            .get(0)
            .unwrap()
            .amount,
        IDLE
    );

    y.pool.haircut(&y.w.contract.address, &20_000, &y.sink);
    y.pool.set_frozen(&false);
    y.pool.set_balance_fails(&false);
    y.call(|| y.w.contract.retry_withdrawal());
    assert_eq!(y.bal(&y.w.buyer), y.w.total_amount - 20_000);
    assert!(y.has_event(YieldLossRealized {
        loss: 20_000,
        bearer: LossBearer::Buyer,
        unabsorbed: 0,
    }));
    y.assert_drained();
    y.assert_conserved();
}

#[test]
fn retry_withdrawal_refuses_when_nothing_is_owed() {
    let y = yielding(YieldRecipient::Buyer, LossBearer::Buyer);
    assert_eq!(
        y.w.contract.try_retry_withdrawal(),
        Err(Ok(Error::NoPendingWithdrawal))
    );
    y.w.contract.lock();
    // Funds in the pool but nothing owed and not terminal: nothing to retry.
    assert_eq!(
        y.w.contract.try_retry_withdrawal(),
        Err(Ok(Error::NoPendingWithdrawal))
    );
}

#[test]
fn arbitration_money_is_never_used_for_a_pending_tranche_payout() {
    let mut y = yielding(YieldRecipient::Buyer, LossBearer::Buyer);
    let arbiter = y.arbiter.clone();
    y.w.contract.configure_arbitration(&ArbiterConfig {
        arbiter: arbiter.clone(),
        fee_amount: 100_000,
        buyer_fee_bps: 10_000,
        bond_amount: 0,
        ruling_window_secs: 3_600,
    });
    let buyer = y.w.buyer.clone();
    y.mint(&buyer, 100_000);
    y.w.contract.lock();
    y.w.contract.release_advance_1();
    y.w.contract.claim_advance_1();
    y.w.contract.mark_checkpoint();
    y.w.contract.release_advance_2();
    y.w.contract.flag_dispute(&y.w.buyer, &None, &None);
    y.w.contract.fund_arbiter_fee(&y.w.buyer);
    // 100 000 of arbitration fee now sits liquid in the escrow.
    y.pool.set_frozen(&true);
    y.w.contract.claim_advance_2();
    assert_eq!(y.bal(&y.w.cooperative), TRANCHE, "fee money untouched");
    assert_eq!(y.bal(&y.w.contract.address), 100_000);
    assert_eq!(
        y.w.contract
            .get_yield_state()
            .pending
            .get(0)
            .unwrap()
            .amount,
        TRANCHE
    );
}

// ===========================================================================
// #432 — receivable financing
// ===========================================================================

#[test]
fn assign_receivable_requires_cooperative_and_lender_and_notifies_the_buyer() {
    let y = plain(Terms::default());
    let w = &y.w;
    w.contract.assign_receivable(&y.lender, &400_000);
    let s = signers(&w.env, &w.contract.address);
    assert!(s.contains(&w.cooperative) && s.contains(&y.lender));
    assert!(!s.contains(&w.buyer), "the buyer gets notice, not a veto");
    assert!(y.has_event(ReceivableAssigned {
        cooperative: w.cooperative.clone(),
        lender: y.lender.clone(),
        amount_cap: 400_000,
    }));
    assert_eq!(
        w.contract.get_receivable(),
        Some(ReceivableAssignment {
            lender: y.lender.clone(),
            amount_cap: 400_000,
            paid: 0,
        })
    );
    assert_eq!(
        w.contract.try_assign_receivable(&y.lender, &1),
        Err(Ok(Error::ReceivableAlreadyAssigned))
    );
}

#[test]
fn assign_receivable_validates_its_inputs() {
    let y = plain(Terms::default());
    let w = &y.w;
    for (lender, cap) in [
        (y.lender.clone(), 0),
        (y.lender.clone(), -5),
        (y.lender.clone(), MAX_TOTAL_AMOUNT + 1),
        (w.cooperative.clone(), 100),
    ] {
        assert_eq!(
            w.contract.try_assign_receivable(&lender, &cap),
            Err(Ok(Error::InvalidReceivable))
        );
    }
    assert_eq!(
        w.contract.try_revoke_receivable(),
        Err(Ok(Error::ReceivableNotAssigned))
    );
}

#[test]
fn settle_pays_the_lender_first_up_to_the_cap_then_the_cooperative() {
    let y = plain(Terms::default());
    let w = &y.w;
    w.contract.lock();
    w.contract.assign_receivable(&y.lender, &400_000);
    drive_to_delivered(&y);
    w.contract.settle();
    // Coop's settlement payout is the 700 000 remainder: 400 000 to the lender.
    assert_eq!(y.bal(&y.lender), 400_000);
    assert_eq!(y.bal(&w.cooperative), 2 * TRANCHE + 300_000);
    assert_eq!(w.contract.get_receivable().unwrap().paid, 400_000);
    y.assert_conserved();
}

#[test]
fn a_cap_above_the_payout_gives_the_lender_the_whole_payout_and_no_more() {
    let y = plain(Terms::default());
    let w = &y.w;
    w.contract.lock();
    drive_to_delivered(&y);
    w.contract.assign_receivable(&y.lender, &5_000_000);
    w.contract.settle();
    assert_eq!(y.bal(&y.lender), REMAINDER);
    assert_eq!(y.bal(&w.cooperative), 2 * TRANCHE);
    assert_eq!(y.bal(&w.buyer), 0);
    y.assert_conserved();
}

#[test]
fn advance_tranches_are_never_assigned() {
    let y = plain(Terms::default());
    let w = &y.w;
    w.contract.assign_receivable(&y.lender, &1_000_000);
    w.contract.lock();
    w.contract.release_advance_1();
    w.contract.claim_advance_1();
    assert_eq!(y.bal(&w.cooperative), TRANCHE);
    assert_eq!(y.bal(&y.lender), 0);
}

#[test]
fn cancellation_pays_the_lender_nothing() {
    let y = plain(Terms::default());
    let w = &y.w;
    w.contract.lock();
    w.contract.assign_receivable(&y.lender, &100_000);
    w.contract.cancel();
    assert_eq!(y.bal(&y.lender), 0);
    assert_eq!(y.bal(&w.buyer), w.total_amount);
    y.assert_conserved();
}

#[test]
fn a_buyer_default_pays_the_lender_first() {
    let y = plain(Terms::default());
    let w = &y.w;
    w.contract.lock();
    w.contract.assign_receivable(&y.lender, &100_000);
    w.contract.release_advance_1();
    w.contract.claim_advance_1();
    w.contract.mark_checkpoint();
    w.contract.release_advance_2();
    w.contract.ready_for_delivery();
    w.env
        .ledger()
        .with_mut(|l| l.timestamp += REMAINDER_WINDOW + 1);
    w.contract.expire_remainder_window();
    // Swept: the unclaimed tranche 2 (150 000) — 100 000 of it to the lender.
    assert_eq!(y.bal(&y.lender), 100_000);
    assert_eq!(y.bal(&w.cooperative), TRANCHE + 50_000);
    y.assert_conserved();
}

#[test]
fn a_dispute_split_pays_the_lender_out_of_the_cooperative_share() {
    let y = plain(Terms::default());
    let w = &y.w;
    w.contract.lock();
    w.contract.assign_receivable(&y.lender, &100_000);
    w.contract.flag_dispute(&w.buyer, &None, &None);
    // Assignment changes are frozen while disputed.
    assert_eq!(
        w.contract.try_revoke_receivable(),
        Err(Ok(Error::InvalidState))
    );
    w.contract.resolve_dispute_split(&5_000);
    assert_eq!(y.bal(&y.lender), 100_000);
    assert_eq!(y.bal(&w.cooperative), 50_000);
    assert_eq!(y.bal(&w.buyer), w.total_amount - DEPOSIT + 150_000);
    y.assert_conserved();
}

#[test]
fn revocation_needs_the_lenders_consent_and_restores_the_cooperative_payout() {
    let y = plain(Terms::default());
    let w = &y.w;
    w.contract.lock();
    w.contract.assign_receivable(&y.lender, &400_000);
    w.contract.revoke_receivable();
    let s = signers(&w.env, &w.contract.address);
    assert!(s.contains(&y.lender) && s.contains(&w.cooperative));
    assert_eq!(w.contract.get_receivable(), None);
    drive_to_delivered(&y);
    w.contract.settle();
    assert_eq!(y.bal(&y.lender), 0);
    assert_eq!(y.bal(&w.cooperative), w.total_amount);
}

#[test]
fn revocation_without_the_lender_signature_is_refused() {
    let y = plain(Terms::default());
    let w = &y.w;
    w.contract.assign_receivable(&y.lender, &400_000);
    // Only the cooperative signs: the lender's require_auth must fail.
    let coop = w.cooperative.clone();
    let result = w
        .contract
        .mock_auths(&[soroban_sdk::testutils::MockAuth {
            address: &coop,
            invoke: &soroban_sdk::testutils::MockAuthInvoke {
                contract: &w.contract.address,
                fn_name: "revoke_receivable",
                args: soroban_sdk::vec![&w.env],
                sub_invokes: &[],
            },
        }])
        .try_revoke_receivable();
    assert!(result.is_err());
    assert!(w.contract.get_receivable().is_some());
}

#[test]
fn receivable_status_window_is_draft_through_delivered() {
    let y = plain(Terms::default());
    let w = &y.w;
    w.contract.lock();
    drive_to_delivered(&y);
    w.contract.assign_receivable(&y.lender, &10);
    w.contract.revoke_receivable();
    w.contract.settle();
    assert_eq!(
        w.contract.try_assign_receivable(&y.lender, &10),
        Err(Ok(Error::InvalidState))
    );
}

#[test]
fn the_allocation_ledger_is_untouched_and_the_lender_comes_off_the_top() {
    // Rung 1: settlement is a lump sum to the cooperative wallet; the
    // lender's carve-out comes first and the member ledger stays record-only.
    let y = plain(Terms::default());
    let w = &y.w;
    let members = Vec::from_array(
        &w.env,
        [AllocationMember {
            member_hash: BytesN::from_array(&w.env, &[1u8; 32]),
            share_bps: 10_000,
        }],
    );
    w.contract.set_allocation(&members);
    w.contract.assign_receivable(&y.lender, &250_000);
    w.contract.lock();
    drive_to_delivered(&y);
    w.contract.settle();
    assert_eq!(w.contract.get_allocation(), members);
    assert_eq!(y.bal(&y.lender), 250_000);
    assert_eq!(y.bal(&w.cooperative), w.total_amount - 250_000);
    y.assert_conserved();
}

#[test]
fn receivable_with_yield_pending_and_loss_conserves_every_token() {
    // Lender + yield + a frozen pool at settlement + a later loss, all at once.
    let mut y = yielding(YieldRecipient::Split(5_000), LossBearer::Cooperative);
    y.w.contract.lock();
    y.accrue(4_000);
    y.w.contract.assign_receivable(&y.lender, &600_000);
    y.w.contract.flag_dispute(&y.w.buyer, &None, &None);
    y.pool.set_frozen(&true);
    y.pool.set_balance_fails(&true);
    // Split 100 % to the coop: 150 000 liquid paid, 150 000 queued.
    y.w.contract.resolve_dispute_split(&10_000);
    assert_eq!(y.bal(&y.lender), TRANCHE);
    let pending = y.w.contract.get_yield_state().pending;
    assert_eq!(pending.len(), 1);
    assert_eq!(pending.get(0).unwrap().party, PayoutParty::Lender);
    assert_eq!(y.w.contract.get_receivable().unwrap().paid, DEPOSIT);

    // The pool loses 10 000 of a 154 000 position (150 000 principal + 4 000
    // yield): the yield absorbs the first 4 000, so 6 000 of principal is
    // lost. The cooperative bears it — via the lender leg, the only
    // cooperative-side leg still owed — and no yield is left to distribute.
    y.pool.haircut(&y.w.contract.address, &10_000, &y.sink);
    y.pool.set_frozen(&false);
    y.pool.set_balance_fails(&false);
    y.w.contract.retry_withdrawal();
    assert!(y.has_event(YieldLossRealized {
        loss: 6_000,
        bearer: LossBearer::Cooperative,
        unabsorbed: 0,
    }));
    assert_eq!(y.bal(&y.lender), DEPOSIT - 6_000);
    assert_eq!(y.bal(&y.w.cooperative), 0);
    assert_eq!(y.bal(&y.w.buyer), y.w.total_amount - DEPOSIT);
    y.assert_drained();
    y.assert_conserved();
}

/// Regression (#441): `arbiter_rule` used to read the raw token balance, so a
/// ruling stranded the principal and yield still supplied to the pool.
#[test]
fn an_arbiter_ruling_unwinds_the_pool_and_pays_principal_and_yield() {
    for (outcome, status) in [
        (RulingOutcome::CancelAndRefund, Status::Cancelled),
        (RulingOutcome::DefaultToCooperative, Status::Defaulted),
    ] {
        let mut y = yielding(YieldRecipient::Buyer, LossBearer::Buyer);
        y.w.contract.configure_arbiter(&EscalationConfig {
            arbiter: y.arbiter.clone(),
            negotiation_window_secs: 60,
        });
        y.w.contract.lock();
        y.accrue(9_000);
        y.w.contract
            .flag_dispute_with_reason(&y.w.buyer, &DisputeReason::CounterpartyConduct);
        y.w.advance(61);
        y.w.contract.arbiter_rule(&outcome, &0);
        assert_eq!(y.w.status(), status);
        let to_coop = if outcome == RulingOutcome::CancelAndRefund {
            0
        } else {
            DEPOSIT
        };
        assert_eq!(y.bal(&y.w.cooperative), to_coop);
        assert_eq!(y.bal(&y.w.buyer), y.w.total_amount - to_coop + 9_000);
        y.assert_drained();
        y.assert_conserved();
    }
}

/// Advances paid per member (#384) with a yield strategy. At lock the
/// deposit tranche 2 does not need yet is supplied, so when tranche 2 is
/// claimed the members' half of it is still in the pool alongside the
/// cooperative's. Liquid principal leaves out what the contract holds for
/// members, so the claim withdraws both halves: the cooperative is paid in
/// full, and every member can then claim from liquid tokens.
#[test]
fn advance_shares_held_for_members_are_withdrawn_from_the_pool() {
    use common::{allocation_tree, MemberLeaf};
    use harvestlock_escrow::{AllocationMember, PayoutRung};

    let y = plain(Terms::default().payout(PayoutRung::MemberClaims, 0, 0));
    let w = &y.w;
    w.contract
        .configure_yield(&cfg(&y, 10_000, YieldRecipient::Buyer, LossBearer::Buyer));
    // Two members of 2,500 bps: half of each payment is held for them.
    let leaves: std::vec::Vec<MemberLeaf> = (1..=2u8)
        .map(|n| MemberLeaf {
            member_hash: BytesN::from_array(&w.env, &[n; 32]),
            share_bps: 2_500,
            wallet: Address::generate(&w.env),
        })
        .collect();
    let mut allocation = Vec::new(&w.env);
    for l in &leaves {
        allocation.push_back(AllocationMember {
            member_hash: l.member_hash.clone(),
            share_bps: l.share_bps,
        });
    }
    w.contract.set_allocation(&allocation);
    let (root, proofs) = allocation_tree(&w.env, &leaves);
    w.contract.set_allocation_root(&root);

    w.contract.lock();
    assert_eq!(y.pos(), IDLE);
    w.contract.release_advance_1();
    w.contract.claim_advance_1();
    w.contract.mark_checkpoint();
    w.contract.release_advance_2();
    w.contract.claim_advance_2();

    // Each tranche paid the cooperative half: 75,000 + 75,000.
    assert_eq!(y.bal(&w.cooperative), TRANCHE);
    assert!(w.contract.get_yield_state().pending.is_empty());
    // Tranche 2 came back from the pool in full, and the contract holds
    // exactly the members' 150,000.
    assert_eq!(y.pos(), 0);
    assert_eq!(y.bal(&w.contract.address), TRANCHE);
    assert_eq!(w.contract.get_member_pool().unwrap().remaining, TRANCHE);
    for (i, l) in leaves.iter().enumerate() {
        let paid = w
            .contract
            .claim_share(&l.member_hash, &l.share_bps, &l.wallet, &proofs[i]);
        assert_eq!(paid, TRANCHE / 2);
    }
    assert_eq!(y.bal(&w.contract.address), 0);
    // Conservation, counting the members' wallets too.
    let members: i128 = leaves.iter().map(|l| y.bal(&l.wallet)).sum();
    assert_eq!(members, TRANCHE);
    let held = y.bal(&w.buyer)
        + y.bal(&w.cooperative)
        + y.bal(&w.contract.address)
        + y.bal(&y.pool.address)
        + members;
    assert_eq!(held, y.minted);
}
