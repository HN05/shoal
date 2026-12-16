use std::cell::{Cell, RefCell};
use std::future::ready;
use std::pin::pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::task::{Context, Wake, Waker};
use std::time::Duration;

use anyhow::Result;
use futures_util::poll;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::program_status::ProgramState;
use shoal_store::test_support::seeds;
use tokio::sync::{Notify, watch};
use tokio::time::{advance, sleep};

use super::super::{SETTLE, decision, inputs, report};
use super::facts;
use crate::stand_in::Fixture;
use crate::state::AgentState;

#[derive(Default)]
struct Wakes(AtomicUsize);

impl Wake for Wakes {
    fn wake(self: Arc<Self>) {
        self.0.fetch_add(1, Ordering::Relaxed);
    }
}

#[tokio::test(start_paused = true)]
async fn only_the_affected_reporter_wakes_and_reads_before_deduplication() -> Result<()> {
    let fixture = Fixture::new().await;
    let agents = &fixture.agents;
    let (end, ended) = watch::channel(false);
    let reads = RefCell::new(Vec::new());
    let sends = Cell::new(0);
    let wakes = Arc::new(Wakes::default());
    let waker = Waker::from(wakes.clone());
    let mut reporters = Vec::new();
    for n in 0..64 {
        let id = SpaceId::from(format!("chat-{n}"));
        let changes = inputs::watch(agents, &id, &format!("agent-{n}").into());
        let read = {
            let reads = &reads;
            move || {
                reads.borrow_mut().push(id.clone());
                ready(Some(decision::status(&facts(), false)))
            }
        };
        let mut reporter = Box::pin(report(changes, ended.clone(), read, |_| {
            sends.set(sends.get() + 1);
            ready(true)
        }));
        assert!(
            reporter
                .as_mut()
                .poll(&mut Context::from_waker(&waker))
                .is_pending()
        );
        reporters.push(reporter);
    }
    assert_eq!(reads.take().len(), 64);
    agents
        .store
        .write(|tx| seeds::bare_space(tx, &"elsewhere".into()))
        .await?;
    assert_eq!(wakes.0.load(Ordering::Relaxed), 0);
    agents
        .store
        .write(|tx| seeds::bare_space(tx, &"chat-4".into()))
        .await?;
    assert_eq!(wakes.0.load(Ordering::Relaxed), 1);
    for reporter in &mut reporters {
        assert!(poll!(reporter.as_mut()).is_pending());
    }
    sleep(SETTLE).await;
    for reporter in &mut reporters {
        assert!(poll!(reporter.as_mut()).is_pending());
    }
    assert_eq!(reads.take(), [SpaceId::from("chat-4")]);
    assert_eq!(sends.get(), 64);
    end.send_replace(true);
    for reporter in reporters {
        reporter.await;
    }
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn changes_during_send_share_a_fixed_window_and_end_cancels_the_next() -> Result<()> {
    let fixture = Fixture::new().await;
    let id = fixture.chat("chat").await;
    let agents = &fixture.agents;
    let changes = inputs::watch(agents, &id, &"chat".into());
    let (end, ended) = watch::channel(false);
    let sent = RefCell::new(Vec::new());
    let release = Notify::new();
    let read = || {
        let mut current = facts();
        current.turn =
            shoal_store::agent_states::get(&agents.store.state(), &id).map(|row| row.state);
        ready(Some(decision::status(&current, false)))
    };
    let mut reporter = pin!(report(changes, ended, read, |status| {
        sent.borrow_mut().push(status.state);
        async {
            release.notified().await;
            true
        }
    }));
    assert!(poll!(&mut reporter).is_pending());
    assert_eq!(*sent.borrow(), [ProgramState::Clear]);
    let turn = |state| {
        let id = id.clone();
        agents.store.write(move |tx| {
            seeds::agent_state(tx, &id, state);
            Ok(())
        })
    };
    turn(AgentState::Working).await?;
    release.notify_one();
    assert!(poll!(&mut reporter).is_pending());
    advance(SETTLE - Duration::from_millis(1)).await;
    assert!(poll!(&mut reporter).is_pending());
    assert_eq!(sent.borrow().len(), 1);
    turn(AgentState::Idle).await?;
    sleep(Duration::from_millis(1)).await;
    assert!(poll!(&mut reporter).is_pending());
    assert_eq!(*sent.borrow(), [ProgramState::Clear, ProgramState::Idle]);
    turn(AgentState::Working).await?;
    release.notify_one();
    assert!(poll!(&mut reporter).is_pending());
    end.send_replace(true);
    reporter.await;
    assert_eq!(sent.borrow().len(), 2);
    Ok(())
}
