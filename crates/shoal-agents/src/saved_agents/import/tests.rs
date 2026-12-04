use std::fs;

use super::*;
use crate::execution::recovery::{SavedKind, SavedValue};
use crate::stand_in::Fixture;
use shoal_protocol::executions::Restorer;

#[tokio::test]
async fn startup_imports_what_earlier_releases_saved_in_files_and_deletes_them() {
    let fixture = Fixture::new().await;
    let space = fixture.workspace("saved").await.id;
    let directory = fixture.agents.paths.space_state(&space);
    fs::create_dir_all(&directory).unwrap();
    let write = |name: &str, contents: &str| fs::write(directory.join(name), contents).unwrap();
    write(
        "stopped.recovery.json",
        r#"{"agent":"claude","mode":"worker","stage":"stopped","cause":{"kind":"pressure","load":"memory"}}"#,
    );
    write("stopped.restore-request.json", r#"{"HERDR_ENV":"1"}"#);
    write("stopped.carried.json", r#"{"session":"carried"}"#);
    write(
        "exited.last-session.json",
        r#"{"execution":"exited","agent":"codex","mode":"worker"}"#,
    );
    write("command.command.json", r#"{"argv":["make","test"]}"#);
    write("running.session", "reported");
    write("unreadable.recovery.json", "not json");

    fixture.agents.import_saved_files().await.unwrap();

    let saved = fixture.agents.saved_entries(&space).await.unwrap();
    let kinds: Vec<_> = (saved.iter())
        .map(|entry| (entry.execution.as_str(), entry.kind()))
        .collect();
    assert_eq!(
        kinds,
        [
            ("stopped", SavedKind::Stopped),
            ("exited", SavedKind::LastSession),
            ("command", SavedKind::Command),
        ]
    );
    assert_eq!(saved[0].restorer, Restorer::Queue);
    let SavedValue::Stopped(record) = &saved[0].value else {
        panic!("a stopped agent: {:?}", saved[0]);
    };
    let memory = shoal_protocol::agent_ends::EndCause::Pressure {
        load: shoal_protocol::agent_ends::Load::Memory,
    };
    assert_eq!(record.cause, Some(memory));
    // A record that kept no session takes the one its execution carried.
    assert_eq!(record.session, Some("carried".into()));
    let running = ExecutionId::from("running");
    let continued = (fixture.agents.store)
        .read(move |db| sessions::continued(db, &running))
        .await
        .unwrap();
    assert_eq!(continued.session, Some("reported".into()));
    let left: Vec<_> = (fs::read_dir(&directory).unwrap())
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    assert!(left.is_empty(), "{left:?}");
    // The file it cannot read goes outside the space, which a removal
    // would delete it with.
    let quarantined = (fixture.agents.paths.state())
        .join(QUARANTINE)
        .join(space.as_str())
        .join("unreadable.recovery.json");
    assert!(quarantined.is_file(), "{}", quarantined.display());
}

#[tokio::test]
async fn a_file_an_earlier_import_took_is_deleted_not_imported_again() {
    let fixture = Fixture::new().await;
    let space = fixture.workspace("saved").await.id;
    let directory = fixture.agents.paths.space_state(&space);
    fs::create_dir_all(&directory).unwrap();
    let path = directory.join("command.command.json");
    fs::write(&path, r#"{"argv":["make","test"]}"#).unwrap();
    // An earlier import took it, then failed to delete it, and its restore
    // took the command since.
    let taken = vec![path.clone()];
    (fixture.agents.store)
        .write(move |tx| mark_imported(tx, &taken))
        .await
        .unwrap();

    fixture.agents.import_saved_files().await.unwrap();

    assert!(
        fixture
            .agents
            .saved_entries(&space)
            .await
            .unwrap()
            .is_empty()
    );
    assert!(!path.exists());
    let marks = fixture.agents.store.read(imported).await.unwrap();
    assert!(marks.is_empty(), "{marks:?}");
}

#[tokio::test]
async fn a_file_that_cannot_be_quarantined_fails_the_import_and_stays() {
    let fixture = Fixture::new().await;
    let space = fixture.workspace("saved").await.id;
    let directory = fixture.agents.paths.space_state(&space);
    fs::create_dir_all(&directory).unwrap();
    let unreadable = directory.join("unreadable.recovery.json");
    fs::write(&unreadable, "not json").unwrap();
    // A file where the quarantine's directory goes keeps it from being made.
    fs::write(fixture.agents.paths.state().join(QUARANTINE), "").unwrap();

    let imported = fixture.agents.import_saved_files().await;

    assert!(imported.is_err(), "{imported:?}");
    assert!(unreadable.is_file(), "{}", unreadable.display());
}
