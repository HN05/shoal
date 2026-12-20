use shoal_protocol::references::WrittenIn;
use shoal_protocol::threads::ThreadOpening;
use std::{fs, sync::Arc};

use shoal_protocol::{
    edits::{Edit, EditAuthor, EditKind, Hunk, ToolEdit},
    space_names::SpaceSelector,
    threads::{NewPost, Thread, ThreadKind, ThreadNumber, ThreadStatus},
};

use crate::{
    daemon::{
        Manager,
        scope::Caller,
        test_support::{caller_in, manager, repository},
    },
    model::Workspace,
    protocol::EditFilter,
};
use shoal_coordination::edits::{baselines, records};

/// A workspace whose agent's edits Shoal records.
pub(crate) struct Fixture {
    _root: tempfile::TempDir,
    pub(crate) manager: Arc<Manager>,
    pub(crate) workspace: Workspace,
    pub(crate) agent: Caller,
}

pub(crate) async fn fixture() -> Fixture {
    let (root, manager) = manager().await;
    let checkout = repository(root.path(), "repo");
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let workspace = manager
        .create_workspace(&repo.id, "work".into(), None, None, None)
        .await
        .unwrap();
    let agent = caller_in(&SpaceSelector::id(&workspace.id));
    Fixture {
        _root: root,
        manager,
        workspace,
        agent,
    }
}

impl Fixture {
    pub(crate) fn write(&self, path: &str, contents: &str) {
        fs::write(self.workspace.path.join(path), contents).unwrap();
    }

    pub(crate) async fn report(&self, edit: ToolEdit) -> Vec<Edit> {
        let recorded =
            self.manager
                .coordination
                .record_tool_edit(&*self.manager, &self.agent, edit);
        recorded.await.unwrap().mixed
    }

    /// An edit tool's write of `contents` to `path`, whose hunks it reports.
    pub(crate) async fn edit(&self, path: &str, before: &str, contents: &str) -> Vec<Edit> {
        self.write(path, contents);
        let hunks = shoal_protocol::edits::diff(before, contents);
        let path = self.workspace.path.join(path);
        self.report(ToolEdit::Edited { path, hunks }).await
    }

    /// A command that writes `contents` to `path`.
    pub(crate) async fn command(&self, call: &str, path: &str, contents: &str) -> Vec<Edit> {
        self.report(ToolEdit::Starts { call: call.into() }).await;
        self.write(path, contents);
        self.report(ToolEdit::Ends { call: call.into() }).await
    }

    /// Every edit recorded, as `number author kind path:lines`.
    pub(crate) async fn recorded(&self) -> Vec<String> {
        let edits = (self.manager.store).read(records::every).await.unwrap();
        (edits.iter())
            .map(|edit| {
                let (number, author, kind) = (edit.number, edit.author, edit.kind);
                format!("{number} {author} {kind} {}", edit.latest)
            })
            .collect()
    }
}

#[tokio::test]
async fn an_edit_tool_s_hunks_are_its_agent_s_edits_numbered_in_its_space() {
    let fixture = fixture().await;
    let before = "a\nb\nc\nd\n";
    fixture.write("parse.rs", before);
    let mixed = fixture.edit("parse.rs", before, "a\nB\nc\nd\ne\n").await;
    assert!(mixed.is_empty(), "{mixed:?}");
    // Someone else changed the line the tool reports it wrote.
    let hunks = vec![Hunk::created("written\n")];
    fixture.write("other.rs", "rewritten\n");
    let path = fixture.workspace.path.join("other.rs");
    let mixed = fixture.report(ToolEdit::Edited { path, hunks }).await;
    assert_eq!(mixed[0].number, 3);
    assert_eq!(
        fixture.recorded().await,
        [
            "1 agent text parse.rs:2",
            "2 agent text parse.rs:5",
            "3 mixed text other.rs:1",
        ]
    );
}

#[tokio::test]
async fn a_command_s_edit_is_its_agent_s_and_one_between_tool_calls_someone_else_s() {
    let fixture = fixture().await;
    fixture.write("lib.rs", "one\n");
    fixture.command("1", "lib.rs", "one\ntwo\n").await;
    // An edit tool's edit between commands stays the agent's.
    fixture
        .edit("lib.rs", "one\ntwo\n", "zero\none\ntwo\n")
        .await;
    fixture.write("notes.md", "the user's\n");
    fixture
        .command("2", "lib.rs", "zero\none\ntwo\nthree\n")
        .await;
    assert_eq!(
        fixture.recorded().await,
        [
            "1 agent text lib.rs:2",
            "2 agent text lib.rs:1",
            "3 others text notes.md:1",
            "4 agent text lib.rs:4",
        ]
    );
}

