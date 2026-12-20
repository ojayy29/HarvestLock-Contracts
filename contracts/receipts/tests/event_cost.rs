//! #409 — what each receipt registry transition costs, its event included.
//!
//! Run with `cargo test -p harvestlock-receipts --test event_cost -- --nocapture`
//! to print one line per transition: CPU instructions and memory bytes on the
//! in-process test host, and the bytes of the events it published. These are
//! deterministic host measurements, not a network fee (`docs/gas-costs.md`
//! explains the difference). `docs/receipts-events.md` records the numbers.
//!
//! The assertions are deliberately loose regression guards: every transition
//! publishes exactly one event from the registry, and no lifecycle event is
//! larger than `LotIssued`, which carries every attribute of the lot.

use harvestlock_receipt_token::ReceiptTokenContract;
use harvestlock_receipts::{ReceiptRegistryContract, ReceiptRegistryContractClient};
use soroban_sdk::testutils::{Address as _, Events as _};
use soroban_sdk::{symbol_short, Address, BytesN, Env, String};

struct Measurement {
    name: &'static str,
    cpu: u64,
    memory: u64,
    event_bytes: u32,
    events: usize,
}

fn measure(env: &Env, registry: &Address, name: &'static str, call: impl FnOnce()) -> Measurement {
    env.cost_estimate().budget().reset_default();
    call();
    let budget = env.cost_estimate().budget();
    let resources = env.cost_estimate().resources();
    Measurement {
        name,
        cpu: budget.cpu_instruction_cost(),
        memory: budget.memory_bytes_cost(),
        event_bytes: resources.contract_events_size_bytes,
        events: env
            .events()
            .all()
            .filter_by_contract(registry)
            .events()
            .len(),
    }
}

#[test]
fn every_transition_publishes_one_event_and_issue_is_the_largest() {
    let env = Env::default();
    env.mock_all_auths();
    let admin = Address::generate(&env);
    let id = env.register(ReceiptRegistryContract, (admin,));
    let r = ReceiptRegistryContractClient::new(&env, &id);
    let operator = Address::generate(&env);
    let depositor = Address::generate(&env);
    let escrow = Address::generate(&env);
    r.set_operator(&operator, &true);
    let evidence = BytesN::from_array(&env, &[9; 32]);
    let issue = |lot: u64| {
        r.issue_lot(
            &operator,
            &lot,
            &depositor,
            &symbol_short!("maize"),
            &10_000,
            &2,
            &1_767_225_600,
            &evidence,
        )
    };

    let mut rows = std::vec::Vec::new();
    rows.push(measure(&env, &id, "issue_lot (LotIssued)", || issue(1)));
    rows.push(measure(&env, &id, "split (LotSplit)", || {
        r.split(&1, &2, &2_500)
    }));
    rows.push(measure(&env, &id, "pledge (LotPledged)", || {
        r.pledge(&depositor, &1, &escrow)
    }));
    rows.push(measure(&env, &id, "release_pledge (LotUnpledged)", || {
        r.release_pledge(&1)
    }));
    r.pledge(&depositor, &1, &escrow);
    rows.push(measure(&env, &id, "deliver (LotDelivered)", || {
        r.deliver(&operator, &1)
    }));
    rows.push(measure(&env, &id, "release (LotReleased)", || {
        r.release(&operator, &2)
    }));
    issue(3);
    let token = env.register(
        ReceiptTokenContract,
        (
            id.clone(),
            3u64,
            String::from_str(&env, "Maize lot 3"),
            String::from_str(&env, "RCPT3"),
        ),
    );
    rows.push(measure(&env, &id, "tokenize (LotTokenized)", || {
        r.tokenize(&3, &token)
    }));
    rows.push(measure(&env, &id, "redeem (LotReleased)", || {
        r.redeem(&depositor, &3)
    }));

    std::println!("transition                      | cpu insns | mem bytes | event bytes");
    for m in &rows {
        std::println!(
            "{:<31} | {:>9} | {:>9} | {:>11}",
            m.name,
            m.cpu,
            m.memory,
            m.event_bytes
        );
    }

    for m in &rows {
        assert_eq!(
            m.events, 1,
            "{} published {} registry events",
            m.name, m.events
        );
    }
    let issued = rows[0].event_bytes;
    // tokenize and redeem also carry the token's mint/burn event, so only
    // the registry-only transitions are compared with LotIssued.
    for m in &rows[1..6] {
        assert!(
            m.event_bytes < issued,
            "{} events ({} bytes) are not smaller than LotIssued ({issued} bytes)",
            m.name,
            m.event_bytes
        );
    }
}
