use super::*;
use crate::alerts::{About, AlertKind};
use crate::stand_in::Fixture;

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