#[tokio::test]
async fn a_command_after_its_base_was_pruned_takes_a_new_one() {
    let fixture = fixture().await;
    fixture.write("lib.rs", "a\n");
    fixture.command("1", "lib.rs", "a\nb\n").await;
    // A prune deletes the snapshot, which no ref keeps.
    let id = fixture.workspace.id.clone();
    let gone = "5b825dc652cb6eb9a060e55bf8d69288fbee5905";
    (fixture.manager.store)
        .write(move |tx| baselines::set_base(tx, &id, gone))
        .await
        .unwrap();
    fixture.edit("lib.rs", "a\nb\n", "a\nb\nc\n").await;
    fixture.command("2", "lib.rs", "a\nb\nc\nd\n").await;
    fixture.command("3", "lib.rs", "a\nb\nc\nd\ne\n").await;
    assert_eq!(
        fixture.recorded().await,
        [
            "1 agent text lib.rs:2",
            "2 agent text lib.rs:3",
            "3 agent text lib.rs:4",
            "4 agent text lib.rs:5",
        ]
    );
}

#[tokio::test]
async fn an_edit_to_a_file_git_ignores_is_not_recorded() {
    let fixture = fixture().await;
    fixture.write(".gitignore", ".env\n");
    fixture.command("1", "lib.rs", "a\n").await;
    fixture.edit(".env", "", "TOKEN=1\n").await;
    fixture.command("2", "lib.rs", "a\nb\n").await;
    assert_eq!(
        fixture.recorded().await,
        ["1 agent text lib.rs:1", "2 agent text lib.rs:2"]
    );
}

#[tokio::test]
async fn the_user_s_edit_before_an_edit_tool_s_is_someone_else_s() {
    let fixture = fixture().await;
    fixture.command("1", "lib.rs", "a\nb\n").await;
    // The user edits the file, then the agent's edit tool edits it too.
    fixture.write("lib.rs", "a\nb\nuser\n");
    fixture
        .edit("lib.rs", "a\nb\nuser\n", "agent\na\nb\nuser\n")
        .await;
    fixture
        .command("2", "lib.rs", "agent\na\nb\nuser\nmore\n")
        .await;
    assert_eq!(
        fixture.recorded().await,
        [
            "1 agent text lib.rs:1-2",
            "2 others text lib.rs:3",
            "3 agent text lib.rs:1",
            "4 agent text lib.rs:5",
        ]
    );
}

#[tokio::test]
async fn what_a_running_command_wrote_before_an_edit_stays_the_agent_s() {
    let fixture = fixture().await;
    fixture.command("1", "lib.rs", "a\n").await;
    fixture.report(ToolEdit::Starts { call: "2".into() }).await;
    // The command writes the file, and an edit tool edits it meanwhile.
    fixture.write("lib.rs", "a\ncommand\n");
    fixture
        .edit("lib.rs", "a\ncommand\n", "edit\na\ncommand\n")
        .await;
    fixture.report(ToolEdit::Ends { call: "2".into() }).await;
    assert_eq!(
        fixture.recorded().await,
        [
            "1 agent text lib.rs:1",
            "2 agent text lib.rs:2",
            "3 agent text lib.rs:1",
        ]
    );
}

#[tokio::test]
async fn a_file_without_hunks_is_recorded_with_its_kind_and_size() {
    let fixture = fixture().await;
    fixture.write(".gitattributes", "*.lock linguist-generated\n");
    fixture.report(ToolEdit::Starts { call: "1".into() }).await;
    fixture.write("Cargo.lock", "version = 4\n");
    fs::write(fixture.workspace.path.join("logo.png"), b"\x89PNG\0").unwrap();
    fixture.report(ToolEdit::Ends { call: "1".into() }).await;
    let edits = (fixture.manager.store).read(records::every).await.unwrap();
    let files: Vec<(&str, EditKind, Option<u64>, EditAuthor)> = (edits.iter())
        .map(|edit| (edit.latest.path.as_str(), edit.kind, edit.size, edit.author))
        .collect();
    assert_eq!(
        files,
        [
            (
                "Cargo.lock",
                EditKind::Generated,
                Some(12),
                EditAuthor::Agent
            ),
            ("logo.png", EditKind::Binary, Some(5), EditAuthor::Agent),
        ]
    );
}

