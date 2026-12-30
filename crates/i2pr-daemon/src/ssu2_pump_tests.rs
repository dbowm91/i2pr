use super::*;
use i2pr_runtime::CancellationToken;
use std::future::Future;
use std::task::{Context, Poll, Waker};
use tokio::sync::{mpsc, watch};
use tokio::time::advance;

#[derive(Debug, Eq, PartialEq)]
enum Event {
    Shutdown,
    Watch(bool),
    Ingress(AuthenticatedRouterTransport, Option<u16>),
    Evaluation,
    Receipt,
    Group,
    Relay,
}

struct Harness {
    turns: PumpTurns,
    token: CancellationToken,
    updates: Option<watch::Sender<u16>>,
    info: watch::Receiver<u16>,
    ssu2_tx: Option<mpsc::Sender<u16>>,
    ssu2_rx: mpsc::Receiver<u16>,
    ntcp2_tx: Option<mpsc::Sender<u16>>,
    ntcp2_rx: mpsc::Receiver<u16>,
    evaluation: Interval,
    receipt: Interval,
    group: Interval,
    relay: Interval,
}

impl Harness {
    fn new() -> Self {
        let (updates, info) = watch::channel(0);
        let (ssu2_tx, ssu2_rx) = mpsc::channel(1);
        let (ntcp2_tx, ntcp2_rx) = mpsc::channel(1);
        let timers = crate::ssu2_timers::Ssu2PumpTimers::new();
        Self {
            turns: PumpTurns::default(),
            token: CancellationToken::new(),
            updates: Some(updates),
            info,
            ssu2_tx: Some(ssu2_tx),
            ssu2_rx,
            ntcp2_tx: Some(ntcp2_tx),
            ntcp2_rx,
            evaluation: timers.evaluation,
            receipt: crate::ssu2_timers::Ssu2PumpTimers::receipt_export_tick(),
            group: timers.group_tick,
            relay: timers.relay_tick,
        }
    }

    async fn clear_due_timers(&mut self) {
        self.evaluation.tick().await;
        self.receipt.tick().await;
        self.group.tick().await;
        self.relay.tick().await;
    }

    fn feed(&self, transport: AuthenticatedRouterTransport, item: u16) {
        let sender = match transport {
            AuthenticatedRouterTransport::Ssu2 => &self.ssu2_tx,
            AuthenticatedRouterTransport::Ntcp2 => &self.ntcp2_tx,
        };
        sender.as_ref().unwrap().try_send(item).unwrap();
    }

    async fn next(&mut self) -> Event {
        let Self {
            turns,
            token,
            info,
            ssu2_rx,
            ntcp2_rx,
            evaluation,
            receipt,
            group,
            relay,
            ..
        } = self;
        loop {
            select_pump_turn! { turns;
                _ = token.cancelled() => { return Event::Shutdown; }
                changed = info.changed() => { return Event::Watch(changed.is_ok()); }
                inbound = turns.receive(ssu2_rx.recv(), ntcp2_rx.recv()) => {
                    return Event::Ingress(inbound.0, inbound.1);
                }
                _ = evaluation.tick() => { return Event::Evaluation; }
                _ = receipt.tick() => { return Event::Receipt; }
                _ = group.tick() => { return Event::Group; }
                _ = relay.tick() => { return Event::Relay; }
            }
        }
    }
}

use AuthenticatedRouterTransport::{Ntcp2, Ssu2};

#[tokio::test(start_paused = true)]
async fn both_ready_transports_alternate_without_losing_queued_items() {
    let mut harness = Harness::new();
    harness.clear_due_timers().await;
    harness.feed(Ssu2, 1);
    harness.feed(Ntcp2, 2);
    for i in 0..MAX_INGRESS_PER_ROUND {
        let (family, value) = if i % 2 == 0 { (Ssu2, 1) } else { (Ntcp2, 2) };
        assert_eq!(harness.next().await, Event::Ingress(family, Some(value)));
        harness.feed(family, value);
    }
}

