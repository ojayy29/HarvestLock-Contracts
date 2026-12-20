//! Issue #437 — model-based property test: yield never touches principal on
//! any terminal path.
//!
//! Every case runs one random lifecycle on two commitments with identical
//! terms, built in separate environments:
//!
//! - the **reference twin** has no yield strategy, so its payouts are the
//!   contract's plain principal arithmetic, unchanged since Rung 1;
//! - the **yield twin** has a `YieldConfig` with a random policy and
//!   utilisation cap, and its idle deposit sits in a mock pool that accrues
//!   random yield, randomly caps the liquidity it will return, and freezes
//!   and unfreezes between calls.
//!
//! The same lifecycle calls (with the same clock) go to both. The yield twin
//! may delay a payout (a pool that cannot pay queues it), but it must never
//! change one. Checked invariants:
//!
//! 1. **Same lifecycle**: every call succeeds on the yield twin exactly when it
//!    succeeds on the reference twin, and both end in the same status.
//! 2. **Principal conservation**: once the yield twin is terminal and its pool
//!    can pay again, every party holds exactly what it holds in the reference
//!    twin plus its policy share of the yield, the escrow and pool position
//!    are empty, and nothing is pending.
//! 3. **Yield only to the policy recipient**: the shares above follow
//!    `YieldRecipient` exactly, all accrued yield is distributed, and the
//!    warehouse operator gets none.
//! 4. **No payout exceeds the funds available**: after every step, no party in
//!    the yield twin holds more than its reference amount plus *all* yield
//!    accrued so far, every token minted is accounted for, and the yield
//!    accounting fields never go negative.
//!
//! A second property adds pool insolvency (haircuts): the loss falls on the
//! parties' principal in total exactly, and no party ends up better off than
//! in a world without the loss.
//!
//! Case count: `PROPTEST_CASES` (default 128 per property, so `cargo test`
//! stays quick). The nightly sweep raises it: `just yield-principal-nightly`.
//! Failures shrink to a minimal lifecycle; commit the seed proptest writes to
//! `yield_principal_model.proptest-regressions` with the fix.

#[path = "common/mod.rs"]
mod common;

use common::{
    world_in_with_terms, Terms, World, CONTRACTED_QUANTITY, DELIVERY_WINDOW, REMAINDER_WINDOW,
    WINDOW,
};
use harvestlock_escrow::{LossBearer, Status, YieldConfig, YieldRecipient};
use proptest::prelude::*;
use soroban_sdk::testutils::{Address as _, EnvTestConfig, Ledger as _};
use soroban_sdk::{Address, Env};
use std::panic::{catch_unwind, AssertUnwindSafe};

// ---------------------------------------------------------------------------
// Mock lending pool: the three-call adapter interface `YieldConfig` documents
// (`supply`, `withdraw`, `balance`), plus hooks for accrual, a liquidity cap,
// freezing and insolvency. Withdrawals may short-pay, as a real pool may.
// ---------------------------------------------------------------------------

mod pool {
    use soroban_sdk::{contract, contractimpl, contracttype, token, Address, Env};

    #[contracttype]
    enum K {
        Token,
        Pos(Address),
        Frozen,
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
            pos(&env, &id)
        }

        // ---- test hooks ----

        pub fn accrue(env: Env, id: Address, amount: i128) {
            set_pos(&env, &id, pos(&env, &id) + amount);
        }

        pub fn haircut(env: Env, id: Address, amount: i128, sink: Address) {
            set_pos(&env, &id, pos(&env, &id) - amount);
            token(&env).transfer(&env.current_contract_address(), &sink, &amount);
        }