impl Fixture {
    pub(crate) async fn switch(&self, thread: Option<&Thread>) {
        let number = thread.map(|thread| ThreadNumber::Full(thread.number));
        let own = SpaceSelector::id(&self.workspace.id);
        let switched =
            self.manager
                .coordination
                .switch_thread(&*self.manager, &self.agent, &own, number);
        switched.await.unwrap();
    }
}

#[tokio::test]
async fn a_space_that_forwards_a_thread_works_for_it_no_longer() {
    let fixture = fixture().await;
    let manager = &fixture.manager;
    let parent = SpaceSelector::id(&fixture.workspace.id);
    let child = (manager.spaces.create_child(
        &**manager,
        &parent,
        "child".into(),
        None,
        Default::default(),
    ))
    .await
    .unwrap();
    let (to, child_agent) = (
        SpaceSelector::id(&child.id),
        caller_in(&SpaceSelector::id(&child.id)),
    );
    let opened = manager.coordination.open_thread(
        &**manager,
        &fixture.agent,
        ThreadOpening::named("Lex it"),
        Some(ThreadKind::Request),
        Some(&to),
        &WrittenIn::HERE,
    );
    let number = ThreadNumber::Full(opened.await.unwrap().number);
    (manager
        .coordination
        .switch_thread(&**manager, &child_agent, &to, Some(number)))
    .await
    .unwrap();
    (manager.coordination.forward_thread(
        &**manager,
        &child_agent,
        number,
        None,
        None,
        false,
        &WrittenIn::HERE,
    ))
    .await
    .unwrap();
    assert_eq!(
        manager
            .coordination
            .current_thread(&**manager, &child_agent, &to)
            .await
            .unwrap(),
        None
    );
}

#[tokio::test]
async fn a_thread_shows_its_edits_and_whether_its_holder_works_for_it() {
    let fixture = fixture().await;
    let (manager, agent) = (&fixture.manager, &fixture.agent);
    let to = SpaceSelector::id(&fixture.workspace.id);
    let opened = manager.coordination.open_thread(
        &**manager,
        Caller::root(),
        ThreadOpening::named("Fix the parser"),
        Some(ThreadKind::Request),
        Some(&to),
        &WrittenIn::HERE,
    );
    let thread = opened.await.unwrap();
    let number = ThreadNumber::Full(thread.number);
    let asked = NewPost {
        text: "Please".into(),
        ..NewPost::default()
    };
    (manager.coordination.post_to_thread(
        &**manager,
        Caller::root(),
        number,
        asked,
        Vec::new(),
        Vec::new(),
        Vec::new(),
        &WrittenIn::HERE,
    ))
    .await
    .unwrap();
    let delivered = manager
        .agents
        .agent_messages(&**manager, &to)
        .await
        .unwrap();
    let switch = format!("shoal thread switch {}", thread.number.thread());
    assert!(delivered[0].message.contains(&switch), "{delivered:?}");

    fixture.switch(Some(&thread)).await;
    fixture.write("lib.rs", "a\n");
    fixture.command("1", "lib.rs", "a\nb\nc\n").await;
    let done = NewPost {
        text: "Done".into(),
        ..NewPost::default()
    };
    (manager.coordination.post_to_thread(
        &**manager,
        agent,
        number,
        done,
        Vec::new(),
        Vec::new(),
        Vec::new(),
        &WrittenIn::HERE,
    ))
    .await
    .unwrap();
    let shown = manager
        .coordination
        .thread(&**manager, Caller::root(), number)
        .await
        .unwrap();
    assert_eq!(shown.status(), ThreadStatus::Working);
    let entries: Vec<String> = (shown.edits.iter())
        .map(|entry| entry.numbers_text())
        .collect();
    assert_eq!(entries, ["1"]);
    let told = manager.notifications.list(true, 10).await.unwrap();
    let size = (told.iter()).find(|alert| alert.message.contains("Done"));
    assert!(
        size.unwrap().message.contains("1 file changed, +2 −0"),
        "{told:?}"
    );
}

