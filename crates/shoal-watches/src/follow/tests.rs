use super::*;
use crate::records::Suspension;
use crate::stand_in::{path, space};
use shoal_ids::space_ids::{SpaceId, SpaceNumber};
use shoal_ids::watch_ids::WatchId;
use shoal_protocol::watches::WatchedChanges;
use shoal_selectors::Root;

const LONG_AGO: Suspension = Suspension {
    since: UnixTime::from_seconds(100),
    completions: 1,
};

fn at(seconds: i64) -> UnixTime {
    UnixTime::from_seconds(seconds)
}

fn watch() -> StoredWatch {
    StoredWatch {
        id: WatchId::from("watch".to_owned()),
        owner: SpaceId::from("owner".to_owned()),
        path: path("s3/pr"),
        root: Some(space("three")),
        on: WatchedChanges::default(),
        created_at: at(1),
        begun: true,
        suspended: Some(LONG_AGO),
        unread: vec!["m2 is offline".into()],
    }
}

fn goes(followed: Followed) -> (StoredWatch, Option<Vec<Member>>) {
    match followed {
        Followed::Goes { watch, members, .. } => (*watch, members),
        Followed::Ends { .. } => panic!("the watch ended"),
    }
}

#[test]
fn a_read_that_fails_leaves_the_watch_suspended_until_one_succeeds() {
    let failed = Read::Read(Err(anyhow::anyhow!("offline")));
    let (watch, members) = goes(follow(&watch(), Vec::new(), failed, at(200)));
    assert_eq!(watch.suspended, Some(LONG_AGO));
    assert_eq!(watch.unread, ["offline"]);
    assert!(members.is_none());

    let read = Read::Read(Ok(Reading::default()));
    let (watch, members) = goes(follow(&watch, Vec::new(), read, at(300)));
    assert_eq!(watch.suspended, None);
    assert_eq!(watch.unread, [""; 0]);
    assert!(members.is_some());
}

#[test]
fn a_watch_that_ends_silently_was_not_on_removals() {
    let ends = |watch: &StoredWatch| match follow(
        watch,
        Vec::new(),
        Read::Gone(space("three")),
        at(200),
    ) {
        Followed::Ends { changes } => changes.len(),
        Followed::Goes { .. } => panic!("the watch goes on"),
    };
    assert_eq!(ends(&watch()), 1);
    let on = serde_json::from_str(r#"["added"]"#).unwrap();
    assert_eq!(ends(&StoredWatch { on, ..watch() }), 0);
}

#[test]
fn a_path_moves_with_the_entity_it_starts_from() {
    let moved = Place::At(Root::Space(SpaceNumber::new(9)));
    assert_eq!(placed(watch(), Some(moved)).path, path("s9/pr"));
    for place in [None, Some(Place::Unknown), Some(Place::Gone)] {
        assert_eq!(placed(watch(), place).path, path("s3/pr"));
    }
}