        pub fn set_frozen(env: Env, frozen: bool) {
            env.storage().instance().set(&K::Frozen, &frozen);
        }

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
// Lifecycle and pool operations
// ---------------------------------------------------------------------------

/// A lifecycle call, sent to both twins.
#[derive(Clone, Debug)]
enum Life {
    ReleaseAdvance1,
    ClaimAdvance1,
    ReclaimAdvance1,
    MarkCheckpoint,
    ReleaseAdvance2,
    ClaimAdvance2,
    ReclaimAdvance2,
    ReadyForDelivery,
    FundRemainder,
    ConfirmDelivery(u32),
    Settle,
    Cancel,
    FlagDispute,
    ResolveDisputeSplit(u32),
    ExpireDisputeWindow,
    ExpireRemainderWindow,
    ReclaimOnNondelivery,
    ExpireDeliveryWindow,
    /// Moves both clocks forward.
    Wait(u64),
}

/// Something the pool does to the yield twin only.
#[derive(Clone, Debug)]
enum PoolEvent {
    Accrue(i128),
    /// Caps what the pool will return from now on; `None` lifts the cap.
    Liquidity(Option<i128>),
    Freeze(bool),
    /// Insolvency: this share (bps) of the current position is lost.
    Haircut(u32),
}

#[derive(Clone, Debug)]
enum Step {
    Life(Life),
    Pool(PoolEvent),
}

fn arb_wait() -> impl Strategy<Value = u64> {
    prop_oneof![
        Just(60),
        Just(WINDOW + 1),
        Just(REMAINDER_WINDOW + 1),
        Just(DELIVERY_WINDOW + 1),
        Just(DELIVERY_WINDOW + REMAINDER_WINDOW + 1),
    ]
}

fn arb_life() -> impl Strategy<Value = Life> {
    prop_oneof![
        3 => Just(Life::ReleaseAdvance1),
        3 => Just(Life::ClaimAdvance1),
        1 => Just(Life::ReclaimAdvance1),
        3 => Just(Life::MarkCheckpoint),
        3 => Just(Life::ReleaseAdvance2),
        3 => Just(Life::ClaimAdvance2),
        1 => Just(Life::ReclaimAdvance2),
        3 => Just(Life::ReadyForDelivery),
        3 => Just(Life::FundRemainder),
        3 => (0u32..3).prop_map(Life::ConfirmDelivery),
        3 => Just(Life::Settle),
        1 => Just(Life::Cancel),
        1 => Just(Life::FlagDispute),
        1 => (0u32..=10_000).prop_map(Life::ResolveDisputeSplit),
        1 => Just(Life::ExpireDisputeWindow),
        1 => Just(Life::ExpireRemainderWindow),
        1 => Just(Life::ReclaimOnNondelivery),
        1 => Just(Life::ExpireDeliveryWindow),
        2 => arb_wait().prop_map(Life::Wait),
    ]
}

fn arb_pool(insolvency: bool) -> BoxedStrategy<PoolEvent> {
    let base = prop_oneof![
        4 => (0i128..=50_000).prop_map(PoolEvent::Accrue),
        2 => prop_oneof![Just(None), (0i128..=200_000).prop_map(Some)].prop_map(PoolEvent::Liquidity),
        2 => any::<bool>().prop_map(PoolEvent::Freeze),
    ];
    if insolvency {
        prop_oneof![4 => base, 1 => (1u32..=10_000).prop_map(PoolEvent::Haircut)].boxed()
    } else {
        base.boxed()
    }
}

fn arb_steps(insolvency: bool) -> impl Strategy<Value = Vec<Step>> {
    proptest::collection::vec(
        prop_oneof![
            3 => arb_life().prop_map(Step::Life),
            2 => arb_pool(insolvency).prop_map(Step::Pool),
        ],
        1..=30,
    )
}

fn arb_recipient() -> impl Strategy<Value = YieldRecipient> {
    prop_oneof![
        Just(YieldRecipient::Buyer),
        Just(YieldRecipient::Cooperative),
        (0u32..=10_000).prop_map(YieldRecipient::Split),
    ]
}

fn arb_bearer() -> impl Strategy<Value = LossBearer> {
    prop_oneof![
        Just(LossBearer::Buyer),
        Just(LossBearer::Cooperative),
        Just(LossBearer::ProRata)
    ]
}

// ---------------------------------------------------------------------------
// The two twins
// ---------------------------------------------------------------------------

fn env() -> Env {
    let env = Env::new_with_config(EnvTestConfig {
        capture_snapshot_at_drop: false,
    });
    env.mock_all_auths();
    env
}

fn twin() -> World {
    let env = env();
    let (b, c, w) = (
        Address::generate(&env),
        Address::generate(&env),
        Address::generate(&env),
    );
    world_in_with_terms(&env, b, c, w, Terms::default())
}

struct YieldTwin {
    w: World,
    pool: MockPoolClient<'static>,
    sink: Address,
    /// Yield credited to the escrow's position.
    accrued: i128,
    /// Principal lost to haircuts.
    lost: i128,
    minted: i128,
}

impl YieldTwin {
    fn new(recipient: YieldRecipient, bearer: LossBearer, max_utilisation_bps: u32) -> Self {
        let w = twin();
        let pool_id = w.env.register(MockPool, ());
        let pool = MockPoolClient::new(&w.env, &pool_id);
        pool.init(&w.token.address);
        w.contract.configure_yield(&YieldConfig {
            pool: pool.address.clone(),
            max_utilisation_bps,
            recipient,
            loss_bearer: bearer,
        });
        let minted = w.total_amount;
        YieldTwin {
            sink: Address::generate(&w.env),
            pool,
            accrued: 0,
            lost: 0,
            minted,
            w,
        }
    }