#[tokio::test]
async fn an_edit_s_lines_follow_its_code_and_its_version_stays_kept() {
    let fixture = fixture().await;
    fixture.write("lib.rs", "a\nb\n");
    fixture.edit("lib.rs", "a\nb\n", "a\nb\nc\n").await;
    // Lines added above it move it down, once the agent commits it too.
    fixture.write("lib.rs", "z\na\nb\nc\n");
    let lines = |edits: Vec<Edit>| edits[0].latest.to_string();
    let filter = EditFilter::default;
    let edits = fixture
        .manager
        .coordination
        .edits(&*fixture.manager, &fixture.agent, filter())
        .await
        .unwrap();
    assert_eq!(lines(edits), "lib.rs:4");
    let repository = fixture.workspace.repository_id().clone();
    let repo = fixture
        .manager
        .repositories
        .repository(&repository)
        .await
        .unwrap();
    let reference = crate::git::code_versions::reference(fixture.workspace.id.as_str());
    let kept = crate::git::code_versions::kept(&repo.path, &reference)
        .await
        .unwrap();
    assert_eq!(
        kept.len(),
        2,
        "the version it made and the one it was followed to"
    );
}

/// A thread that outlives the space that made its edits names that space
/// by the name its removal event keeps, and by none once retention forgets the
/// space's events, as `Manager::expire_events` does.
#[tokio::test]
async fn a_removed_spaces_edits_lose_its_name_once_its_events_expire() {
    use crate::removal::{InspectionPolicy, UnsavedWork};
    use shoal_protocol::subscriptions::records::Record;
    let fixture = fixture().await;
    let (manager, agent) = (&fixture.manager, &fixture.agent);
    let asker = crate::daemon::test_support::chat(manager, "asker", "chat", None, None).await;
    let asker = caller_in(&SpaceSelector::id(&asker.id));
    let to = SpaceSelector::id(&fixture.workspace.id);
    let opened = manager.coordination.open_thread(
        &**manager,
        &asker,
        ThreadOpening::named("Fix the parser"),
        Some(ThreadKind::Request),
        Some(&to),
        &WrittenIn::HERE,
    );
    let thread = opened.await.unwrap();
    fixture.switch(Some(&thread)).await;
    fixture.write("lib.rs", "a\n");
    fixture.command("1", "lib.rs", "a\nb\n").await;
    let done = NewPost {
        text: "Done".into(),
        ..NewPost::default()
    };
    let number = ThreadNumber::Full(thread.number);
    (manager.coordination)
        .post_to_thread(
            &**manager,
            agent,
            number,
            done,
            Vec::new(),
            Vec::new(),
            Vec::new(),
            &WrittenIn::HERE,
        )
        .await
        .unwrap();
    (manager.spaces)
        .remove_selected(
            &**manager,
            &to,
            UnsavedWork::All,
            InspectionPolicy::IncludeDirectoryProcesses,
        )
        .await
        .unwrap();
    let edits_named = || async {
        let current = manager.view.current().await.unwrap();
        let found = (current.records.members()).find_map(|member| match &member.record {
            Record::Thread(held) if held.id == thread.id => Some(held.edits.clone()),
            _ => None,
        });
        let entries = found.expect("the view holds the thread");
        (entries.iter())
            .map(|entry| entry.space.name.as_ref().map(ToString::to_string))
            .collect::<Vec<_>>()
    };
    assert_eq!(edits_named().await, [Some("work".to_owned())]);
    // Once the workspace is forgotten, the asker is the thread's only
    // holder, so the asker's hold keeps the thread.
    let held = manager
        .coordination
        .hold_thread(&**manager, &asker, number, None);
    held.await.unwrap();
    let id = fixture.workspace.id.clone();
    (manager.store)
        .write(move |db| {
            let at = crate::time::UnixTime::EPOCH;
            shoal_store::test_support::seeds::expire_removal_record(db, &id, at);
            shoal_store::test_support::journal::retime_deletion(db, &id, at)
        })
        .await
        .unwrap();
    manager.spaces.expire_checkpoints(&**manager).await.unwrap();
    manager.expire_events().await.unwrap();

    assert_eq!(edits_named().await, [None]);
}

#[tokio::test]
async fn an_edit_wakes_neither_admission_nor_a_waiting_preparation() {
    let fixture = fixture().await;
    let manager = &fixture.manager;
    let (mut admission, mut preparations) =
        shoal_agents::queued_starts::watch_inputs(&manager.agents, &**manager);
    fixture.write("lib.rs", "a\n");

    fixture.edit("lib.rs", "a\n", "a\nb\n").await;

    assert_eq!(admission.drain(), None);
    assert_eq!(preparations.drain(), None);
}
