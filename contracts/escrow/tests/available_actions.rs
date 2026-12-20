//! Issue #272: the contract-provided `available_actions` view.
//!
//! This suite is the table-driven counterpart of the hand-written
//! `docs/griefing-and-inaction.md` §1 table. Every row builds one concrete
//! state (including both sides of every deadline), asserts the exact action
//! list the view advertises, then proves the contract agrees with itself:
//! each advertised call succeeds from a fresh copy of that state, and a
//! sample of non-advertised calls fails with the expected guard error.
//!
//! A fresh commitment is built per call because successful calls mutate
//! state; reusing one world would test the *next* row's state instead.

#![allow(dead_code)]

#[path = "common/mod.rs"]
mod common;

use common::*;
use harvestlock_escrow::PayoutRung;
use harvestlock_escrow::{
    panel_commitment, Action, ActionDeadline, AllocationMember, ArbiterConfig, AuthParty,
    CommitmentTerms, DeliveryEvidence, DepegConfig, DisputeReason, Error, EscalationConfig,
    EscrowContract, EscrowContractClient, LossBearer, OracleConfig, PanelConfig, PanelVote,
    RulingOutcome, Status, YieldConfig, YieldRecipient,
};
use soroban_sdk::testutils::{Address as _, EnvTestConfig, Ledger as _};
use soroban_sdk::{token, Address, BytesN, ConversionError, Env, InvokeError, Symbol, Vec};

const DENOMINATED_NO_SHORTFALL: i128 = 500_000;
const DENOMINATED_WITH_SHORTFALL: i128 = 1_000_000;
/// Comfortably longer than every deadline in these fixtures, so a quote
/// written at t=0 stays fresh after the ledger clock has jumped forward.
const MAX_QUOTE_AGE: u64 = 10_000_000;

/// Wire-compatible stand-in for the Reflector oracle, as in `src/test.rs`.
mod mock_oracle {
    use soroban_sdk::{contract, contractimpl, contracttype, symbol_short, Address, Env, Symbol};

    #[contracttype]
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub enum Asset {
        Stellar(Address),
        Other(Symbol),
    }

    #[contracttype]
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct PriceData {
        pub price: i128,
        pub timestamp: u64,
    }

    #[contract]
    pub struct MockOracle;

    #[contractimpl]
    impl MockOracle {
        pub fn set_price(env: Env, price: i128, timestamp: u64) {
            env.storage()
                .instance()
                .set(&symbol_short!("price"), &(price, timestamp));
        }

        pub fn lastprice(env: Env, _asset: Asset) -> Option<PriceData> {
            env.storage()
                .instance()
                .get::<_, (i128, u64)>(&symbol_short!("price"))
                .map(|(price, timestamp)| PriceData { price, timestamp })
        }

        pub fn decimals(_env: Env) -> u32 {
            14
        }
    }
}

/// This suite builds hundreds of short-lived Envs; recording a snapshot for
/// each one would add noise without testing anything the assertions don't
/// already cover. The snapshot-replay suite remains the home of recorded
/// fixtures.
fn test_env() -> Env {
    let mut env = Env::default();
    env.set_config(EnvTestConfig {
        capture_snapshot_at_drop: false,
        ..Default::default()
    });
    // The shared fixture uses `mint` to fund the buyer; that SAC call needs
    // its admin's authorization just like every other suite's Env does.
    env.mock_all_auths();
    env
}

fn plain_world() -> World {
    let env = test_env();
    world_in(
        &env,
        Address::generate(&env),
        Address::generate(&env),
        Address::generate(&env),
        1_500,
        1_500,
        WINDOW,
    )
}

