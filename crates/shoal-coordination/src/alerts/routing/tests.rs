use super::*;
use crate::alerts::{About, AlertKind};
use crate::stand_in::Fixture;
use shoal_protocol::references::WrittenIn;

/// The party `route_up` finds above `id` for an event from `source`.
async fn party_above(fixture: &Fixture, id: &SpaceId, source: Source) -> SpaceId {
    let route = fixture.coordination.route_up(&*fixture.daemon, id, source);
    match route.await.unwrap() {
        Recipients::Coordinator(party) => party,
        _ => panic!("the walk up from {id} ends on another machine"),
    }
}

#[tokio::test]
async fn what_goes_up_reaches_the_nearest_agent_above_or_else_space_0() {
    let fixture = Fixture::new().await;
    let top = fixture.workspace("top", None).await;
    let child = fixture.workspace("child", Some(&top.id)).await;
    fixture.run_agent(&child.id);
    let up = party_above(&fixture, &child.id, Source::Agent).await;
    assert_eq!(up, SpaceId::root());
    fixture.run_agent(&top.id);
    let up = party_above(&fixture, &child.id, Source::Agent).await;
    assert_eq!(up, top.id);
}

#[tokio::test]
async fn an_agents_event_in_a_space_without_one_goes_past_its_coordinator() {
    let fixture = Fixture::new().await;
    let top = fixture.workspace("top", None).await;
    let middle = fixture.workspace("middle", Some(&top.id)).await;
    let child = fixture.workspace("child", Some(&middle.id)).await;
    fixture.run_agent(&top.id);
    fixture.run_agent(&middle.id);
    // The middle space's agent acts in the child, so the party above it
    // hears what it does there; the daemon's own events reach it.
    let up = party_above(&fixture, &child.id, Source::Agent).await;
    assert_eq!(up, top.id);
    let up = party_above(&fixture, &child.id, Source::Daemon).await;
    assert_eq!(up, middle.id);
    // The user acts in a top-level space without one.
    let up = party_above(&fixture, &top.id, Source::Agent).await;
    assert_eq!(up, SpaceId::root());
}

#[tokio::test]
async fn space_0_takes_only_what_is_for_the_user() {
    let fixture = Fixture::new().await;
    let space = fixture.workspace("space", None).await;
    fixture.run_agent(&space.id);
    let tell = async |kind, for_user| {
        let about = About::space(&space.name, &space.id);
        let alert = NewAlert::shoal(kind, about, format!("{kind:?}"));
        (fixture.coordination)
            .tell_coordinator(&*fixture.daemon, alert, for_user, Source::Agent)
            .await
    };
    let marked = tell(AlertKind::ReadyMarked, false).await;
    assert!(marked.alerts.is_empty() && !marked.user, "{marked:?}");
    let done = tell(AlertKind::SpaceDone, true).await;
    assert!(done.user && done.alerts.len() == 1, "{done:?}");
    let listed = fixture.notifications.list(false, 10).await.unwrap();
    let kinds: Vec<_> = listed.iter().map(|alert| alert.kind).collect();
    assert_eq!(kinds, [AlertKind::SpaceDone]);
}

/// The agents' messages of a machine whose store refuses every alert, as
/// when its disk is full.
struct Refusing;

impl crate::daemon::Messages for Refusing {
    fn queue_alert<'a>(
        &'a self,
        _: &'a SpaceId,
        _: NewAlert,
        _: bool,
    ) -> futures_util::future::BoxFuture<'a, Result<i64>> {
        Box::pin(async { anyhow::bail!("the disk is full") })
    }

    fn alert_party<'a>(
        &'a self,
        _: &'a SpaceId,
        _: NewAlert,
        _: bool,
    ) -> futures_util::future::BoxFuture<'a, Result<Option<i64>>> {
        Box::pin(async { anyhow::bail!("the disk is full") })
    }

    fn mark_messages_delivered<'a>(
        &'a self,
        selector: &'a shoal_protocol::space_names::SpaceSelector,
        alerts: Vec<shoal_protocol::alerts::MarkedAlert>,
    ) -> futures_util::future::BoxFuture<'a, Result<()>> {
        shoal_daemon_base::Absent.mark_messages_delivered(selector, alerts)
    }
}

#[tokio::test]
async fn an_alert_sent_up_that_no_party_can_take_fails() {
    use shoal_protocol::protocol::AlertTarget;
    let fixture = Fixture::supplying(|daemon| daemon.messages = Box::new(Refusing)).await;
    let space = fixture.workspace("space", None).await;
    fixture.run_agent(&space.id);
    let caller = crate::scope::Caller::of_space(space.id.clone());
    let sent = (fixture.coordination).send_alert(
        &*fixture.daemon,
        &caller,
        AlertTarget::Up,
        "Done".into(),
        Vec::new(),
        &WrittenIn::HERE,
    );
    let error = format!("{:#}", sent.await.unwrap_err());
    assert!(error.contains("the disk is full"), "{error}");
}
