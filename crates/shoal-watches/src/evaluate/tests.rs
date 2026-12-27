use crate::daemon::Place;
use crate::stand_in::Fixture;
use shoal_protocol::watches::WatchState;
use shoal_selectors::{Path, Root};

const DONE_LONG_AGO: i64 = 1;

async fn watching_two() -> Fixture {
    let fixture = Fixture::new().await;
    let world = &fixture.world;
    world.add("three", "s3", &[("state", "in progress")]);
    world.add("four", "s4", &[("state", "in progress")]);
    world.reach("s", &["three", "four"]);
    fixture.save("s").await;
    fixture.look().await;
    fixture
}

#[tokio::test]
async fn a_watch_starts_silently_and_tells_what_changes_then() {
    let fixture = watching_two().await;
    assert_eq!(fixture.unread(), [""; 0]);
    fixture.world.event("three", "linked: pr1");
    assert_eq!(
        fixture.told().await,
        ["Your saved watches saw changes:\ns3 \"three\": linked: pr1"]
    );
    assert_eq!(fixture.world.announced(), 1);
    assert_eq!(fixture.told().await, [""; 0], "it told it once");
}

#[tokio::test]
async fn an_empty_set_tells_of_what_comes_and_goes() {
    let fixture = Fixture::new().await;
    let world = &fixture.world;
    world.add("three", "s3", &[("state", "blocked")]);
    fixture.save("s:blocked").await;
    fixture.look().await;
    assert_eq!(fixture.listed().await[0].members, Some(0));

    world.reach("s:blocked", &["three"]);
    let added = fixture.told().await;
    assert_eq!(
        added,
        ["Your saved watches saw changes:\ns3 \"three\": now in s:blocked: state blocked"]
    );

    world.reach("s:blocked", &[]);
    let removed = fixture.told().await;
    assert_eq!(
        removed,
        ["Your saved watches saw changes:\ns3 \"three\": no longer in s:blocked"]
    );
}