    fn position(&self) -> i128 {
        self.pool.balance(&self.w.contract.address)
    }

    fn apply(&mut self, e: &PoolEvent) {
        match *e {
            PoolEvent::Accrue(amount) => {
                // Yield only accrues on a live position.
                if amount > 0 && self.position() > 0 {
                    self.w.token_admin.mint(&self.pool.address, &amount);
                    self.pool.accrue(&self.w.contract.address, &amount);
                    self.accrued += amount;
                    self.minted += amount;
                }
            }
            PoolEvent::Liquidity(cap) => self.pool.set_liquidity(&cap),
            PoolEvent::Freeze(f) => self.pool.set_frozen(&f),
            PoolEvent::Haircut(bps) => {
                let amount = self.position() * i128::from(bps) / 10_000;
                if amount > 0 {
                    self.pool
                        .haircut(&self.w.contract.address, &amount, &self.sink);
                    self.lost += amount;
                }
            }
        }
    }

    /// Lets the pool pay again and drains every pending payout.
    fn recover(&self) {
        self.pool.set_frozen(&false);
        self.pool.set_liquidity(&None);
        // Each retry withdraws what the queue needs; a handful always suffices
        // once liquidity is unlimited, and the loop stops on the refusal.
        for _ in 0..(MAX_DISTRIBUTIONS - 1) {
            if !matches!(self.w.contract.try_retry_withdrawal(), Ok(Ok(()))) {
                break;
            }
        }
    }
}

fn holds(w: &World, a: &Address) -> i128 {
    w.token.balance(a)
}

/// Every token minted is held by a party, the escrow, the pool or the sink.
fn conserved(y: &YieldTwin) -> bool {
    let w = &y.w;
    let held = holds(w, &w.buyer)
        + holds(w, &w.cooperative)
        + holds(w, &w.warehouse)
        + holds(w, &w.contract.address)
        + holds(w, &y.pool.address)
        + holds(w, &y.sink);
    held == y.minted
}

fn yield_split(recipient: YieldRecipient, total: i128) -> (i128, i128) {
    let coop = match recipient {
        YieldRecipient::Buyer => 0,
        YieldRecipient::Cooperative => total,
        YieldRecipient::Split(bps) => total * i128::from(bps) / 10_000,
    };
    (total - coop, coop)
}

fn is_terminal(s: Status) -> bool {
    matches!(
        s,
        Status::Settled
            | Status::Cancelled
            | Status::Defaulted
            | Status::Forfeited
            | Status::SettledBySplit
    )
}

/// Runs one lifecycle call. `true` when the contract accepted it.
fn call(w: &World, op: &Life) -> bool {
    let c = &w.contract;
    let ok = catch_unwind(AssertUnwindSafe(|| match op {
        Life::ReleaseAdvance1 => c.try_release_advance_1().is_ok(),
        Life::ClaimAdvance1 => c.try_claim_advance_1().is_ok(),
        Life::ReclaimAdvance1 => c.try_reclaim_advance_1().is_ok(),
        Life::MarkCheckpoint => c.try_mark_checkpoint().is_ok(),
        Life::ReleaseAdvance2 => c.try_release_advance_2().is_ok(),
        Life::ClaimAdvance2 => c.try_claim_advance_2().is_ok(),
        Life::ReclaimAdvance2 => c.try_reclaim_advance_2().is_ok(),
        Life::ReadyForDelivery => c.try_ready_for_delivery().is_ok(),
        Life::FundRemainder => c.try_fund_remainder().is_ok(),
        Life::ConfirmDelivery(g) => c.try_confirm_delivery(&CONTRACTED_QUANTITY, g).is_ok(),
        Life::Settle => c.try_settle().is_ok(),
        Life::Cancel => c.try_cancel().is_ok(),
        Life::FlagDispute => c.try_flag_dispute(&w.buyer, &None, &None).is_ok(),
        Life::ResolveDisputeSplit(bps) => c.try_resolve_dispute_split(bps).is_ok(),
        Life::ExpireDisputeWindow => c.try_expire_dispute_window().is_ok(),
        Life::ExpireRemainderWindow => c.try_expire_remainder_window().is_ok(),
        Life::ReclaimOnNondelivery => c.try_reclaim_on_nondelivery().is_ok(),
        Life::ExpireDeliveryWindow => c.try_expire_delivery_window().is_ok(),
        Life::Wait(secs) => {
            w.env.ledger().with_mut(|l| l.timestamp += secs);
            true
        }
    }));
    ok.unwrap_or(false)
}

/// Brings a still-open lifecycle to some terminal path, the same on both
/// twins, so every case ends with a full unwind.
///
/// The two reclaims resolve tranches that were released but never claimed:
/// a delivered commitment cannot `settle` until both are resolved, and once
/// `Wait` has passed their windows only the buyer's reclaim can do it.
const FINISHERS: [Life; 10] = [
    Life::Cancel,
    Life::Settle,
    Life::ResolveDisputeSplit(5_000),
    Life::ExpireRemainderWindow,
    Life::ReclaimOnNondelivery,
    Life::ExpireDeliveryWindow,
    Life::ExpireDisputeWindow,
    Life::Wait(DELIVERY_WINDOW + REMAINDER_WINDOW + 1),
    Life::ReclaimAdvance1,
    Life::ReclaimAdvance2,
];

/// Upper bound on yield distributions per case: the terminal path plus each
/// `retry_withdrawal` in [`YieldTwin::recover`].
const MAX_DISTRIBUTIONS: i128 = 9;

/// Outcome of one run, for the properties to check.
struct Run {
    reference: World,
    y: YieldTwin,
}

fn run(
    steps: &[Step],
    recipient: YieldRecipient,
    bearer: LossBearer,
    util: u32,
) -> Result<Run, TestCaseError> {
    let reference = twin();
    let mut y = YieldTwin::new(recipient, bearer, util);

    reference.contract.lock();
    y.w.contract.lock();

    let mut check = |reference: &World,
                     y: &YieldTwin,
                     what: &dyn std::fmt::Debug|
     -> Result<(), TestCaseError> {
        prop_assert!(conserved(y), "token conservation broken after {:?}", what);
        let ys = y.w.contract.get_yield_state();
        prop_assert!(
            ys.principal_supplied >= 0 && ys.yield_held >= 0,
            "negative accounting after {:?}: {:?}",
            what,
            ys
        );
        // No party holds more than its reference amount plus every unit of
        // yield accrued so far: a stuck or short-paying pool can delay a
        // payout, never inflate one.
        for (a, b) in [
            (&reference.buyer, &y.w.buyer),
            (&reference.cooperative, &y.w.cooperative),
            (&reference.warehouse, &y.w.warehouse),
        ] {
            prop_assert!(
                holds(&y.w, b) <= holds(reference, a) + y.accrued,
                "a payout exceeded principal + yield after {:?}",
                what
            );
        }
        Ok(())
    };

    for step in steps {
        match step {
            Step::Life(op) => {
                let a = call(&reference, op);
                let b = call(&y.w, op);
                prop_assert_eq!(a, b, "{:?} succeeded on one twin only", op);
            }
            Step::Pool(e) => y.apply(e),
        }
        prop_assert_eq!(
            reference.status(),
            y.w.status(),
            "status diverged after {:?}",
            step
        );
        check(&reference, &y, step)?;
    }

    for op in FINISHERS.iter().cycle().take(FINISHERS.len() * 2) {
        if is_terminal(reference.status()) {
            break;
        }
        let a = call(&reference, op);
        let b = call(&y.w, op);
        prop_assert_eq!(a, b, "finisher {:?} succeeded on one twin only", op);
    }
    prop_assert!(
        is_terminal(reference.status()),
        "lifecycle never reached a terminal path"
    );
    prop_assert_eq!(reference.status(), y.w.status());

    y.recover();
    check(&reference, &y, &"recovery")?;
    Ok(Run { reference, y })
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: std::env::var("PROPTEST_CASES").ok().and_then(|c| c.parse().ok()).unwrap_or(128),
        ..ProptestConfig::default()
    })]

    /// Without insolvency, principal comes back exactly and yield goes only
    /// where the policy says.
    #[test]
    fn yield_never_touches_principal(
        steps in arb_steps(false),
        recipient in arb_recipient(),
        bearer in arb_bearer(),
        util in 1u32..=10_000,
    ) {
        let Run { reference, y } = run(&steps, recipient, bearer, util)?;
        let w = &y.w;
        let (buyer_yield, coop_yield) = yield_split(recipient, y.accrued);

        let buyer_got = holds(w, &w.buyer) - holds(&reference, &reference.buyer);
        let coop_got = holds(w, &w.cooperative) - holds(&reference, &reference.cooperative);
        // Principal exactly, and every unit of yield to the two policy legs.
        prop_assert_eq!(buyer_got + coop_got, y.accrued, "principal + all yield, nothing else");
        match recipient {
            YieldRecipient::Buyer | YieldRecipient::Cooperative => {
                prop_assert_eq!(buyer_got, buyer_yield, "buyer yield share");
                prop_assert_eq!(coop_got, coop_yield, "cooperative yield share");
            }
            // Late yield (kept back by a short-paying pool) is distributed in
            // a later call, and each distribution rounds the cooperative's
            // share down on its own: at most one unit of drift per extra
            // distribution, always toward the buyer.
            YieldRecipient::Split(_) => prop_assert!(
                coop_got <= coop_yield && coop_yield - coop_got <= MAX_DISTRIBUTIONS,
                "cooperative split share {} vs {}",
                coop_got,
                coop_yield
            ),
        }
        prop_assert_eq!(holds(w, &w.warehouse), holds(&reference, &reference.warehouse), "warehouse never receives yield");

        let ys = w.contract.get_yield_state();
        prop_assert_eq!(ys.yield_distributed, y.accrued, "all accrued yield distributed");
        prop_assert_eq!(ys.loss_realized, 0);
        prop_assert_eq!(ys.principal_supplied, 0);
        prop_assert_eq!(ys.yield_held, 0);
        prop_assert!(ys.pending.is_empty(), "payouts still pending: {:?}", ys.pending);
        prop_assert_eq!(holds(w, &w.contract.address), holds(&reference, &reference.contract.address));
        prop_assert_eq!(y.position(), 0, "pool position drained");
    }

    /// With insolvency, the parties lose exactly what the pool lost net of
    /// yield, and nobody ends up better off than without the loss.
    #[test]
    fn insolvency_costs_exactly_the_loss_and_never_pays_extra(
        steps in arb_steps(true),
        recipient in arb_recipient(),
        bearer in arb_bearer(),
        util in 1u32..=10_000,
    ) {
        let Run { reference, y } = run(&steps, recipient, bearer, util)?;
        let w = &y.w;
        let (buyer_yield, coop_yield) = yield_split(recipient, y.accrued);
        let buyer = holds(w, &w.buyer);
        let coop = holds(w, &w.cooperative);
        let ref_buyer = holds(&reference, &reference.buyer);
        let ref_coop = holds(&reference, &reference.cooperative);

        // Split rounding may move up to one unit per distribution to the buyer.
        let drift = if matches!(recipient, YieldRecipient::Split(_)) { MAX_DISTRIBUTIONS } else { 0 };
        prop_assert!(buyer <= ref_buyer + buyer_yield + drift, "buyer gained from a loss");
        prop_assert!(coop <= ref_coop + coop_yield, "cooperative gained from a loss");
        prop_assert_eq!(holds(w, &w.warehouse), holds(&reference, &reference.warehouse));
        // What the parties are short, in total, is exactly what the pool lost.
        prop_assert_eq!(
            (ref_buyer + buyer_yield - buyer) + (ref_coop + coop_yield - coop),
            y.lost,
            "total shortfall equals the haircut"
        );
        prop_assert_eq!(holds(w, &y.sink), y.lost);

        let ys = w.contract.get_yield_state();
        prop_assert_eq!(ys.principal_supplied, 0);
        prop_assert_eq!(ys.yield_held, 0);
        prop_assert!(ys.pending.is_empty(), "payouts still pending: {:?}", ys.pending);
        prop_assert_eq!(y.position(), 0, "pool position drained");
        // Yield cushions a loss before principal does: what the pool lost is
        // the yield that was never distributed plus the principal written off.
        prop_assert_eq!(
            y.accrued - ys.yield_distributed + ys.loss_realized,
            y.lost,
            "loss accounting: cushioned yield + realized loss == haircut"
        );
    }
}