#[tokio::test(start_paused = true)]
async fn sustained_ready_ingress_and_each_due_timer_share_bounded_rounds() {
    let mut harness = Harness::new();
    harness.feed(Ssu2, 1);
    harness.feed(Ntcp2, 2);
    // Every timer is due at every selection, even if its previous turn
    // consumed a tick. Ingress remains queued throughout each round.
    let round_bound = usize::from(MAX_INGRESS_PER_ROUND) + 4;
    let mut last = [None; 4];
    let mut ingress = [0; 2];
    for turn in 0..3 * round_bound {
        advance(Duration::from_secs(31)).await;
        let index = match harness.next().await {
            Event::Ingress(family, Some(item)) => {
                ingress[usize::from(family == Ntcp2)] += 1;
                harness.feed(family, item);
                None
            }
            Event::Evaluation => Some(0),
            Event::Receipt => Some(1),
            Event::Group => Some(2),
            Event::Relay => Some(3),
            other => panic!("unexpected turn: {other:?}"),
        };
        if let Some(index) = index {
            if let Some(previous) = last[index] {
                assert!(turn - previous <= round_bound, "maintenance lane {index}");
            } else {
                assert!(turn < round_bound, "first maintenance lane {index}");
            }
            last[index] = Some(turn);
        }
        if turn == round_bound - 1 {
            assert!(
                last.iter().all(Option::is_some),
                "a due maintenance lane starved"
            );
        }
    }
    assert!(ingress.iter().all(|count| *count > 0));
}

#[tokio::test(start_paused = true)]
async fn either_single_ready_family_progresses_past_a_round_boundary() {
    for family in [Ssu2, Ntcp2] {
        let mut harness = Harness::new();
        harness.clear_due_timers().await;
        harness.feed(family, 7);
        for _ in 0..3 * MAX_INGRESS_PER_ROUND {
            assert_eq!(harness.next().await, Event::Ingress(family, Some(7)));
            harness.feed(family, 7);
        }
    }
}

#[tokio::test(start_paused = true)]
async fn idle_rearm_does_not_spin_or_poll_a_losing_receive_to_completion() {
    let mut harness = Harness::new();
    harness.clear_due_timers().await;
    for _ in 0..MAX_INGRESS_PER_ROUND {
        harness.turns.note_ingress(Ssu2);
    }
    {
        let mut future = std::pin::pin!(harness.next());
        let mut context = Context::from_waker(Waker::noop());
        assert_eq!(future.as_mut().poll(&mut context), Poll::Pending);
    }
    assert!(!harness.turns.round_started());
    harness.feed(Ntcp2, 91);
    assert_eq!(harness.next().await, Event::Ingress(Ntcp2, Some(91)));
}

#[tokio::test(start_paused = true)]
async fn shutdown_and_watch_keep_precedence_over_busy_ingress_and_due_timers() {
    let mut harness = Harness::new();
    harness.feed(Ssu2, 1);
    harness.feed(Ntcp2, 2);
    harness.updates.as_ref().unwrap().send(11).unwrap();
    harness
        .token
        .cancel(i2pr_core::CancellationReason::OperatorRequest);
    assert_eq!(harness.next().await, Event::Shutdown);
    assert_eq!(harness.ssu2_rx.len(), 1);
    assert_eq!(harness.ntcp2_rx.len(), 1);

    harness.token = CancellationToken::new();
    assert_eq!(harness.next().await, Event::Watch(true));
    assert_eq!(*harness.info.borrow(), 11);
    assert_eq!(harness.ssu2_rx.len(), 1);
    assert_eq!(harness.ntcp2_rx.len(), 1);
    drop(harness.updates.take());
    assert_eq!(harness.next().await, Event::Watch(false));
}

#[tokio::test(start_paused = true)]
async fn a_ready_family_does_not_hide_the_other_familys_closed_channel() {
    let mut harness = Harness::new();
    harness.clear_due_timers().await;
    harness.feed(Ssu2, 1);
    drop(harness.ntcp2_tx.take());
    assert_eq!(harness.next().await, Event::Ingress(Ssu2, Some(1)));
    harness.feed(Ssu2, 1);
    assert_eq!(harness.next().await, Event::Ingress(Ntcp2, None));
    assert_eq!(harness.ssu2_rx.len(), 1);
}