#[tokio::test]
async fn a_watch_tells_only_of_the_changes_it_is_on() {
    let fixture = Fixture::new().await;
    let world = &fixture.world;
    world.add("three", "s3", &[]);
    world.add("four", "s4", &[]);
    world.reach("s", &["three"]);
    fixture.save_on("s", r#"["added"]"#).await;
    fixture.look().await;
    world.event("three", "linked: pr1");
    world.reach("s", &["four"]);
    assert_eq!(
        fixture.told().await,
        ["Your saved watches saw changes:\ns4 \"four\": now in s"]
    );
}

#[tokio::test]
async fn overlapping_watches_tell_each_change_once() {
    let fixture = Fixture::new().await;
    let world = &fixture.world;
    world.add("three", "s3", &[("state", "in progress")]);
    world.add("desk", "m1", &[]);
    for path in ["s", "s3", "m1/s"] {
        world.reach(path, &["three"]);
        fixture.save(path).await;
    }
    fixture.look().await;
    world.event("three", "renamed: a");
    world.event("three", "renamed: b");
    world.event("three", "renamed: a");
    assert_eq!(
        fixture.told().await,
        [
            "Your saved watches saw changes:\ns3 \"three\":\n  renamed: a\n  renamed: b\n  renamed: a"
        ]
    );
}

#[tokio::test]
async fn an_entity_watched_alone_or_in_a_set_tells_the_same() {
    let mut told = Vec::new();
    for path in ["s3", "s"] {
        let fixture = Fixture::new().await;
        let world = &fixture.world;
        world.add("three", "s3", &[("machine", "m1")]);
        world.reach(path, &["three"]);
        fixture.save(path).await;
        fixture.look().await;
        world.event("three", "linked: pr1");
        world.set("three", "machine", "m2");
        told.push(fixture.told().await);
    }
    assert_eq!(told[0], told[1]);
    assert!(told[0][0].contains("machine: m1 → m2"), "{told:?}");
}

#[tokio::test]
async fn a_watch_follows_its_entity_to_another_number() {
    let fixture = Fixture::new().await;
    let world = &fixture.world;
    world.add("three", "s3", &[]);
    world.reach("s3", &["three"]);
    fixture.save("s3").await;
    fixture.look().await;

    // Another space takes its number over.
    world.renumber("three", "s9");
    world.add("other", "s3", &[]);
    world.reach("s3", &["other"]);
    world.reach("s9", &["three"]);
    world.event("three", "linked: pr1");
    world.event("other", "linked: pr2");
    assert_eq!(
        fixture.told().await,
        ["Your saved watches saw changes:\ns9 \"three\": linked: pr1"]
    );
    assert_eq!(fixture.listed().await[0].path.to_string(), "s9");
}

#[tokio::test]
async fn a_watch_ends_with_its_entity_rather_than_follow_the_next_of_its_number() {
    let fixture = Fixture::new().await;
    let world = &fixture.world;
    world.add("three", "s3", &[]);
    world.reach("s3", &["three"]);
    fixture.save("s3").await;
    fixture.look().await;
    world.place("three", Place::Gone);
    world.add("other", "s3", &[]);
    world.reach("s3", &["other"]);
    world.event("other", "linked: pr2");
    assert_eq!(
        fixture.told().await,
        ["Your saved watches saw changes:\ns3 \"three\": gone"]
    );
    assert_eq!(fixture.listed().await, []);
}

#[tokio::test]
async fn a_watch_ends_without_naming_an_entity_the_space_could_no_longer_read() {
    let fixture = Fixture::new().await;
    let world = &fixture.world;
    world.add("three", "s3", &[]);
    world.reach("s3", &["three"]);
    fixture.save("s3").await;
    fixture.look().await;
    world.refuse("three");
    world.place("three", Place::Gone);
    assert_eq!(
        fixture.told().await,
        ["Your saved watches saw changes:\nYou can no longer read 1 entity they followed."]
    );
    assert_eq!(fixture.listed().await, []);
}

#[tokio::test]
async fn an_entity_whose_place_nothing_can_tell_stays_watched() {
    let fixture = Fixture::new().await;
    let world = &fixture.world;
    world.add("three", "s3", &[]);
    world.add("child", "s5", &[]);
    world.reach("s3/s", &["child"]);
    fixture.save("s3/s").await;
    fixture.look().await;

    // Another space has its old number.
    world.add("other", "s6", &[]);
    world.reach("s3/s", &["other"]);
    world.place("three", Place::Unknown);
    assert_eq!(fixture.told().await, [""; 0]);
    let listed = fixture.listed().await;
    assert_eq!(listed[0].members, Some(1));
    assert_eq!(listed[0].unread, ["nothing tells which number s3 has now"]);

    world.renumber("three", "s9");
    world.reach("s9/s", &["child"]);
    world.place(
        "three",
        Place::At(Path::parse_all("s9").unwrap()[0].root().unwrap()),
    );
    assert_eq!(fixture.told().await, [""; 0]);
    let listed = fixture.listed().await;
    assert_eq!((listed[0].members, listed[0].unread.len()), (Some(1), 0));
}

#[tokio::test]
async fn a_path_that_cannot_be_read_keeps_its_members_and_says_why() {
    let fixture = watching_two().await;
    fixture.world.fail("s");
    assert_eq!(fixture.told().await, [""; 0]);
    let listed = fixture.listed().await;
    assert_eq!(listed[0].members, Some(2));
    assert_eq!(listed[0].unread, ["s does not answer"]);
}

#[tokio::test]
async fn an_offline_source_does_not_remove_its_members() {
    let fixture = watching_two().await;
    let world = &fixture.world;
    world.partial(&["m2 is offline"]);
    world.reach("s", &["three"]);
    assert_eq!(fixture.told().await, [""; 0]);
    let listed = fixture.listed().await;
    assert_eq!(listed[0].members, Some(2));
    assert_eq!(listed[0].unread, ["m2 is offline"]);

    // It is back, without the member.
    world.partial(&[]);
    assert_eq!(
        fixture.told().await,
        ["Your saved watches saw changes:\ns4 \"four\": no longer in s"]
    );
}

#[tokio::test]
async fn what_the_space_may_no_longer_read_is_told_without_what_it_is() {
    let fixture = watching_two().await;
    let world = &fixture.world;
    world.event("three", "linked: secret");
    world.refuse("three");
    assert_eq!(
        fixture.told().await,
        ["Your saved watches saw changes:\nYou can no longer read 1 entity they followed."]
    );
    world.event("three", "linked: secret");
    assert_eq!(fixture.told().await, [""; 0]);
}

#[tokio::test]
async fn a_change_waits_untold_while_its_access_cannot_be_decided() {
    let fixture = watching_two().await;
    let world = &fixture.world;
    fixture.deafen(true);
    world.event("three", "linked: pr1");
    fixture.look().await;
    fixture.deafen(false);
    world.lose_track("three");
    assert_eq!(fixture.told().await, [""; 0]);
    assert_eq!(fixture.listed().await[0].pending, 1);
    world.find("three");
    assert_eq!(
        fixture.told().await,
        ["Your saved watches saw changes:\ns3 \"three\": linked: pr1"]
    );
}

#[tokio::test]
async fn a_change_that_waited_is_redacted_once_access_is_lost() {
    let fixture = watching_two().await;
    fixture.deafen(true);
    fixture.world.event("three", "linked: secret");
    fixture.look().await;
    fixture.deafen(false);
    fixture.world.refuse("three");
    let told = fixture.told().await;
    assert_eq!(told.len(), 1);
    assert!(
        !told[0].contains("secret") && !told[0].contains("s3"),
        "{told:?}"
    );
}

#[tokio::test]
async fn changes_wait_until_the_space_read_the_alert_before() {
    let fixture = watching_two().await;
    let world = &fixture.world;
    world.event("three", "linked: pr1");
    fixture.look().await;
    world.event("four", "linked: pr2");
    fixture.look().await;
    assert_eq!(
        fixture.read().await,
        ["Your saved watches saw changes:\ns3 \"three\": linked: pr1"]
    );
    assert_eq!(
        fixture.told().await,
        ["Your saved watches saw changes:\ns4 \"four\": linked: pr2"]
    );
    assert_eq!(fixture.listed().await[0].pending, 0);
}

#[tokio::test]
async fn undoing_done_tells_what_waited_and_what_was_missed_once() {
    let mut fixture = watching_two().await;
    // Read before the completion, so never told again.
    fixture.world.event("three", "linked: read");
    assert_eq!(fixture.told().await.len(), 1);
    // Told but unread as the space completes.
    fixture.world.event("three", "linked: unread");
    fixture.look().await;
    assert_eq!(fixture.unread().len(), 1);

    fixture.done(DONE_LONG_AGO).await;
    assert_eq!(fixture.unread(), [""; 0], "the completion takes it back");
    let listed = fixture.listed().await;
    assert_eq!(listed[0].state, WatchState::Suspended);
    assert_eq!(listed[0].pending, 1);

    let announced = fixture.world.announced();
    fixture.world.event("three", "linked: missed");
    fixture.world.event("three", "unlinked: missed");
    fixture.world.set("four", "machine", "m2");
    fixture.look().await;
    fixture.restart().await;
    fixture.world.reach("s", &["three"]);
    fixture.look().await;
    assert_eq!(fixture.unread(), [""; 0]);
    assert_eq!(fixture.world.announced(), announced, "nothing woke it");

    fixture.undo();
    assert_eq!(
        fixture.told().await,
        [concat!(
            "What your saved watches saw while this space was done or removed:\n",
            "s3 \"three\":\n  linked: unread\n  linked: missed\n  unlinked: missed\n",
            "s4 \"four\": no longer in s"
        )]
    );
    assert_eq!(fixture.listed().await[0].state, WatchState::Active);
    assert_eq!(fixture.told().await, [""; 0], "it catches up once");
}

#[tokio::test]
async fn a_watch_that_cannot_be_read_catches_up_once_it_can() {
    const MISSED: &str = "What your saved watches saw while this space was done or removed:";
    const SAW: &str = "Your saved watches saw changes:";
    let fixture = watching_two().await;
    let world = &fixture.world;
    world.add("five", "s5", &[]);
    world.reach("s3/s", &["five"]);
    fixture.save("s3/s").await;
    fixture.look().await;

    fixture.done(DONE_LONG_AGO).await;
    world.event("three", "linked: pr1");
    world.event("five", "linked: pr2");
    world.fail("s3/s");
    fixture.undo();
    assert_eq!(
        fixture.told().await,
        [format!("{MISSED}\ns3 \"three\": linked: pr1")]
    );
    for pr in ["pr3", "pr4"] {
        world.event("three", &format!("linked: {pr}"));
        assert_eq!(
            fixture.told().await,
            [format!("{SAW}\ns3 \"three\": linked: {pr}")]
        );
    }
    world.answer("s3/s");
    assert_eq!(
        fixture.told().await,
        [format!("{MISSED}\ns5 \"five\": linked: pr2")]
    );
}

#[tokio::test]
async fn a_history_that_expired_is_a_gap_with_what_is_known_now() {
    let fixture = watching_two().await;
    fixture.done(DONE_LONG_AGO).await;
    fixture.world.event("three", "linked: pr1");
    fixture.world.expire("three");
    fixture.undo();
    assert_eq!(
        fixture.told().await,
        [concat!(
            "What your saved watches saw while this space was done or removed:\n",
            "s3 \"three\": Shoal may have missed changes; now state in progress"
        )]
    );
}

#[tokio::test]
async fn a_catch_up_redacts_what_the_space_lost_access_to_meanwhile() {
    let fixture = watching_two().await;
    fixture.world.event("three", "linked: secret");
    fixture.look().await;
    fixture.done(DONE_LONG_AGO).await;
    fixture.world.refuse("three");
    fixture.undo();
    let told = fixture.told().await;
    assert_eq!(
        told,
        [concat!(
            "What your saved watches saw while this space was done or removed:\n",
            "You can no longer read 1 entity they followed."
        )]
    );
}

#[tokio::test]
async fn an_undo_without_changes_tells_nothing() {
    let fixture = watching_two().await;
    fixture.done(DONE_LONG_AGO).await;
    fixture.undo();
    assert_eq!(fixture.told().await, [""; 0]);
    fixture.world.event("three", "linked: pr1");
    assert_eq!(
        fixture.told().await,
        ["Your saved watches saw changes:\ns3 \"three\": linked: pr1"]
    );
}

#[tokio::test]
async fn a_space_that_moves_to_another_machine_leaves_a_gap() {
    let fixture = watching_two().await;
    fixture.world.move_to("three", "there");
    fixture.world.event("three", "linked: pr1");
    let told = fixture.told().await;
    assert_eq!(
        told,
        [concat!(
            "Your saved watches saw changes:\n",
            "s3 \"three\": Shoal may have missed changes; now state in progress"
        )]
    );
    fixture.world.event("three", "linked: pr2");
    assert_eq!(
        fixture.told().await,
        ["Your saved watches saw changes:\ns3 \"three\": linked: pr2"]
    );
}

#[tokio::test]
async fn unwatching_forgets_what_waits() {
    let fixture = watching_two().await;
    fixture.deafen(true);
    fixture.world.event("three", "linked: pr1");
    fixture.look().await;
    let paths = Path::parse_all("s").unwrap();
    let ended = fixture.watches.end(&*fixture.world, &fixture.owner, &paths);
    assert_eq!(ended.await.unwrap()[0].pending, 1);
    fixture.deafen(false);
    assert_eq!(fixture.told().await, [""; 0]);
    assert_eq!(fixture.listed().await, []);
}

#[tokio::test]
async fn the_places_of_this_machine_are_found_by_their_identity() {
    let fixture = Fixture::new().await;
    let world = &fixture.world;
    world.add("three", "s3", &[]);
    world.reach("s7", &["three"]);
    world.reach("s3", &["three"]);
    fixture.save("s3").await;
    let seven = shoal_ids::space_ids::SpaceNumber::new(7);
    world.place("three", Place::At(Root::Space(seven)));
    fixture.look().await;
    assert_eq!(fixture.listed().await[0].path.to_string(), "s7");
}
