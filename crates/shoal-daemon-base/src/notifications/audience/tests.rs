use shoal_ids::space_ids::SpaceId;

use super::*;
use crate::alerts::About;

fn audience(kind: AlertKind, about: About) -> Audience {
    Audience::of(&NewAlert::shoal(kind, about, "news".into()))
}

#[test]
fn an_event_of_a_space_tells_its_coordinator_and_a_machines_its_owner_and_agents() {
    let space = || About::space(&"space".into(), &SpaceId::from("space"));
    let exited = AlertKind::AgentExited;
    let told = audience(exited, space());
    assert_eq!(told, Audience::Coordinator(Source::Daemon));
    let told = audience(AlertKind::SpaceDone, space());
    assert_eq!(told, Audience::Coordinator(Source::Agent));
    assert_eq!(audience(exited, About::default()), Audience::User);
    let failed = AlertKind::SeedFailed;
    assert_eq!(audience(failed, About::default()), Audience::Machine);
    assert_eq!(audience(failed, space()), Audience::User);
}