fn oracle_world(denominated_amount: i128) -> World {
    let env = test_env();
    env.mock_all_auths();

    let buyer = Address::generate(&env);
    let cooperative = Address::generate(&env);
    let warehouse = Address::generate(&env);
    let token_admin = Address::generate(&env);
    let sac = env.register_stellar_asset_contract_v2(token_admin);
    let issuer = sac.issuer();
    let token_address = sac.address();
    let token = token::Client::new(&env, &token_address);
    let token_admin_client = token::StellarAssetClient::new(&env, &token_address);
    // FX scenarios need a third payment beyond deposit + remainder.
    token_admin_client.mint(&buyer, &(TOTAL_AMOUNT * 3));

    let oracle_id = env.register(mock_oracle::MockOracle, ());
    let oracle = mock_oracle::MockOracleClient::new(&env, &oracle_id);
    oracle.set_price(&175_000_000_000_000, &0);

    let contract_id = env.register(EscrowContract, ());
    let contract = EscrowContractClient::new(&env, &contract_id);
    contract.initialize(
        &buyer,
        &cooperative,
        &warehouse,
        &token_address,
        &CommitmentTerms {
            total_amount: TOTAL_AMOUNT,
            advance1_bps: 1_500,
            advance2_bps: 1_500,
            claim_window_secs: WINDOW,
            remainder_window_secs: REMAINDER_WINDOW,
            delivery_window_secs: DELIVERY_WINDOW,
            contracted_quantity: CONTRACTED_QUANTITY,
            grade_price_bps: Vec::from_array(&env, GRADE_PRICE_BPS),
            floor_price_per_unit: 0,
            caller_bounty_bps: 0,
            draft_expiry_secs: 0,
            payout_rung: PayoutRung::Transparent,
            coop_margin_bps: 0,
            wallet_rebind_cooldown_secs: 0,
        },
        &test_meta(&env),
        &Some(OracleConfig {
            oracle_contract: oracle_id,
            price_asset: Some(Symbol::new(&env, "NGN")),
            stellar_asset: None,
            max_age_secs: MAX_QUOTE_AGE,
            denominated_amount,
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

    World {
        env,
        contract,
        token,
        token_admin: token_admin_client,
        buyer,
        cooperative,
        warehouse,
        total_amount: TOTAL_AMOUNT,
        issuer: Some(issuer),
    }
}

// -- state builders -------------------------------------------------------

fn draft_with_allocation() -> World {
    let w = plain_world();
    invoke(Call::SetAllocation, &w).unwrap();
    w
}

/// The other side of #277's boundary: still `Draft`, but the delivery window
/// `initialize` started has strictly passed, so `lock` is no longer possible.
fn draft_after_delivery_deadline() -> World {
    let w = plain_world();
    let deadline = w.contract.get_commitment().delivery_deadline;
    w.set_time(deadline + 1);
    w
}

fn locked() -> World {
    let w = plain_world();
    w.contract.lock();
    w
}

fn locked_at_delivery_deadline() -> World {
    let w = locked();
    let deadline = w.contract.get_commitment().delivery_deadline;
    w.set_time(deadline);
    w
}

fn locked_after_delivery_deadline() -> World {
    let w = locked();
    let deadline = w.contract.get_commitment().delivery_deadline;
    w.set_time(deadline + 1);
    w
}

fn advance1_open() -> World {
    let w = locked();
    w.contract.release_advance_1();
    w
}

/// The tranche clock starts at 0 and the window is `WINDOW`, so this is
/// the "before the deadline" side of the boundary.
fn advance1_before_deadline() -> World {
    advance1_open()
}

fn advance1_at_deadline() -> World {
    let w = advance1_open();
    let deadline = w.contract.get_commitment().advance1_deadline;
    w.set_time(deadline);
    w
}

fn advance1_after_deadline() -> World {
    let w = advance1_open();
    let deadline = w.contract.get_commitment().advance1_deadline;
    w.set_time(deadline + 1);
    w
}

fn checkpoint() -> World {
    let w = advance1_open();
    w.contract.mark_checkpoint();
    w
}

fn advance2_open() -> World {
    let w = checkpoint();
    w.contract.release_advance_2();
    let deadline = w.contract.get_commitment().advance2_deadline;
    w.set_time(deadline - 1);
    w
}

fn advance2_at_deadline() -> World {
    let w = checkpoint();
    w.contract.release_advance_2();
    let deadline = w.contract.get_commitment().advance2_deadline;
    w.set_time(deadline);
    w
}

fn advance2_after_deadline() -> World {
    let w = checkpoint();
    w.contract.release_advance_2();
    let deadline = w.contract.get_commitment().advance2_deadline;
    w.set_time(deadline + 1);
    w
}

fn ready_unfunded() -> World {
    // Same state as `drive_to_remainder_funded`, minus the payment itself,
    // so the funding window is genuinely open rather than already consumed.
    let w = plain_world();
    w.contract.lock();
    w.contract.release_advance_1();
    w.contract.claim_advance_1();
    w.contract.mark_checkpoint();
    w.contract.release_advance_2();
    w.contract.claim_advance_2();
    w.contract.ready_for_delivery();
    w
}

fn ready_before_remainder_deadline() -> World {
    ready_unfunded()
}

fn ready_at_remainder_deadline() -> World {
    let w = ready_unfunded();
    let deadline = w.contract.get_commitment().remainder_deadline;
    w.set_time(deadline);
    w
}

fn ready_after_remainder_deadline() -> World {
    let w = ready_unfunded();
    let deadline = w.contract.get_commitment().remainder_deadline;
    w.set_time(deadline + 1);
    w
}

fn ready_funded() -> World {
    let w = ready_unfunded();
    w.contract.fund_remainder();
    w
}

fn delivered() -> World {
    let w = plain_world();
    w.drive_to_delivered();
    w
}

fn delivered_with_unresolved_tranches() -> World {
    let w = plain_world();
    w.contract.lock();
    w.contract.release_advance_1();
    w.contract.mark_checkpoint();
    w.contract.release_advance_2();
    let tranche_deadline = w.contract.get_commitment().advance1_deadline;
    w.set_time(tranche_deadline + 1);
    w.contract.ready_for_delivery();
    w.contract.fund_remainder();
    w.contract.confirm_delivery(&CONTRACTED_QUANTITY, &0);
    w
}

fn settled() -> World {
    let w = delivered();
    w.contract.settle();
    w
}

fn cancelled() -> World {
    let w = plain_world();
    w.contract.cancel();
    w
}

fn defaulted() -> World {
    let w = ready_after_remainder_deadline();
    w.contract.expire_remainder_window();
    w
}

fn forfeited() -> World {
    let w = locked();
    let deadline = w.contract.get_commitment().delivery_deadline;
    w.set_time(deadline + 1);
    w.contract.reclaim_on_nondelivery();
    w
}

fn disputed() -> World {
    let w = locked();
    w.contract.flag_dispute(&w.buyer.clone(), &None, &None);
    w
}

fn settled_by_split() -> World {
    let w = disputed();
    w.contract.resolve_dispute_split(&5_000);
    w
}

fn disputed_before_deadline() -> World {
    disputed()
}

fn disputed_at_deadline() -> World {
    let w = disputed();
    let deadline = w.contract.get_commitment().dispute_deadline;
    w.set_time(deadline);
    w
}

fn disputed_after_deadline() -> World {
    let w = disputed();
    let deadline = w.contract.get_commitment().dispute_deadline;
    w.set_time(deadline + 1);
    w
}

fn disputed_with_arbiter_at_negotiation_deadline() -> World {
    let w = locked();
    let arbiter = Address::generate(&w.env);
    w.contract.configure_arbiter(&EscalationConfig {
        arbiter,
        negotiation_window_secs: 3_600,
    });
    w.contract
        .flag_dispute_with_reason(&w.buyer.clone(), &DisputeReason::NonDelivery);
    let deadline = w
        .contract
        .get_dispute_context()
        .unwrap()
        .escalation_deadline;
    w.set_time(deadline);
    w
}

fn disputed_with_arbiter_after_negotiation_deadline() -> World {
    let w = disputed_with_arbiter_at_negotiation_deadline();
    let deadline = w
        .contract
        .get_dispute_context()
        .unwrap()
        .escalation_deadline;
    w.set_time(deadline + 1);
    w
}

fn disputed_with_arbiter_already_escalated() -> World {
    let w = disputed_with_arbiter_after_negotiation_deadline();
    w.contract.escalate_dispute();
    w
}

// -- arbiter panel fixtures (#442): a 1-of-1 panel, so one vote decides --

const PANEL_VOTE: PanelVote = PanelVote {
    outcome: RulingOutcome::CancelAndRefund,
    coop_bps: 0,
};

fn panel_config(env: &Env) -> PanelConfig {
    PanelConfig {
        arbiters: Vec::from_array(env, [Address::generate(env)]),
        threshold: 1,
        negotiation_window_secs: 3_600,
        commit_window_secs: 3_600,
        reveal_window_secs: 3_600,
    }
}

fn panel_arbiter(w: &World) -> Address {
    match w.contract.get_panel_config() {
        Some(cfg) => cfg.arbiters.get_unchecked(0),
        None => Address::generate(&w.env),
    }
}

fn panel_hash(w: &World, arbiter: &Address) -> BytesN<32> {
    panel_commitment(
        &w.env,
        &w.contract.address,
        arbiter,
        w.contract
            .get_panel_state()
            .map_or(0, |s| s.commit_deadline),
        PANEL_VOTE,
        &BytesN::from_array(&w.env, &[9u8; 32]),
    )
}

fn panel_commit_open() -> World {
    let w = plain_world();
    w.contract.configure_arbiter_panel(&panel_config(&w.env));
    w.contract.lock();
    w.contract.flag_dispute(&w.buyer, &None, &None);
    w.set_time(w.contract.get_panel_state().unwrap().commit_opens + 1);
    w
}

fn panel_reveal_open() -> World {
    let w = panel_commit_open();
    let arbiter = panel_arbiter(&w);
    w.contract
        .commit_panel_vote(&arbiter, &panel_hash(&w, &arbiter));
    w.set_time(w.contract.get_panel_state().unwrap().commit_deadline + 1);
    w
}

fn panel_ruling_reached() -> World {
    let w = panel_reveal_open();
    w.contract.reveal_panel_vote(
        &panel_arbiter(&w),
        &PANEL_VOTE,
        &BytesN::from_array(&w.env, &[9u8; 32]),
    );
    // Past the dispute deadline too: the timeout must not be advertised.
    w.set_time(w.contract.get_commitment().dispute_deadline + 1);
    w
}

/// The rows every open dispute advertises, then `extra`.
fn disputed_rows(w: &World, extra: &[Action]) -> Vec<Action> {
    let mut rows = std::vec![
        act(&w.env, "set_buyer_approval", AuthParty::Cooperative, none(),),
        act(&w.env, "add_evidence", AuthParty::AnyNamedParty, none()),
        act(&w.env, "resolve_dispute", AuthParty::AllParties, none()),
        act(
            &w.env,
            "resolve_dispute_split",
            AuthParty::BuyerAndCooperative,
            none(),
        ),
    ];
    rows.extend_from_slice(extra);
    list(w, &rows)
}

fn oracle_delivered(denominated_amount: i128) -> World {
    let w = oracle_world(denominated_amount);
    w.drive_to_delivered();
    w
}

fn oracle_shortfall_before_deadline() -> World {
    let w = oracle_delivered(DENOMINATED_WITH_SHORTFALL);
    w.contract.resolve_fx_shortfall();
    let deadline = w.contract.get_commitment().fx_shortfall_deadline;
    assert!(deadline > 0);
    w.set_time(deadline - 1);
    w
}

fn oracle_shortfall_at_deadline() -> World {
    let w = oracle_delivered(DENOMINATED_WITH_SHORTFALL);
    w.contract.resolve_fx_shortfall();
    let deadline = w.contract.get_commitment().fx_shortfall_deadline;
    assert!(deadline > 0);
    w.set_time(deadline);
    w
}

fn oracle_shortfall_after_deadline() -> World {
    let w = oracle_delivered(DENOMINATED_WITH_SHORTFALL);
    w.contract.resolve_fx_shortfall();
    let deadline = w.contract.get_commitment().fx_shortfall_deadline;
    w.set_time(deadline + 1);
    w
}

fn oracle_no_shortfall_resolved() -> World {
    let w = oracle_delivered(DENOMINATED_NO_SHORTFALL);
    w.contract.resolve_fx_shortfall();
    assert_eq!(w.contract.get_commitment().fx_shortfall_amount, 0);
    w
}

// -- expected action lists ------------------------------------------------

fn act(env: &Env, function: &str, auth: AuthParty, deadline: ActionDeadline) -> Action {
    Action {
        function: Symbol::new(env, function),
        auth,
        deadline,
    }
}

fn list(w: &World, actions: &[Action]) -> Vec<Action> {
    let mut out = Vec::new(&w.env);
    for action in actions {
        out.push_back(action.clone());
    }
    out
}

fn none() -> ActionDeadline {
    ActionDeadline::None
}

fn at(t: u64) -> ActionDeadline {
    ActionDeadline::Inclusive(t)
}

fn after(t: u64) -> ActionDeadline {
    ActionDeadline::Exclusive(t)
}

/// Advertised wherever the buyer position can still move, and while disputed.
fn push_set_buyer_approval(w: &World, v: &mut Vec<Action>) {
    v.push_back(act(
        &w.env,
        "set_buyer_approval",
        AuthParty::Cooperative,
        none(),
    ));
}

/// `cancel`, `reassign_buyer`, `transfer_buyer` and `reassign_operator` are
/// advertised in every pre-delivery state, with the same auth and no deadline.
fn push_pre_delivery_common(w: &World, v: &mut Vec<Action>) {
    let c = w.contract.get_commitment();
    if c.status != Status::Draft && w.env.ledger().timestamp() <= c.delivery_deadline {
        v.push_back(act(
            &w.env,
            "extend_delivery_deadline",
            AuthParty::BuyerAndCooperative,
            at(c.delivery_deadline),
        ));
    }
    if matches!(
        c.status,
        Status::Locked
            | Status::Advance1Released
            | Status::CheckpointPassed
            | Status::Advance2Released
            | Status::ReadyForDelivery
    ) {
        v.push_back(act(
            &w.env,
            "add_tranche",
            AuthParty::BuyerAndCooperative,
            none(),
        ));
    }
    v.push_back(act(
        &w.env,
        "cancel",
        AuthParty::BuyerAndCooperative,
        none(),
    ));
    v.push_back(act(
        &w.env,
        "cancel_with_unwind",
        AuthParty::BuyerAndCooperative,
        none(),
    ));
    v.push_back(act(
        &w.env,
        "reassign_buyer",
        AuthParty::BuyerCooperativeAndNewBuyer,
        none(),
    ));
    push_set_buyer_approval(w, v);
    v.push_back(act(
        &w.env,
        "transfer_buyer",
        AuthParty::BuyerAndNewBuyer,
        none(),
    ));
    v.push_back(act(
        &w.env,
        "reassign_operator",
        AuthParty::BuyerCooperativeAndNewOperator,
        none(),
    ));
    if w.contract.get_escalation_config().is_none() {
        v.push_back(act(
            &w.env,
            "configure_arbiter",
            AuthParty::BuyerAndCooperative,
            none(),
        ));
    }
}

fn push_flag_dispute_pair(w: &World, v: &mut Vec<Action>) {
    v.push_back(act(
        &w.env,
        "flag_dispute",
        AuthParty::AnyNamedParty,
        none(),
    ));
    v.push_back(act(
        &w.env,
        "flag_dispute_with_reason",
        AuthParty::AnyNamedParty,
        none(),
    ));
}

// -- call dispatch --------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Call {
    SetAllocation,
    SetCover,
    Lock,
    Release1,
    Claim1,
    Reclaim1,
    MarkCheckpoint,
    Release2,
    Claim2,
    Reclaim2,
    AddTranche,
    Ready,
    FundRemainder,
    ExpireRemainder,
    ReclaimNondelivery,
    ConfirmDelivery,
    ConfirmDeliveryWithEvidence,
    Settle,
    ResolveFx,
    RefreshFx,
    FundFx,
    ExpireFx,
    Cancel,
    CancelWithUnwind,
    ExpireDraft,
    FundFloorTopup,
    ExpireFloorTopup,
    Reassign,
    ReassignOperator,
    SetBuyerApproval,
    TransferBuyer,
    ConfigureArbiter,
    FlagDispute,
    FlagDisputeWithReason,
    AddEvidence,
    ResolveDispute,
    ResolveDisputeSplit,
    ExpireDispute,
    EscalateDispute,
    ArbiterRule,
    ConfigurePanel,
    CommitVote,
    RevealVote,
    TallyPanel,
    ConfigureArbitration,
    ConfigureYield,
    AssignReceivable,
    RevokeReceivable,
    RetryWithdrawal,
    ConfigureDepegBreaker,
    CheckPeg,
}

impl Call {
    fn name(self) -> &'static str {
        match self {
            Call::SetAllocation => "set_allocation",
            Call::SetCover => "set_cover",
            Call::Lock => "lock",
            Call::Release1 => "release_advance_1",
            Call::Claim1 => "claim_advance_1",
            Call::Reclaim1 => "reclaim_advance_1",
            Call::MarkCheckpoint => "mark_checkpoint",
            Call::Release2 => "release_advance_2",
            Call::Claim2 => "claim_advance_2",
            Call::Reclaim2 => "reclaim_advance_2",
            Call::AddTranche => "add_tranche",
            Call::Ready => "ready_for_delivery",
            Call::FundRemainder => "fund_remainder",
            Call::ExpireRemainder => "expire_remainder_window",
            Call::ReclaimNondelivery => "reclaim_on_nondelivery",
            Call::ConfirmDelivery => "confirm_delivery",
            Call::ConfirmDeliveryWithEvidence => "confirm_delivery_with_evidence",
            Call::Settle => "settle",
            Call::ResolveFx => "resolve_fx_shortfall",
            Call::RefreshFx => "refresh_fx_quote_status",
            Call::FundFx => "fund_fx_shortfall",
            Call::ExpireFx => "expire_fx_shortfall_window",
            Call::Cancel => "cancel",
            Call::CancelWithUnwind => "cancel_with_unwind",
            Call::ExpireDraft => "expire_draft",
            Call::FundFloorTopup => "fund_floor_topup",
            Call::ExpireFloorTopup => "expire_floor_topup_window",
            Call::Reassign => "reassign_buyer",
            Call::ReassignOperator => "reassign_operator",
            Call::SetBuyerApproval => "set_buyer_approval",
            Call::TransferBuyer => "transfer_buyer",
            Call::ConfigureArbiter => "configure_arbiter",
            Call::FlagDispute => "flag_dispute",
            Call::FlagDisputeWithReason => "flag_dispute_with_reason",
            Call::AddEvidence => "add_evidence",
            Call::ResolveDispute => "resolve_dispute",
            Call::ResolveDisputeSplit => "resolve_dispute_split",
            Call::ExpireDispute => "expire_dispute_window",
            Call::EscalateDispute => "escalate_dispute",
            Call::ArbiterRule => "arbiter_rule",
            Call::ConfigurePanel => "configure_arbiter_panel",
            Call::CommitVote => "commit_panel_vote",
            Call::RevealVote => "reveal_panel_vote",
            Call::TallyPanel => "tally_panel",
            Call::ConfigureArbitration => "configure_arbitration",
            Call::ConfigureYield => "configure_yield",
            Call::AssignReceivable => "assign_receivable",
            Call::RevokeReceivable => "revoke_receivable",
            Call::RetryWithdrawal => "retry_withdrawal",
            Call::ConfigureDepegBreaker => "configure_depeg_breaker",
            Call::CheckPeg => "check_peg",
        }
    }
}

/// `try_*` on a `Result<_, Error>` contract method returns
/// `Ok(Ok(value))` on success and `Err(Ok(Error::X))` on a contract error;
/// the two other arms are SDK conversion/host failures, not state-machine
/// outcomes.
fn outcome<T>(
    result: Result<Result<T, ConversionError>, Result<Error, InvokeError>>,
) -> Result<T, Error> {
    match result {
        Ok(Ok(value)) => Ok(value),
        Ok(Err(e)) => panic!("unexpected SDK conversion error: {e:?}"),
        Err(Ok(e)) => Err(e),
        Err(Err(e)) => panic!("unexpected host-level invocation error: {e:?}"),
    }
}

fn invoke(call: Call, w: &World) -> Result<(), Error> {
    match call {
        Call::SetAllocation => {
            let member = AllocationMember {
                member_hash: BytesN::from_array(&w.env, &[7u8; 32]),
                share_bps: 10_000,
            };
            outcome(
                w.contract
                    .try_set_allocation(&Vec::from_array(&w.env, [member])),
            )
        }
        Call::Lock => outcome(w.contract.try_lock()),
        Call::Release1 => outcome(w.contract.try_release_advance_1()),
        Call::Claim1 => outcome(w.contract.try_claim_advance_1()),
        Call::Reclaim1 => outcome(w.contract.try_reclaim_advance_1()),
        Call::MarkCheckpoint => outcome(w.contract.try_mark_checkpoint()),
        Call::Release2 => outcome(w.contract.try_release_advance_2()),
        Call::Claim2 => outcome(w.contract.try_claim_advance_2()),
        Call::Reclaim2 => outcome(w.contract.try_reclaim_advance_2()),
        Call::AddTranche => outcome(w.contract.try_add_tranche(&100, &WINDOW)).map(|_| ()),
        Call::Ready => outcome(w.contract.try_ready_for_delivery()),
        Call::FundRemainder => outcome(w.contract.try_fund_remainder()),
        Call::ExpireRemainder => outcome(w.contract.try_expire_remainder_window()),
        Call::ReclaimNondelivery => outcome(w.contract.try_reclaim_on_nondelivery()),
        Call::ConfirmDelivery => outcome(w.contract.try_confirm_delivery(&CONTRACTED_QUANTITY, &0)),
        Call::ConfirmDeliveryWithEvidence => {
            outcome(w.contract.try_confirm_delivery_with_evidence(
                &CONTRACTED_QUANTITY,
                &0,
                &DeliveryEvidence {
                    moisture_bp: 1_250,
                    aflatoxin_ppb: 4,
                    evidence_hash: BytesN::from_array(&w.env, &[0xAB; 32]),
                },
            ))
        }
        Call::Settle => outcome(w.contract.try_settle()),
        Call::ResolveFx => outcome(w.contract.try_resolve_fx_shortfall()),
        Call::RefreshFx => outcome(w.contract.try_refresh_fx_quote_status()),
        Call::FundFx => outcome(w.contract.try_fund_fx_shortfall()),
        Call::ExpireFx => outcome(w.contract.try_expire_fx_shortfall_window()),
        Call::Cancel => outcome(w.contract.try_cancel()),
        Call::CancelWithUnwind => outcome(
            w.contract
                .try_cancel_with_unwind(&harvestlock_escrow::UnwindTerms::Forgiven),
        ),
        Call::ExpireDraft => outcome(w.contract.try_expire_draft()),
        Call::FundFloorTopup => outcome(w.contract.try_fund_floor_topup()),
        Call::ExpireFloorTopup => outcome(w.contract.try_expire_floor_topup_window(&None)),
        Call::Reassign => {
            let new_buyer = Address::generate(&w.env);
            outcome(w.contract.try_reassign_buyer(&new_buyer))
        }
        Call::ReassignOperator => {
            let new_op = Address::generate(&w.env);
            outcome(w.contract.try_reassign_operator(&new_op))
        }
        Call::SetCover => outcome(w.contract.try_set_cover(&None)),
        Call::SetBuyerApproval => {
            let candidate = Address::generate(&w.env);
            outcome(w.contract.try_set_buyer_approval(&candidate, &true))
        }
        Call::TransferBuyer => {
            // An address approved earlier; where approving is no longer
            // legal the transfer must be refused for the status instead.
            let new_buyer = Address::generate(&w.env);
            let _ = w.contract.try_set_buyer_approval(&new_buyer, &true);
            outcome(w.contract.try_transfer_buyer(&new_buyer))
        }
        Call::ConfigureArbiter => outcome(w.contract.try_configure_arbiter(&EscalationConfig {
            arbiter: Address::generate(&w.env),
            negotiation_window_secs: 3_600,
        })),
        Call::FlagDispute => outcome(w.contract.try_flag_dispute(&w.buyer.clone(), &None, &None)),
        Call::FlagDisputeWithReason => outcome(
            w.contract
                .try_flag_dispute_with_reason(&w.buyer.clone(), &DisputeReason::Other),
        ),
        Call::AddEvidence => {
            let hash = BytesN::from_array(&w.env, &[0x11u8; 32]);
            outcome(w.contract.try_add_evidence(&w.buyer.clone(), &hash))
        }
        Call::ResolveDispute => outcome(w.contract.try_resolve_dispute()),
        Call::ResolveDisputeSplit => outcome(w.contract.try_resolve_dispute_split(&5_000)),
        Call::ExpireDispute => outcome(w.contract.try_expire_dispute_window()),
        Call::EscalateDispute => outcome(w.contract.try_escalate_dispute()),
        Call::ArbiterRule => outcome(w.contract.try_arbiter_rule(&RulingOutcome::Resume, &0)),
        Call::ConfigurePanel => outcome(
            w.contract
                .try_configure_arbiter_panel(&panel_config(&w.env)),
        ),
        Call::CommitVote => {
            let arbiter = panel_arbiter(w);
            let hash = panel_hash(w, &arbiter);
            outcome(w.contract.try_commit_panel_vote(&arbiter, &hash))
        }
        Call::RevealVote => outcome(w.contract.try_reveal_panel_vote(
            &panel_arbiter(w),
            &PANEL_VOTE,
            &BytesN::from_array(&w.env, &[9u8; 32]),
        )),
        Call::TallyPanel => outcome(w.contract.try_tally_panel()),
        Call::ConfigureArbitration => {
            let cfg = ArbiterConfig {
                arbiter: Address::generate(&w.env),
                fee_amount: 10_000,
                buyer_fee_bps: 5_000,
                bond_amount: 20_000,
                ruling_window_secs: 86_400,
            };
            outcome(w.contract.try_configure_arbitration(&cfg))
        }
        Call::ConfigureYield => {
            let cfg = YieldConfig {
                pool: Address::generate(&w.env),
                max_utilisation_bps: 10_000,
                recipient: YieldRecipient::Buyer,
                loss_bearer: LossBearer::Buyer,
            };
            outcome(w.contract.try_configure_yield(&cfg))
        }
        Call::AssignReceivable => outcome(
            w.contract
                .try_assign_receivable(&Address::generate(&w.env), &100_000),
        ),
        Call::RevokeReceivable => outcome(w.contract.try_revoke_receivable()),
        Call::RetryWithdrawal => outcome(w.contract.try_retry_withdrawal()),
        Call::ConfigureDepegBreaker => {
            let cfg = DepegConfig {
                oracle_contract: Address::generate(&w.env),
                price_asset: Some(Symbol::new(&w.env, "USDC")),
                stellar_asset: None,
                max_age_secs: 3_600,
                peg_price: 100_000_000_000_000,
                depeg_threshold_bps: 200,
                max_hold_secs: 86_400,
                buyer_loss_share_bps: 5_000,
            };
            outcome(w.contract.try_configure_depeg_breaker(&cfg))
        }
        Call::CheckPeg => outcome(w.contract.try_check_peg()),
    }
}

/// The #429/#432 rows, added on top of each scenario's hand-written list so
/// the pre-existing rows stay exactly as they were: `configure_yield` sits
/// right after `configure_arbitration` (both Draft-only, two-party), and
/// `assign_receivable` closes the list everywhere from `Draft` through
/// `Delivered`. No fixture here configures yield or assigns a receivable, so
/// `revoke_receivable` and `retry_withdrawal` are never advertised. The
/// #417 `configure_depeg_breaker` row follows `configure_yield` for the same
/// reason; no fixture agrees a breaker, so `check_peg` is never advertised.
fn with_yield_and_receivable_rows(w: &World, mut v: Vec<Action>) -> Vec<Action> {
    let status = w.status();
    if status == Status::Draft {
        let at_index = v
            .iter()
            .position(|a| a.function == Symbol::new(&w.env, "configure_arbitration"))
            .expect("Draft always advertises configure_arbitration") as u32;
        v.insert(
            at_index + 1,
            act(
                &w.env,
                "configure_yield",
                AuthParty::BuyerAndCooperative,
                none(),
            ),
        );
        v.insert(
            at_index + 2,
            act(
                &w.env,
                "configure_depeg_breaker",
                AuthParty::BuyerAndCooperative,
                none(),
            ),
        );
    }
    // #442: `configure_arbiter_panel` follows `configure_arbiter`, `Draft` only.
    if status == Status::Draft {
        v.push_back(act(
            &w.env,
            "configure_arbiter_panel",
            AuthParty::BuyerAndCooperative,
            none(),
        ));
    }
    if !matches!(
        status,
        Status::Settled
            | Status::Cancelled
            | Status::Defaulted
            | Status::Forfeited
            | Status::SettledBySplit
            | Status::Disputed
    ) {
        v.push_back(act(
            &w.env,
            "assign_receivable",
            AuthParty::CooperativeAndLender,
            none(),
        ));
    }
    v
}

#[derive(Clone, Copy, Debug)]
struct Absent {
    call: Call,
    error: Error,
}

const fn absent(call: Call, error: Error) -> Absent {
    Absent { call, error }
}

// -- the table ------------------------------------------------------------

type Setup = fn() -> World;
type Expected = fn(&World) -> Vec<Action>;

struct Scenario {
    name: &'static str,
    setup: Setup,
    expected: Expected,
    advertised: std::vec::Vec<Call>,
    absent: std::vec::Vec<Absent>,
}

fn scenarios() -> std::vec::Vec<Scenario> {
    vec![
        Scenario {
            name: "Draft",
            setup: plain_world,
            expected: |w| {
                let mut v = Vec::new(&w.env);
                v.push_back(act(
                    &w.env,
                    "set_allocation",
                    AuthParty::Cooperative,
                    none(),
                ));
                v.push_back(act(
                    &w.env,
                    "set_cover",
                    AuthParty::BuyerAndCooperative,
                    none(),
                ));
                v.push_back(act(
                    &w.env,
                    "configure_arbitration",
                    AuthParty::BuyerAndCooperative,
                    none(),
                ));
                // #277: `lock` stops being legal once the delivery window
                // that `initialize` started is over, so the advertised bound
                // is that window's end, not "no deadline".
                v.push_back(act(
                    &w.env,
                    "lock",
                    AuthParty::Buyer,
                    at(w.contract.get_commitment().delivery_deadline),
                ));
                push_pre_delivery_common(w, &mut v);
                v
            },
            advertised: vec![
                Call::SetCover,
                Call::SetAllocation,
                Call::ConfigureArbitration,
                Call::ConfigureYield,
                Call::ConfigureDepegBreaker,
                Call::Lock,
                Call::Cancel,
                Call::Reassign,
                Call::ReassignOperator,
                Call::SetBuyerApproval,
                Call::TransferBuyer,
                Call::AssignReceivable,
            ],
            absent: vec![
                absent(Call::RevokeReceivable, Error::ReceivableNotAssigned),
                absent(Call::RetryWithdrawal, Error::YieldNotConfigured),
                absent(Call::Claim1, Error::NotYetOpened),
                absent(Call::FlagDispute, Error::InvalidState),
                absent(Call::FundRemainder, Error::InvalidState),
                absent(Call::ReclaimNondelivery, Error::InvalidState),
                absent(Call::Settle, Error::InvalidState),
            ],
        },
        Scenario {
            name: "Draft with allocation already recorded",
            setup: draft_with_allocation,
            expected: |w| {
                let mut v = Vec::new(&w.env);
                v.push_back(act(
                    &w.env,
                    "set_cover",
                    AuthParty::BuyerAndCooperative,
                    none(),
                ));
                v.push_back(act(
                    &w.env,
                    "configure_arbitration",
                    AuthParty::BuyerAndCooperative,
                    none(),
                ));
                v.push_back(act(
                    &w.env,
                    "lock",
                    AuthParty::Buyer,
                    at(w.contract.get_commitment().delivery_deadline),
                ));
                push_pre_delivery_common(w, &mut v);
                v
            },
            advertised: vec![
                Call::SetCover,
                Call::ConfigureArbitration,
                Call::Lock,
                Call::Cancel,
                Call::Reassign,
                Call::ReassignOperator,
                Call::SetBuyerApproval,
                Call::TransferBuyer,
            ],
            absent: vec![
                absent(Call::SetAllocation, Error::AllocationAlreadySet),
                absent(Call::Release1, Error::InvalidState),
                absent(Call::FlagDispute, Error::InvalidState),
            ],
        },
        Scenario {
            name: "Draft, after the overall delivery deadline",
            setup: draft_after_delivery_deadline,
            expected: |w| {
                let mut v = Vec::new(&w.env);
                v.push_back(act(
                    &w.env,
                    "set_allocation",
                    AuthParty::Cooperative,
                    none(),
                ));
                v.push_back(act(
                    &w.env,
                    "set_cover",
                    AuthParty::BuyerAndCooperative,
                    none(),
                ));
                v.push_back(act(
                    &w.env,
                    "configure_arbitration",
                    AuthParty::BuyerAndCooperative,
                    none(),
                ));
                push_pre_delivery_common(w, &mut v);
                v
            },
            advertised: vec![
                Call::SetCover,
                Call::SetAllocation,
                Call::ConfigureArbitration,
                Call::Cancel,
                Call::Reassign,
            ],
            absent: vec![
                absent(Call::Lock, Error::LockAfterDeliveryDeadline),
                absent(Call::ReclaimNondelivery, Error::InvalidState),
            ],
        },
        Scenario {
            name: "Locked",
            setup: locked,
            expected: |w| {
                let mut v = Vec::new(&w.env);
                v.push_back(act(&w.env, "release_advance_1", AuthParty::Anyone, none()));
                push_pre_delivery_common(w, &mut v);
                push_flag_dispute_pair(w, &mut v);
                v
            },
            advertised: vec![
                Call::Release1,
                Call::Cancel,
                Call::Reassign,
                Call::ReassignOperator,
                Call::SetBuyerApproval,
                Call::TransferBuyer,
                Call::FlagDispute,
            ],
            absent: vec![
                absent(Call::SetAllocation, Error::InvalidState),
                absent(Call::Claim1, Error::NotYetOpened),
                absent(Call::Release2, Error::InvalidState),
                absent(Call::ReclaimNondelivery, Error::DeliveryDeadlineNotPassed),
                absent(Call::SetCover, Error::InvalidState),
                absent(Call::FundRemainder, Error::InvalidState),
            ],
        },
        Scenario {
            name: "Locked, at the overall delivery deadline",
            setup: locked_at_delivery_deadline,
            expected: |w| {
                let mut v = Vec::new(&w.env);
                v.push_back(act(&w.env, "release_advance_1", AuthParty::Anyone, none()));
                push_pre_delivery_common(w, &mut v);
                push_flag_dispute_pair(w, &mut v);
                v
            },
            advertised: vec![
                Call::Release1,
                Call::Cancel,
                Call::Reassign,
                Call::ReassignOperator,
                Call::SetBuyerApproval,
                Call::TransferBuyer,
                Call::FlagDispute,
            ],
            absent: vec![
                absent(Call::ReclaimNondelivery, Error::DeliveryDeadlineNotPassed),
                absent(Call::SetAllocation, Error::InvalidState),
                absent(Call::Claim1, Error::NotYetOpened),
            ],
        },
        Scenario {
            name: "Locked, one tick past the overall delivery deadline",
            setup: locked_after_delivery_deadline,
            expected: |w| {
                let c = w.contract.get_commitment();
                let mut v = Vec::new(&w.env);
                v.push_back(act(&w.env, "release_advance_1", AuthParty::Anyone, none()));
                v.push_back(act(
                    &w.env,
                    "reclaim_on_nondelivery",
                    AuthParty::Buyer,
                    after(c.delivery_deadline),
                ));
                push_pre_delivery_common(w, &mut v);
                push_flag_dispute_pair(w, &mut v);
                v
            },
            advertised: vec![
                Call::Release1,
                Call::ReclaimNondelivery,
                Call::Cancel,
                Call::Reassign,
                Call::ReassignOperator,
                Call::SetBuyerApproval,
                Call::TransferBuyer,
                Call::FlagDispute,
            ],
            absent: vec![
                absent(Call::Lock, Error::InvalidState),
                absent(Call::Claim1, Error::NotYetOpened),
                absent(Call::Settle, Error::InvalidState),
            ],
        },
        Scenario {
            name: "Advance1Released, before the claim deadline",
            setup: advance1_before_deadline,
            expected: |w| {
                let c = w.contract.get_commitment();
                let mut v = Vec::new(&w.env);
                v.push_back(act(
                    &w.env,
                    "claim_advance_1",
                    AuthParty::Cooperative,
                    at(c.advance1_deadline),
                ));
                v.push_back(act(
                    &w.env,
                    "mark_checkpoint",
                    AuthParty::WarehouseOperator,
                    none(),
                ));
                push_pre_delivery_common(w, &mut v);
                push_flag_dispute_pair(w, &mut v);
                v
            },
            advertised: vec![
                Call::Claim1,
                Call::MarkCheckpoint,
                Call::Cancel,
                Call::Reassign,
                Call::ReassignOperator,
                Call::SetBuyerApproval,
                Call::TransferBuyer,
                Call::FlagDispute,
            ],
            absent: vec![
                absent(Call::Reclaim1, Error::ClaimWindowNotPassed),
                absent(Call::Release1, Error::InvalidState),
                absent(Call::ReclaimNondelivery, Error::DeliveryDeadlineNotPassed),
            ],
        },
        Scenario {
            name: "Advance1Released, at the claim deadline",
            setup: advance1_at_deadline,
            expected: |w| {
                let c = w.contract.get_commitment();
                let mut v = Vec::new(&w.env);
                v.push_back(act(
                    &w.env,
                    "claim_advance_1",
                    AuthParty::Cooperative,
                    at(c.advance1_deadline),
                ));
                v.push_back(act(
                    &w.env,
                    "mark_checkpoint",
                    AuthParty::WarehouseOperator,
                    none(),
                ));
                push_pre_delivery_common(w, &mut v);
                push_flag_dispute_pair(w, &mut v);
                v
            },
            advertised: vec![
                Call::Claim1,
                Call::MarkCheckpoint,
                Call::Cancel,
                Call::Reassign,
                Call::ReassignOperator,
                Call::SetBuyerApproval,
                Call::TransferBuyer,
                Call::FlagDispute,
            ],
            absent: vec![
                absent(Call::Reclaim1, Error::ClaimWindowNotPassed),
                absent(Call::Release1, Error::InvalidState),
                absent(Call::Claim2, Error::NotYetOpened),
                absent(Call::FundRemainder, Error::InvalidState),
            ],
        },
        Scenario {
            name: "Advance1Released, one tick past the claim deadline",
            setup: advance1_after_deadline,
            expected: |w| {
                let c = w.contract.get_commitment();
                let mut v = Vec::new(&w.env);
                v.push_back(act(
                    &w.env,
                    "reclaim_advance_1",
                    AuthParty::Buyer,
                    after(c.advance1_deadline),
                ));
                v.push_back(act(
                    &w.env,
                    "mark_checkpoint",
                    AuthParty::WarehouseOperator,
                    none(),
                ));
                push_pre_delivery_common(w, &mut v);
                push_flag_dispute_pair(w, &mut v);
                v
            },
            advertised: vec![
                Call::Reclaim1,
                Call::MarkCheckpoint,
                Call::Cancel,
                Call::Reassign,
                Call::ReassignOperator,
                Call::SetBuyerApproval,
                Call::TransferBuyer,
                Call::FlagDispute,
            ],
            absent: vec![
                absent(Call::Claim1, Error::ClaimWindowPassed),
                absent(Call::Release1, Error::InvalidState),
                absent(Call::Reclaim2, Error::NotYetOpened),
                absent(Call::FundRemainder, Error::InvalidState),
            ],
        },
        Scenario {
            name: "CheckpointPassed, tranche 1 still claimable",
            setup: checkpoint,
            expected: |w| {
                let c = w.contract.get_commitment();
                let mut v = Vec::new(&w.env);
                v.push_back(act(
                    &w.env,
                    "claim_advance_1",
                    AuthParty::Cooperative,
                    at(c.advance1_deadline),
                ));
                v.push_back(act(&w.env, "release_advance_2", AuthParty::Anyone, none()));
                push_pre_delivery_common(w, &mut v);
                push_flag_dispute_pair(w, &mut v);
                v
            },
            advertised: vec![
                Call::Claim1,
                Call::Release2,
                Call::Cancel,
                Call::Reassign,
                Call::ReassignOperator,
                Call::SetBuyerApproval,
                Call::TransferBuyer,
                Call::FlagDispute,
            ],
            absent: vec![
                absent(Call::MarkCheckpoint, Error::InvalidState),
                absent(Call::Reclaim1, Error::ClaimWindowNotPassed),
                absent(Call::Release1, Error::InvalidState),
                absent(Call::Claim2, Error::NotYetOpened),
            ],
        },
        Scenario {
            name: "Advance2Released, both claim windows open",
            setup: advance2_open,
            expected: |w| {
                let c = w.contract.get_commitment();
                let mut v = Vec::new(&w.env);
                v.push_back(act(
                    &w.env,
                    "claim_advance_1",
                    AuthParty::Cooperative,
                    at(c.advance1_deadline),
                ));
                v.push_back(act(
                    &w.env,
                    "claim_advance_2",
                    AuthParty::Cooperative,
                    at(c.advance2_deadline),
                ));
                v.push_back(act(
                    &w.env,
                    "ready_for_delivery",
                    AuthParty::Cooperative,
                    none(),
                ));
                push_pre_delivery_common(w, &mut v);
                push_flag_dispute_pair(w, &mut v);
                v
            },
            advertised: vec![
                Call::Claim1,
                Call::Claim2,
                Call::Ready,
                Call::Cancel,
                Call::Reassign,
                Call::ReassignOperator,
                Call::SetBuyerApproval,
                Call::TransferBuyer,
                Call::FlagDispute,
            ],
            absent: vec![
                absent(Call::Reclaim1, Error::ClaimWindowNotPassed),
                absent(Call::Reclaim2, Error::ClaimWindowNotPassed),
                absent(Call::MarkCheckpoint, Error::InvalidState),
                absent(Call::Release1, Error::InvalidState),
                absent(Call::Release2, Error::InvalidState),
            ],
        },
        Scenario {
            name: "Advance2Released, at the tranche-2 claim deadline",
            setup: advance2_at_deadline,
            expected: |w| {
                let c = w.contract.get_commitment();
                let mut v = Vec::new(&w.env);
                v.push_back(act(
                    &w.env,
                    "claim_advance_1",
                    AuthParty::Cooperative,
                    at(c.advance1_deadline),
                ));
                v.push_back(act(
                    &w.env,
                    "claim_advance_2",
                    AuthParty::Cooperative,
                    at(c.advance2_deadline),
                ));
                v.push_back(act(
                    &w.env,
                    "ready_for_delivery",
                    AuthParty::Cooperative,
                    none(),
                ));
                push_pre_delivery_common(w, &mut v);
                push_flag_dispute_pair(w, &mut v);
                v
            },
            advertised: vec![
                Call::Claim1,
                Call::Claim2,
                Call::Ready,
                Call::Cancel,
                Call::Reassign,
                Call::ReassignOperator,
                Call::SetBuyerApproval,
                Call::TransferBuyer,
                Call::FlagDispute,
            ],
            absent: vec![
                absent(Call::Reclaim1, Error::ClaimWindowNotPassed),
                absent(Call::Reclaim2, Error::ClaimWindowNotPassed),
                absent(Call::Release2, Error::InvalidState),
            ],
        },
        Scenario {
            name: "Advance2Released, one tick past the tranche-2 claim deadline",
            setup: advance2_after_deadline,
            expected: |w| {
                let c = w.contract.get_commitment();
                let mut v = Vec::new(&w.env);
                v.push_back(act(
                    &w.env,
                    "reclaim_advance_1",
                    AuthParty::Buyer,
                    after(c.advance1_deadline),
                ));
                v.push_back(act(
                    &w.env,
                    "reclaim_advance_2",
                    AuthParty::Buyer,
                    after(c.advance2_deadline),
                ));
                v.push_back(act(
                    &w.env,
                    "ready_for_delivery",
                    AuthParty::Cooperative,
                    none(),
                ));
                push_pre_delivery_common(w, &mut v);
                push_flag_dispute_pair(w, &mut v);
                v
            },
            advertised: vec![
                Call::Reclaim1,
                Call::Reclaim2,
                Call::Ready,
                Call::Cancel,
                Call::Reassign,
                Call::ReassignOperator,
                Call::SetBuyerApproval,
                Call::TransferBuyer,
                Call::FlagDispute,
            ],
            absent: vec![
                absent(Call::Claim1, Error::ClaimWindowPassed),
                absent(Call::Claim2, Error::ClaimWindowPassed),
                absent(Call::MarkCheckpoint, Error::InvalidState),
            ],
        },
        Scenario {
            name: "ReadyForDelivery, unfunded, before the remainder deadline",
            setup: ready_before_remainder_deadline,
            expected: |w| {
                let c = w.contract.get_commitment();
                let mut v = Vec::new(&w.env);
                v.push_back(act(
                    &w.env,
                    "fund_remainder",
                    AuthParty::Buyer,
                    at(c.remainder_deadline),
                ));
                push_pre_delivery_common(w, &mut v);
                push_flag_dispute_pair(w, &mut v);
                v
            },
            advertised: vec![
                Call::FundRemainder,
                Call::Cancel,
                Call::Reassign,
                Call::ReassignOperator,
                Call::SetBuyerApproval,
                Call::TransferBuyer,
                Call::FlagDispute,
            ],
            absent: vec![
                absent(Call::ExpireRemainder, Error::RemainderWindowNotPassed),
                absent(Call::ConfirmDelivery, Error::RemainderNotFunded),
                absent(Call::ConfirmDeliveryWithEvidence, Error::RemainderNotFunded),
                absent(Call::Settle, Error::InvalidState),
            ],
        },
        Scenario {
            name: "ReadyForDelivery, unfunded, at the remainder deadline",
            setup: ready_at_remainder_deadline,
            expected: |w| {
                let c = w.contract.get_commitment();
                let mut v = Vec::new(&w.env);
                v.push_back(act(
                    &w.env,
                    "fund_remainder",
                    AuthParty::Buyer,
                    at(c.remainder_deadline),
                ));
                push_pre_delivery_common(w, &mut v);
                push_flag_dispute_pair(w, &mut v);
                v
            },
            advertised: vec![
                Call::FundRemainder,
                Call::Cancel,
                Call::Reassign,
                Call::ReassignOperator,
                Call::SetBuyerApproval,
                Call::TransferBuyer,
                Call::FlagDispute,
            ],
            absent: vec![
                absent(Call::ExpireRemainder, Error::RemainderWindowNotPassed),
                absent(Call::ConfirmDelivery, Error::RemainderNotFunded),
                absent(Call::ConfirmDeliveryWithEvidence, Error::RemainderNotFunded),
                absent(Call::Settle, Error::InvalidState),
                absent(Call::ReclaimNondelivery, Error::DeliveryDeadlineNotPassed),
            ],
        },
        Scenario {
            name: "ReadyForDelivery, unfunded, one tick past the remainder deadline",
            setup: ready_after_remainder_deadline,
            expected: |w| {
                let c = w.contract.get_commitment();
                let mut v = Vec::new(&w.env);
                v.push_back(act(
                    &w.env,
                    "expire_remainder_window",
                    AuthParty::Anyone,
                    after(c.remainder_deadline),
                ));
                push_pre_delivery_common(w, &mut v);
                push_flag_dispute_pair(w, &mut v);
                v
            },
            advertised: vec![
                Call::ExpireRemainder,
                Call::Cancel,
                Call::Reassign,
                Call::ReassignOperator,
                Call::SetBuyerApproval,
                Call::TransferBuyer,
                Call::FlagDispute,
            ],
            absent: vec![
                absent(Call::FundRemainder, Error::RemainderWindowPassed),
                absent(Call::ConfirmDelivery, Error::RemainderNotFunded),
                absent(Call::ConfirmDeliveryWithEvidence, Error::RemainderNotFunded),
                absent(Call::Settle, Error::InvalidState),
            ],
        },
        Scenario {
            name: "ReadyForDelivery, remainder funded",
            setup: ready_funded,
            expected: |w| {
                let mut v = Vec::new(&w.env);
                v.push_back(act(
                    &w.env,
                    "confirm_delivery",
                    AuthParty::WarehouseOperator,
                    none(),
                ));
                v.push_back(act(
                    &w.env,
                    "confirm_delivery_with_evidence",
                    AuthParty::WarehouseOperator,
                    none(),
                ));
                push_pre_delivery_common(w, &mut v);
                push_flag_dispute_pair(w, &mut v);
                v
            },
            advertised: vec![
                Call::ConfirmDelivery,
                Call::ConfirmDeliveryWithEvidence,
                Call::Cancel,
                Call::Reassign,
                Call::ReassignOperator,
                Call::SetBuyerApproval,
                Call::TransferBuyer,
                Call::FlagDispute,
            ],
            absent: vec![
                absent(Call::FundRemainder, Error::RemainderAlreadyFunded),
                absent(Call::ExpireRemainder, Error::RemainderAlreadyFunded),
                absent(Call::Settle, Error::InvalidState),
                absent(Call::ReclaimNondelivery, Error::DeliveryDeadlineNotPassed),
            ],
        },
        Scenario {
            name: "Delivered, no oracle, tranches resolved",
            setup: delivered,
            expected: |w| {
                list(
                    w,
                    &[
                        act(&w.env, "settle", AuthParty::Anyone, none()),
                        act(
                            &w.env,
                            "configure_arbiter",
                            AuthParty::BuyerAndCooperative,
                            none(),
                        ),
                        act(&w.env, "flag_dispute", AuthParty::AnyNamedParty, none()),
                        act(
                            &w.env,
                            "flag_dispute_with_reason",
                            AuthParty::AnyNamedParty,
                            none(),
                        ),
                    ],
                )
            },
            advertised: vec![Call::Settle, Call::FlagDispute, Call::AssignReceivable],
            absent: vec![
                absent(Call::ConfigureYield, Error::InvalidState),
                absent(Call::ConfigureDepegBreaker, Error::InvalidState),
                absent(Call::CheckPeg, Error::DepegNotConfigured),
                absent(Call::ResolveFx, Error::OracleNotConfigured),
                absent(Call::RefreshFx, Error::OracleNotConfigured),
                absent(Call::FundFx, Error::FxNotResolved),
                absent(Call::ExpireFx, Error::FxNotResolved),
                absent(Call::Cancel, Error::InvalidState),
                absent(Call::Reassign, Error::InvalidState),
                absent(Call::ReassignOperator, Error::InvalidState),
                absent(Call::SetBuyerApproval, Error::InvalidState),
                absent(Call::TransferBuyer, Error::InvalidState),
            ],
        },
        Scenario {
            name: "Delivered with an unresolved tranche",
            setup: delivered_with_unresolved_tranches,
            expected: |w| {
                let c = w.contract.get_commitment();
                list(
                    w,
                    &[
                        act(
                            &w.env,
                            "reclaim_advance_1",
                            AuthParty::Buyer,
                            after(c.advance1_deadline),
                        ),
                        act(
                            &w.env,
                            "reclaim_advance_2",
                            AuthParty::Buyer,
                            after(c.advance2_deadline),
                        ),
                        act(
                            &w.env,
                            "configure_arbiter",
                            AuthParty::BuyerAndCooperative,
                            none(),
                        ),
                        act(&w.env, "flag_dispute", AuthParty::AnyNamedParty, none()),
                        act(
                            &w.env,
                            "flag_dispute_with_reason",
                            AuthParty::AnyNamedParty,
                            none(),
                        ),
                    ],
                )
            },
            advertised: vec![Call::Reclaim1, Call::Reclaim2, Call::FlagDispute],
            absent: vec![
                absent(Call::Settle, Error::TrancheUnresolved),
                absent(Call::ResolveFx, Error::TrancheUnresolved),
                absent(Call::RefreshFx, Error::OracleNotConfigured),
                absent(Call::FundFx, Error::FxNotResolved),
            ],
        },
        Scenario {
            name: "Settled (terminal)",
            setup: settled,
            expected: |w| list(w, &[]),
            advertised: vec![],
            absent: vec![
                absent(Call::AssignReceivable, Error::InvalidState),
                absent(Call::RetryWithdrawal, Error::YieldNotConfigured),
                absent(Call::Settle, Error::InvalidState),
                absent(Call::FlagDispute, Error::InvalidState),
                absent(Call::Release1, Error::InvalidState),
                absent(Call::FundRemainder, Error::InvalidState),
            ],
        },
        Scenario {
            name: "Cancelled (terminal)",
            setup: cancelled,
            expected: |w| list(w, &[]),
            advertised: vec![],
            absent: vec![
                absent(Call::Lock, Error::InvalidState),
                absent(Call::Cancel, Error::InvalidState),
                absent(Call::FlagDispute, Error::InvalidState),
            ],
        },
        Scenario {
            name: "Defaulted (terminal)",
            setup: defaulted,
            expected: |w| list(w, &[]),
            advertised: vec![],
            absent: vec![
                absent(Call::FundRemainder, Error::InvalidState),
                absent(Call::ExpireRemainder, Error::InvalidState),
                absent(Call::FlagDispute, Error::InvalidState),
            ],
        },
        Scenario {
            name: "Forfeited (terminal)",
            setup: forfeited,
            expected: |w| list(w, &[]),
            advertised: vec![],
            absent: vec![
                absent(Call::ReclaimNondelivery, Error::InvalidState),
                absent(Call::Settle, Error::InvalidState),
                absent(Call::FlagDispute, Error::InvalidState),
            ],
        },
        Scenario {
            name: "SettledBySplit (terminal)",
            setup: settled_by_split,
            expected: |w| list(w, &[]),
            advertised: vec![],
            absent: vec![
                absent(Call::ResolveDispute, Error::InvalidState),
                absent(Call::ResolveDisputeSplit, Error::InvalidState),
                absent(Call::AddEvidence, Error::InvalidState),
                absent(Call::FlagDispute, Error::InvalidState),
            ],
        },
        Scenario {
            name: "Disputed, before the dispute deadline",
            setup: disputed_before_deadline,
            expected: |w| {
                list(
                    w,
                    &[
                        act(&w.env, "set_buyer_approval", AuthParty::Cooperative, none()),
                        act(&w.env, "add_evidence", AuthParty::AnyNamedParty, none()),
                        act(&w.env, "resolve_dispute", AuthParty::AllParties, none()),
                        act(
                            &w.env,
                            "resolve_dispute_split",
                            AuthParty::BuyerAndCooperative,
                            none(),
                        ),
                    ],
                )
            },
            advertised: vec![
                Call::AddEvidence,
                Call::ResolveDispute,
                Call::ResolveDisputeSplit,
            ],
            absent: vec![
                absent(Call::AssignReceivable, Error::InvalidState),
                absent(Call::ExpireDispute, Error::DisputeWindowNotPassed),
                absent(Call::Lock, Error::InvalidState),
                absent(Call::Settle, Error::InvalidState),
            ],
        },
        Scenario {
            name: "Disputed, at the dispute deadline",
            setup: disputed_at_deadline,
            expected: |w| {
                list(
                    w,
                    &[
                        act(&w.env, "set_buyer_approval", AuthParty::Cooperative, none()),
                        act(&w.env, "add_evidence", AuthParty::AnyNamedParty, none()),
                        act(&w.env, "resolve_dispute", AuthParty::AllParties, none()),
                        act(
                            &w.env,
                            "resolve_dispute_split",
                            AuthParty::BuyerAndCooperative,
                            none(),
                        ),
                    ],
                )
            },
            advertised: vec![
                Call::AddEvidence,
                Call::ResolveDispute,
                Call::ResolveDisputeSplit,
            ],
            absent: vec![
                absent(Call::AssignReceivable, Error::InvalidState),
                absent(Call::ExpireDispute, Error::DisputeWindowNotPassed),
                absent(Call::Lock, Error::InvalidState),
                absent(Call::Settle, Error::InvalidState),
                absent(Call::FlagDispute, Error::InvalidState),
            ],
        },
        Scenario {
            name: "Disputed, one tick past the dispute deadline",
            setup: disputed_after_deadline,
            expected: |w| {
                let c = w.contract.get_commitment();
                list(
                    w,
                    &[
                        act(&w.env, "set_buyer_approval", AuthParty::Cooperative, none()),
                        act(&w.env, "add_evidence", AuthParty::AnyNamedParty, none()),
                        act(&w.env, "resolve_dispute", AuthParty::AllParties, none()),
                        act(
                            &w.env,
                            "resolve_dispute_split",
                            AuthParty::BuyerAndCooperative,
                            none(),
                        ),
                        act(
                            &w.env,
                            "expire_dispute_window",
                            AuthParty::Anyone,
                            after(c.dispute_deadline),
                        ),
                    ],
                )
            },
            advertised: vec![
                Call::AddEvidence,
                Call::ResolveDispute,
                Call::ResolveDisputeSplit,
                Call::ExpireDispute,
            ],
            absent: vec![
                absent(Call::Lock, Error::InvalidState),
                absent(Call::Settle, Error::InvalidState),
                absent(Call::FlagDispute, Error::InvalidState),
            ],
        },
        Scenario {
            name: "Disputed with arbiter, at the negotiation deadline",
            setup: disputed_with_arbiter_at_negotiation_deadline,
            expected: |w| {
                list(
                    w,
                    &[
                        act(&w.env, "set_buyer_approval", AuthParty::Cooperative, none()),
                        act(&w.env, "add_evidence", AuthParty::AnyNamedParty, none()),
                        act(&w.env, "resolve_dispute", AuthParty::AllParties, none()),
                        act(
                            &w.env,
                            "resolve_dispute_split",
                            AuthParty::BuyerAndCooperative,
                            none(),
                        ),
                    ],
                )
            },
            advertised: vec![Call::ResolveDispute],
            absent: vec![
                absent(Call::EscalateDispute, Error::NegotiationWindowNotPassed),
                absent(Call::ArbiterRule, Error::NegotiationWindowNotPassed),
                absent(Call::ExpireDispute, Error::DisputeWindowNotPassed),
            ],
        },
        Scenario {
            name: "Disputed with arbiter, one tick past the negotiation deadline",
            setup: disputed_with_arbiter_after_negotiation_deadline,
            expected: |w| {
                let d = w
                    .contract
                    .get_dispute_context()
                    .unwrap()
                    .escalation_deadline;
                list(
                    w,
                    &[
                        act(&w.env, "set_buyer_approval", AuthParty::Cooperative, none()),
                        act(&w.env, "add_evidence", AuthParty::AnyNamedParty, none()),
                        act(&w.env, "resolve_dispute", AuthParty::AllParties, none()),
                        act(
                            &w.env,
                            "resolve_dispute_split",
                            AuthParty::BuyerAndCooperative,
                            none(),
                        ),
                        act(&w.env, "escalate_dispute", AuthParty::Anyone, after(d)),
                        act(&w.env, "arbiter_rule", AuthParty::Arbiter, after(d)),
                    ],
                )
            },
            advertised: vec![
                Call::ResolveDispute,
                Call::EscalateDispute,
                Call::ArbiterRule,
            ],
            absent: vec![absent(Call::ExpireDispute, Error::DisputeWindowNotPassed)],
        },
        Scenario {
            name: "Disputed with arbiter, already escalated",
            setup: disputed_with_arbiter_already_escalated,
            expected: |w| {
                let d = w
                    .contract
                    .get_dispute_context()
                    .unwrap()
                    .escalation_deadline;
                list(
                    w,
                    &[
                        act(&w.env, "set_buyer_approval", AuthParty::Cooperative, none()),
                        act(&w.env, "add_evidence", AuthParty::AnyNamedParty, none()),
                        act(&w.env, "resolve_dispute", AuthParty::AllParties, none()),
                        act(
                            &w.env,
                            "resolve_dispute_split",
                            AuthParty::BuyerAndCooperative,
                            none(),
                        ),
                        act(&w.env, "arbiter_rule", AuthParty::Arbiter, after(d)),
                    ],
                )
            },
            advertised: vec![Call::ResolveDispute, Call::ArbiterRule],
            absent: vec![
                absent(Call::EscalateDispute, Error::DisputeAlreadyEscalated),
                absent(Call::ExpireDispute, Error::DisputeWindowNotPassed),
            ],
        },
        Scenario {
            name: "Disputed with a panel, commit window open",
            setup: panel_commit_open,
            expected: |w| {
                let d = w.contract.get_panel_state().unwrap().commit_deadline;
                disputed_rows(
                    w,
                    &[act(
                        &w.env,
                        "commit_panel_vote",
                        AuthParty::PanelArbiter,
                        at(d),
                    )],
                )
            },
            advertised: vec![Call::ResolveDispute, Call::CommitVote],
            absent: vec![
                absent(Call::RevealVote, Error::PanelRevealNotOpen),
                absent(Call::TallyPanel, Error::PanelVotingOpen),
                absent(Call::ArbiterRule, Error::ArbiterNotConfigured),
                absent(Call::ExpireDispute, Error::DisputeWindowNotPassed),
            ],
        },
        Scenario {
            name: "Disputed with a panel, reveal window open",
            setup: panel_reveal_open,
            expected: |w| {
                let d = w.contract.get_panel_state().unwrap().reveal_deadline;
                disputed_rows(
                    w,
                    &[act(
                        &w.env,
                        "reveal_panel_vote",
                        AuthParty::PanelArbiter,
                        at(d),
                    )],
                )
            },
            advertised: vec![Call::ResolveDispute, Call::RevealVote],
            absent: vec![
                absent(Call::CommitVote, Error::PanelCommitClosed),
                absent(Call::TallyPanel, Error::PanelVotingOpen),
                absent(Call::ExpireDispute, Error::DisputeWindowNotPassed),
            ],
        },
        Scenario {
            name: "Disputed with a panel, ruling reached, dispute deadline passed",
            setup: panel_ruling_reached,
            expected: |w| {
                disputed_rows(w, &[act(&w.env, "tally_panel", AuthParty::Anyone, none())])
            },
            advertised: vec![Call::ResolveDispute, Call::TallyPanel],
            absent: vec![
                absent(Call::CommitVote, Error::PanelCommitClosed),
                absent(Call::RevealVote, Error::PanelRevealClosed),
                absent(Call::ExpireDispute, Error::PanelRulingPending),
                absent(Call::ConfigurePanel, Error::InvalidState),
            ],
        },
        Scenario {
            name: "Delivered with an oracle, FX unresolved",
            setup: || oracle_delivered(DENOMINATED_NO_SHORTFALL),
            expected: |w| {
                list(
                    w,
                    &[
                        act(&w.env, "resolve_fx_shortfall", AuthParty::Anyone, none()),
                        act(
                            &w.env,
                            "replace_oracle_config",
                            AuthParty::BuyerAndCooperative,
                            none(),
                        ),
                        act(&w.env, "refresh_fx_quote_status", AuthParty::Anyone, none()),
                        act(&w.env, "agree_fallback_rate", AuthParty::AllParties, none()),
                        act(
                            &w.env,
                            "configure_arbiter",
                            AuthParty::BuyerAndCooperative,
                            none(),
                        ),
                        act(&w.env, "flag_dispute", AuthParty::AnyNamedParty, none()),
                        act(
                            &w.env,
                            "flag_dispute_with_reason",
                            AuthParty::AnyNamedParty,
                            none(),
                        ),
                    ],
                )
            },
            advertised: vec![Call::ResolveFx, Call::RefreshFx, Call::FlagDispute],
            absent: vec![
                absent(Call::Settle, Error::FxNotResolved),
                absent(Call::FundFx, Error::FxNotResolved),
                absent(Call::ExpireFx, Error::FxNotResolved),
            ],
        },
        Scenario {
            name: "Delivered with a resolved FX shortfall, before the funding deadline",
            setup: oracle_shortfall_before_deadline,
            expected: |w| {
                let c = w.contract.get_commitment();
                list(
                    w,
                    &[
                        act(
                            &w.env,
                            "fund_fx_shortfall",
                            AuthParty::Buyer,
                            at(c.fx_shortfall_deadline),
                        ),
                        act(
                            &w.env,
                            "configure_arbiter",
                            AuthParty::BuyerAndCooperative,
                            none(),
                        ),
                        act(&w.env, "flag_dispute", AuthParty::AnyNamedParty, none()),
                        act(
                            &w.env,
                            "flag_dispute_with_reason",
                            AuthParty::AnyNamedParty,
                            none(),
                        ),
                    ],
                )
            },
            advertised: vec![Call::FundFx, Call::FlagDispute],
            absent: vec![
                absent(Call::Settle, Error::FxShortfallUnfunded),
                absent(Call::ExpireFx, Error::FxShortfallWindowNotPassed),
                absent(Call::ResolveFx, Error::FxAlreadyResolved),
            ],
        },
        Scenario {
            name: "Delivered with a resolved FX shortfall, at the funding deadline",
            setup: oracle_shortfall_at_deadline,
            expected: |w| {
                let c = w.contract.get_commitment();
                list(
                    w,
                    &[
                        act(
                            &w.env,
                            "fund_fx_shortfall",
                            AuthParty::Buyer,
                            at(c.fx_shortfall_deadline),
                        ),
                        act(
                            &w.env,
                            "configure_arbiter",
                            AuthParty::BuyerAndCooperative,
                            none(),
                        ),
                        act(&w.env, "flag_dispute", AuthParty::AnyNamedParty, none()),
                        act(
                            &w.env,
                            "flag_dispute_with_reason",
                            AuthParty::AnyNamedParty,
                            none(),
                        ),
                    ],
                )
            },
            advertised: vec![Call::FundFx, Call::FlagDispute],
            absent: vec![
                absent(Call::Settle, Error::FxShortfallUnfunded),
                absent(Call::ResolveFx, Error::FxAlreadyResolved),
                absent(Call::RefreshFx, Error::FxAlreadyResolved),
                absent(Call::ExpireFx, Error::FxShortfallWindowNotPassed),
            ],
        },
        Scenario {
            name: "Delivered with a resolved FX shortfall, one tick past the deadline",
            setup: oracle_shortfall_after_deadline,
            expected: |w| {
                let c = w.contract.get_commitment();
                list(
                    w,
                    &[
                        act(
                            &w.env,
                            "expire_fx_shortfall_window",
                            AuthParty::Anyone,
                            after(c.fx_shortfall_deadline),
                        ),
                        act(
                            &w.env,
                            "configure_arbiter",
                            AuthParty::BuyerAndCooperative,
                            none(),
                        ),
                        act(&w.env, "flag_dispute", AuthParty::AnyNamedParty, none()),
                        act(
                            &w.env,
                            "flag_dispute_with_reason",
                            AuthParty::AnyNamedParty,
                            none(),
                        ),
                    ],
                )
            },
            advertised: vec![Call::ExpireFx, Call::FlagDispute],
            absent: vec![
                absent(Call::Settle, Error::FxShortfallUnfunded),
                absent(Call::FundFx, Error::FxShortfallWindowPassed),
                absent(Call::ResolveFx, Error::FxAlreadyResolved),
            ],
        },
        Scenario {
            name: "Delivered with FX resolved and no shortfall",
            setup: oracle_no_shortfall_resolved,
            expected: |w| {
                list(
                    w,
                    &[
                        act(&w.env, "settle", AuthParty::Anyone, none()),
                        act(
                            &w.env,
                            "configure_arbiter",
                            AuthParty::BuyerAndCooperative,
                            none(),
                        ),
                        act(&w.env, "flag_dispute", AuthParty::AnyNamedParty, none()),
                        act(
                            &w.env,
                            "flag_dispute_with_reason",
                            AuthParty::AnyNamedParty,
                            none(),
                        ),
                    ],
                )
            },
            advertised: vec![Call::Settle, Call::FlagDispute],
            absent: vec![
                absent(Call::FundFx, Error::NoFxShortfall),
                absent(Call::ExpireFx, Error::NoFxShortfall),
                absent(Call::ResolveFx, Error::FxAlreadyResolved),
                absent(Call::RefreshFx, Error::FxAlreadyResolved),
            ],
        },
    ]
}

#[test]
fn available_actions_table_walks_every_status_and_deadline() {
    for scenario in scenarios() {
        let w = (scenario.setup)();
        assert_eq!(
            w.contract.available_actions(),
            with_yield_and_receivable_rows(&w, (scenario.expected)(&w)),
            "wrong action list for {}",
            scenario.name
        );

        for call in scenario.advertised {
            let w = (scenario.setup)();
            assert_eq!(
                invoke(call, &w),
                Ok(()),
                "{} advertised {}, but the call failed",
                scenario.name,
                call.name()
            );
        }

        for missing in scenario.absent {
            let w = (scenario.setup)();
            assert_eq!(
                invoke(missing.call, &w),
                Err(missing.error),
                "{} did not advertise {}, which should fail with {:?}",
                scenario.name,
                missing.call.name(),
                missing.error
            );
        }
    }
}

/// A future `Status` variant must fail this test until the table grows a
/// row for it — otherwise "every status" quietly stops being true.
#[test]
fn table_covers_every_status() {
    let covered: std::vec::Vec<Status> = scenarios()
        .into_iter()
        .map(|scenario| (scenario.setup)().status())
        .collect();
    for status in [
        Status::Draft,
        Status::Locked,
        Status::Advance1Released,
        Status::CheckpointPassed,
        Status::Advance2Released,
        Status::ReadyForDelivery,
        Status::Delivered,
        Status::Settled,
        Status::Cancelled,
        Status::Defaulted,
        Status::Forfeited,
        Status::Disputed,
        Status::SettledBySplit,
    ] {
        assert!(
            covered.contains(&status),
            "no table row builds a {status:?} commitment"
        );
    }
}

#[test]
fn available_actions_is_empty_before_initialize() {
    let env = test_env();
    let id = env.register(EscrowContract, ());
    let contract = EscrowContractClient::new(&env, &id);
    assert_eq!(contract.available_actions(), Vec::<Action>::new(&env));
}