/// Regression for the first case the model found: yield accrued after the
/// supply, with the pool able to pay back only the principal at the cancel
/// unwind. The yield stays in the pool, outside `principal_supplied` and
/// `yield_held`, and `retry_withdrawal` must still be able to fetch it.
#[test]
fn yield_left_in_a_short_paying_pool_is_retrievable_after_a_terminal_path() {
    let mut y = YieldTwin::new(YieldRecipient::Buyer, LossBearer::Buyer, 10_000);
    y.w.contract.lock();
    let supplied = y.w.contract.get_yield_state().principal_supplied;
    assert!(supplied > 0, "lock supplied nothing to the pool");
    // Everything locked so far, in the escrow or out in the pool.
    let locked = holds(&y.w, &y.w.contract.address) + supplied;

    y.apply(&PoolEvent::Accrue(1));
    y.apply(&PoolEvent::Liquidity(Some(supplied)));
    let buyer_before = holds(&y.w, &y.w.buyer);
    assert!(call(&y.w, &Life::Cancel));
    assert_eq!(y.w.status(), Status::Cancelled);
    assert_eq!(
        y.position(),
        1,
        "the accrued unit should still be in the pool"
    );

    y.pool.set_liquidity(&None);
    y.w.contract.retry_withdrawal();

    assert_eq!(y.position(), 0);
    assert_eq!(
        holds(&y.w, &y.w.buyer) - buyer_before,
        locked + 1,
        "buyer should get the full refund and the stranded unit of yield"
    );
    let ys = y.w.contract.get_yield_state();
    assert_eq!(ys.yield_distributed, 1);
    assert!(conserved(&y));
}
