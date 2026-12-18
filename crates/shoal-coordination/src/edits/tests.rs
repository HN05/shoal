use std::fs;

use shoal_ids::space_ids::SpaceNumber;
use shoal_protocol::{
    edits::{Edit, EditAuthor, EditNumber, RecordedToolEdit, ToolEdit},
    item_numbers::ItemNumber,
    model::Workspace,
    protocol::EditFilter,
    space_names::SpaceSelector,
    threads::{OutcomeKind, Resolving, Thread, ThreadKind, ThreadNumber, ThreadOpening},
};

use shoal_store::Write;

use super::{
    attribution, current_local_thread, current_thread_number,
    destination::{EditThread, RemoteThread},
    switching,
};
use crate::{scope::Caller, stand_in, time::UnixTime};

/// A workspace in a Git worktree whose agent's edits Shoal records.
struct Fixture {
    inner: stand_in::Fixture,
    workspace: Workspace,
    agent: Caller,
}

async fn fixture() -> Fixture {
    let inner = stand_in::Fixture::supplying(|daemon| {
        daemon.turn_records = Box::new(stand_in::turns::Idle);
    })
    .await;
    shoal_core::test_support::repository(inner.root.path(), "work");
    let workspace = inner.workspace("work", None).await;
    let agent = Caller::of_space(workspace.id.clone());
    Fixture {
        inner,
        workspace,
        agent,
    }
}

impl Fixture {
    fn write(&self, path: &str, contents: &str) {
        fs::write(self.workspace.path.join(path), contents).unwrap();
    }

    async fn report(&self, edit: ToolEdit) -> RecordedToolEdit {
        let coordination = &self.inner.coordination;
        let recorded = coordination.record_tool_edit(&*self.inner.daemon, &self.agent, edit);
        recorded.await.unwrap()
    }

    /// A command that writes `contents` to `path`.
    async fn command(&self, call: &str, path: &str, contents: &str) -> Vec<Edit> {
        self.report(ToolEdit::Starts { call: call.into() }).await;
        self.write(path, contents);
        self.report(ToolEdit::Ends { call: call.into() })
            .await
            .mixed
    }

    async fn thread(&self, name: &str) -> Thread {
        let opened = self.inner.coordination.open_thread(
            &*self.inner.daemon,
            &self.agent,
            ThreadOpening::named(name),
            Some(ThreadKind::Request),
            None,
        );
        opened.await.unwrap()
    }

    async fn switch(&self, thread: Option<&Thread>) {
        let number = thread.map(|thread| ThreadNumber::Full(thread.number));
        let own = SpaceSelector::id(&self.workspace.id);
        let switched =
            (self.inner.coordination).switch_thread(&*self.inner.daemon, &self.agent, &own, number);
        switched.await.unwrap();
    }

    /// Resolve `thread`, as its opener may once a caller checked that it
    /// takes edits.
    async fn resolve(&self, thread: &Thread) {
        let resolved = self.inner.coordination.resolve_thread(
            &*self.inner.daemon,
            &self.agent,
            ThreadNumber::Full(thread.number),
            Resolving {
                outcome: Some(OutcomeKind::Withdrawn),
                ..Resolving::default()
            },
        );
        resolved.await.unwrap();
    }

    /// The refusal `write` meets in a transaction of its own.
    async fn refusal<T: Send + 'static>(
        &self,
        write: impl FnOnce(&Write<'_>) -> anyhow::Result<T> + Send + 'static,
    ) -> String {
        let written = self.inner.coordination.store.write(write).await;
        format!("{:#}", written.err().expect("the write is refused"))
    }

    /// The numbers of the edits of `thread`.
    async fn of_thread(&self, thread: &Thread) -> Vec<u32> {
        let filter = EditFilter {
            thread: Some(ThreadNumber::Full(thread.number)),
            ..EditFilter::default()
        };
        let coordination = &self.inner.coordination;
        let edits = coordination.edits(&*self.inner.daemon, &self.agent, filter);
        let edits = edits.await.unwrap();
        edits.iter().map(|edit| edit.number).collect()
    }
}

fn own(numbers: &[u32]) -> Vec<EditNumber> {
    numbers.iter().copied().map(EditNumber::Own).collect()
}

#[tokio::test]
async fn edits_go_to_the_thread_switched_to_and_move_as_the_agent_says() {
    let fixture = fixture().await;
    let (agent, coordination) = (&fixture.agent, &fixture.inner.coordination);
    let daemon = &*fixture.inner.daemon;
    let first = fixture.thread("Parse it").await;
    let second = fixture.thread("Lex it").await;
    fixture.switch(Some(&first)).await;
    fixture.write("lib.rs", "a\n");
    fixture.command("1", "lib.rs", "a\nb\n").await;
    // Someone else's edit between tool calls goes to no thread.
    fixture.write("notes.md", "notes\n");
    fixture.command("2", "lib.rs", "a\nb\nc\n").await;
    assert_eq!(fixture.of_thread(&first).await, [1, 3]);

    let (first_number, second_number) = (
        ThreadNumber::Full(first.number),
        ThreadNumber::Full(second.number),
    );
    let (two, three) = (own(&[2]), own(&[3]));
    let claimed = coordination.claim_edits(daemon, agent, None, &two, Some(second_number));
    assert_eq!(claimed.await.unwrap()[0].author, EditAuthor::Agent);
    let added = coordination.add_edits(daemon, agent, second_number, None, &three);
    added.await.unwrap();
    assert_eq!(fixture.of_thread(&first).await, [1]);
    assert_eq!(fixture.of_thread(&second).await, [2, 3]);
    let removed = coordination.remove_edits(daemon, agent, first_number, None, &three);
    assert!(removed.await.is_err(), "edit 3 is not in the first thread");
    let unclaimed = coordination
        .unclaim_edits(daemon, agent, None, &three)
        .await
        .unwrap();
    assert_eq!(
        (unclaimed[0].author, unclaimed[0].thread),
        (EditAuthor::Others, None)
    );

    // Resolving the thread switched to leaves the agent in none.
    let resolved = coordination.resolve_thread(
        daemon,
        agent,
        first_number,
        Resolving {
            outcome: Some(OutcomeKind::Withdrawn),
            ..Resolving::default()
        },
    );
    resolved.await.unwrap();
    let own_space = SpaceSelector::id(&fixture.workspace.id);
    assert_eq!(
        coordination
            .current_thread(daemon, agent, &own_space)
            .await
            .unwrap(),
        None
    );
    let switched = coordination.switch_thread(daemon, agent, &own_space, Some(first_number));
    assert!(switched.await.is_err(), "a resolved thread takes no edits");
}

#[tokio::test]
async fn a_command_s_edit_of_a_file_the_user_edited_meanwhile_is_mixed() {
    let fixture = fixture().await;
    fixture.write("lib.rs", "a\n");
    fixture.write("main.rs", "fn main() {}\n");
    fixture.report(ToolEdit::Starts { call: "1".into() }).await;
    let edited = vec![fixture.workspace.path.join("lib.rs")];
    let inner = &fixture.inner;
    let reported = inner
        .coordination
        .report_edits(&*inner.daemon, Caller::root(), edited);
    reported.await.unwrap();
    fixture.write("lib.rs", "a\nb\n");
    fixture.write("main.rs", "fn main() { run() }\n");
    let mixed = fixture
        .report(ToolEdit::Ends { call: "1".into() })
        .await
        .mixed;
    let paths: Vec<&str> = mixed.iter().map(|edit| edit.latest.path.as_str()).collect();
    assert_eq!(paths, ["lib.rs"]);
}

#[tokio::test]
async fn the_agent_hears_once_of_build_output_a_command_left_untracked() {
    let fixture = fixture().await;
    let build = fixture.workspace.path.join("target-opt1");
    fs::create_dir(&build).unwrap();
    let tag = "Signature: 8a477f597d28d172789f06886806bc55\n";
    fs::write(build.join("CACHEDIR.TAG"), tag).unwrap();
    fs::write(build.join("app"), "built\n").unwrap();

    fixture.report(ToolEdit::Starts { call: "1".into() }).await;
    let first = fixture.report(ToolEdit::Ends { call: "1".into() }).await;
    assert_eq!(first.left_out.cache_dirs, ["target-opt1"]);
    assert!(first.mixed.is_empty(), "{first:?}");
    fixture.report(ToolEdit::Starts { call: "2".into() }).await;
    let second = fixture.report(ToolEdit::Ends { call: "2".into() }).await;
    assert!(second.left_out.is_empty(), "{second:?}");
}

#[tokio::test]
async fn an_unknown_remote_number_keeps_the_selection_and_never_forwards_the_switch() {
    let fixture = fixture().await;
    let local = fixture.thread("Parse it").await;
    fixture.switch(Some(&local)).await;
    let own = SpaceSelector::id(&fixture.workspace.id);
    let missing = "s99/t1".parse().unwrap();
    let coordination = &fixture.inner.coordination;
    let daemon = &*fixture.inner.daemon;
    let refused = coordination
        .switch_thread(daemon, &fixture.agent, &own, Some(missing))
        .await
        .unwrap_err();
    assert_eq!(
        crate::refusal::Refusal::absent_space(&refused),
        None,
        "{refused:#}"
    );
    let kept = coordination
        .current_thread(daemon, &fixture.agent, &own)
        .await
        .unwrap();
    assert_eq!(kept.map(|thread| thread.id), Some(local.id));
}

#[tokio::test]
async fn a_switch_to_a_thread_resolved_since_it_was_checked_is_refused() {
    let fixture = fixture().await;
    let thread = fixture.thread("Parse it").await;
    fixture.resolve(&thread).await;
    let (space, id) = (fixture.workspace.id.clone(), thread.id);
    let refused = (fixture
        .refusal(move |tx| switching::switch(tx, &space, Some(EditThread::Local(id)))))
    .await;
    assert!(refused.contains("is resolved"), "{refused}");
    let own = SpaceSelector::id(&fixture.workspace.id);
    let coordination = &fixture.inner.coordination;
    let current = coordination.current_thread(&*fixture.inner.daemon, &fixture.agent, &own);
    assert_eq!(current.await.unwrap(), None);
}

#[tokio::test]
async fn a_claim_for_a_thread_resolved_since_it_was_checked_is_refused() {
    let fixture = fixture().await;
    let thread = fixture.thread("Parse it").await;
    fixture.write("lib.rs", "a\n");
    fixture.command("1", "lib.rs", "a\nb\n").await;
    fixture.resolve(&thread).await;
    let (named, id) = (vec![(fixture.workspace.id.clone(), 1)], thread.id);
    let refused = (fixture
        .refusal(move |tx| attribution::claim(tx, &named, Some(EditThread::Local(id)))))
    .await;
    assert!(refused.contains("is resolved"), "{refused}");
    assert!(fixture.of_thread(&thread).await.is_empty());
}

#[tokio::test]
async fn an_addition_to_a_thread_resolved_since_it_was_checked_is_refused() {
    let fixture = fixture().await;
    let thread = fixture.thread("Parse it").await;
    fixture.write("lib.rs", "a\n");
    fixture.command("1", "lib.rs", "a\nb\n").await;
    fixture.resolve(&thread).await;
    let (named, id) = (vec![(fixture.workspace.id.clone(), 1)], thread.id);
    let refused =
        (fixture.refusal(move |tx| attribution::add(tx, &named, EditThread::Local(id)))).await;
    assert!(refused.contains("is resolved"), "{refused}");
    assert!(fixture.of_thread(&thread).await.is_empty());
}

impl Fixture {
    /// Forget the workspace's edits, as once no record of it is left, and
    /// return the numbers of the edits it keeps and whether its numbering
    /// stays.
    async fn forget_space(&self) -> (Vec<u32>, bool) {
        let space = self.workspace.id.clone();
        let forgotten = self.inner.coordination.store.write(move |tx| {
            super::records::forget_space(tx, &space)?;
            let numbers = (super::records::every(&tx.read())?.into_iter())
                .map(|edit| edit.number)
                .collect();
            let numbered = tx.state();
            let numbered = numbered.get::<super::records::NumberingKind>(&space.as_str().into());
            Ok((numbers, numbered.is_some()))
        });
        forgotten.await.unwrap()
    }
}

#[tokio::test]
async fn forgetting_a_space_keeps_the_edits_a_thread_holds_and_their_numbering() {
    let fixture = fixture().await;
    let thread = fixture.thread("Parse it").await;
    fixture.switch(Some(&thread)).await;
    fixture.write("lib.rs", "a\n");
    fixture.command("1", "lib.rs", "a\nb\n").await;
    fixture.switch(None).await;
    fixture.command("2", "lib.rs", "a\nb\nc\n").await;
    assert_eq!(fixture.forget_space().await, (vec![1], true));
}

#[tokio::test]
async fn an_edit_outlives_its_deleted_thread_for_no_thread() {
    let fixture = fixture().await;
    let (agent, coordination) = (&fixture.agent, &fixture.inner.coordination);
    let thread = fixture.thread("Parse it").await;
    fixture.switch(Some(&thread)).await;
    fixture.write("lib.rs", "a\n");
    fixture.command("1", "lib.rs", "a\nb\n").await;
    fixture.switch(None).await;
    fixture.command("2", "lib.rs", "a\nb\nc\n").await;
    let (number, two) = (ThreadNumber::Full(thread.number), own(&[2]));
    let claimed = coordination.claim_edits(&*fixture.inner.daemon, agent, None, &two, Some(number));
    claimed.await.unwrap();
    let id = thread.id;
    let left = coordination.store.write(move |tx| {
        crate::threads::delete_threads(tx, &[id])?;
        super::records::every(&tx.read())
    });
    let threads: Vec<_> = left
        .await
        .unwrap()
        .into_iter()
        .map(|edit| (edit.number, edit.thread))
        .collect();
    assert_eq!(threads, [(1, None), (2, None)]);
}

#[tokio::test]
async fn forgetting_a_space_without_a_kept_edit_drops_its_numbering() {
    let fixture = fixture().await;
    fixture.write("lib.rs", "a\n");
    fixture.command("1", "lib.rs", "a\nb\n").await;
    assert_eq!(fixture.forget_space().await, (vec![], false));
}

#[tokio::test]
async fn a_thread_that_leaves_the_switched_space_ends_its_switch() {
    let fixture = fixture().await;
    let thread = fixture.thread("Parse it").await;
    fixture.switch(Some(&thread)).await;
    let (space, id) = (fixture.workspace.id.clone(), thread.id);
    let switched = fixture.inner.coordination.store.write(move |tx| {
        super::records::drop_stale_switches(tx, id)?;
        let kept = super::records::current_thread(&tx.state(), &space);
        // Space 0, the user, opens and holds it now.
        crate::threads::give_to_user(tx, id)?;
        super::records::drop_stale_switches(tx, id)?;
        Ok((kept, super::records::current_thread(&tx.state(), &space)))
    });
    assert_eq!(switched.await.unwrap(), (Some(EditThread::Local(id)), None));
}

impl Fixture {
    /// The range of edit numbers each entry of the workspace holds, in
    /// order.
    async fn entries(&self) -> Vec<(u32, u32)> {
        let state = self.inner.coordination.store.state();
        super::records::entry_ranges(&state, &self.workspace.id)
    }

    /// Record one entry of an edit tool's hunk to `path`, made at `at`, for
    /// `thread`.
    async fn record_at(&self, path: &str, at: UnixTime, thread: Option<&Thread>) {
        let made = super::records::Made {
            space_id: self.workspace.id.clone(),
            repository_id: self.workspace.repository_id().clone(),
            commit: None,
            at,
        };
        let edit = super::records::NewEdit {
            author: EditAuthor::Agent,
            kind: shoal_protocol::edits::EditKind::Text,
            path: path.into(),
            hunk: Some(shoal_protocol::edits::Hunk::created("line\n")),
            blob: None,
            size: None,
        };
        let thread = thread.map(|thread| thread.id);
        let recorded = self
            .inner
            .coordination
            .store
            .write(move |tx| super::records::record(tx, &made, (None, None), thread, &[edit]));
        recorded.await.unwrap();
    }

    /// The numbers of every edit the store keeps.
    async fn kept(&self) -> Vec<u32> {
        let every = self.inner.coordination.store.read(super::records::every);
        (every.await.unwrap().iter())
            .map(|edit| edit.number)
            .collect()
    }
}

#[tokio::test]
async fn an_edit_wakes_its_index_watch_and_leaves_unrelated_store_watches_asleep() {
    use shoal_store::agent_queue::AgentQueueKind;
    use shoal_store::space_records::SpaceKind;
    use shoal_store::test_support::watches::wait;
    use shoal_store::watches::Interest;
    use shoal_store::{Key, RecordedExecutionKind};

    let fixture = fixture().await;
    let store = &fixture.inner.coordination.store;
    let space = Key::from(fixture.workspace.id.as_str());
    let mut queue = store.watch_records([Interest::all::<AgentQueueKind>()]);
    let mut executions = store.watch_records([Interest::all::<RecordedExecutionKind>()]);
    let mut status = store.watch_records([Interest::one::<SpaceKind>(space)]);
    let mut edits = store.watch_records([Interest::all::<super::records::EntryKind>()]);
    let mut alerts = store.watch_records(shoal_daemon_base::alerts::reporting::interests());
    let mut waiting = store.watch_records(
        crate::threads::turns::interests()
            .into_iter()
            .chain([crate::approvals::row::pending::interest()]),
    );
    let alerts = wait(&mut alerts);
    let waiting = wait(&mut waiting);
    let queue = wait(&mut queue);
    let executions = wait(&mut executions);
    let status = wait(&mut status);
    let edits = wait(&mut edits);

    fixture.record_at("lib.rs", UnixTime::now(), None).await;

    assert_eq!(edits.wakes(), 1);
    assert_eq!(alerts.wakes(), 0);
    assert_eq!(waiting.wakes(), 0);
    assert_eq!(queue.wakes(), 0);
    assert_eq!(executions.wakes(), 0);
    assert_eq!(status.wakes(), 0);
}

#[tokio::test]
async fn a_tool_call_s_edits_are_one_entry() {
    let fixture = fixture().await;
    fixture.write("lib.rs", "a\n");
    fixture.report(ToolEdit::Starts { call: "1".into() }).await;
    fixture.write("lib.rs", "z\na\nb\n");
    fixture.write("main.rs", "fn main() {}\n");
    fixture.report(ToolEdit::Ends { call: "1".into() }).await;
    fixture.command("2", "lib.rs", "z\na\nb\nc\n").await;
    assert_eq!(fixture.entries().await, [(1, 3), (4, 4)]);
}

#[tokio::test]
async fn an_edit_followed_keeps_where_it_went_beside_where_it_was_made() {
    let fixture = fixture().await;
    fixture.write("lib.rs", "a\n");
    fixture.command("1", "lib.rs", "a\nb\n").await;
    fixture.write("lib.rs", "z\na\nb\n");
    let edits = fixture.inner.coordination.edits(
        &*fixture.inner.daemon,
        &fixture.agent,
        EditFilter::default(),
    );
    let edits = edits.await.unwrap();
    let placed: Vec<String> = (edits.iter())
        .map(|edit| format!("{} {}", edit.original, edit.latest))
        .collect();
    assert_eq!(placed, ["lib.rs:2 lib.rs:3"]);
    // The next read finds it where the state record left it.
    let filter = EditFilter::default();
    let edits = (fixture.inner.coordination).edits(&*fixture.inner.daemon, &fixture.agent, filter);
    assert_eq!(edits.await.unwrap()[0].latest.to_string(), "lib.rs:3");
}

#[tokio::test]
async fn the_edits_of_one_entry_are_followed_together() {
    let fixture = fixture().await;
    fixture.write("lib.rs", "a\nb\nc\n");
    fixture.command("1", "lib.rs", "a\nx\nb\nc\ny\n").await;
    fixture.write("lib.rs", "z\na\nx\nb\nc\ny\n");
    let edits = fixture.inner.coordination.edits(
        &*fixture.inner.daemon,
        &fixture.agent,
        EditFilter::default(),
    );
    let placed: Vec<String> = (edits.await.unwrap().iter())
        .map(|edit| format!("{} {}", edit.original, edit.latest))
        .collect();
    assert_eq!(placed, ["lib.rs:2 lib.rs:3", "lib.rs:5 lib.rs:6"]);
}

#[tokio::test]
async fn expiry_inside_a_block_keeps_the_entries_a_thread_or_a_post_keeps() {
    let fixture = fixture().await;
    let thread = fixture.thread("Parse it").await;
    let long_ago = UnixTime::now() - std::time::Duration::from_secs(3 * 24 * 60 * 60);
    fixture.record_at("a.rs", long_ago, Some(&thread)).await;
    fixture.record_at("b.rs", long_ago, None).await;
    fixture.record_at("c.rs", long_ago, None).await;
    let coordination = &fixture.inner.coordination;
    let posted = coordination.post_to_thread(
        &*fixture.inner.daemon,
        &fixture.agent,
        ThreadNumber::Full(thread.number),
        crate::threads::tests::post("See edit 2."),
        Vec::new(),
        Vec::new(),
        own(&[2]),
    );
    posted.await.unwrap();
    let store = &coordination.store;
    shoal_store::log::pack(store, UnixTime::now())
        .await
        .unwrap();
    let packed = store.read(|db| {
        use shoal_store::log::{EntryClass, Query, Sequence};
        let edits = Query {
            class: Some(EntryClass::Edit),
            ..Query::after(Sequence::START, 10)
        };
        let headers = shoal_store::log::headers(db, &edits)?;
        Ok(headers.iter().all(|header| header.block.is_some()))
    });
    assert!(packed.await.unwrap(), "the entries are packed");

    let repository = fixture.workspace.repository_id().clone();
    let expired = store.write(move |tx| super::records::expire(tx, &repository, UnixTime::now()));
    assert!(
        !expired.await.unwrap(),
        "one batch takes every expired entry"
    );
    assert_eq!(fixture.kept().await, [1, 2]);
    assert_eq!(fixture.of_thread(&thread).await, [1]);
}

#[tokio::test]
async fn the_current_thread_gives_a_remote_thread_s_number_and_no_local_id() {
    let fixture = fixture().await;
    let local = fixture.thread("Parse it").await;
    fixture.switch(Some(&local)).await;
    let space = fixture.workspace.id.clone();
    let store = &fixture.inner.coordination.store;
    let current = |state: &shoal_store::State| {
        (
            current_thread_number(state, &space),
            current_local_thread(state, &space),
        )
    };
    let while_local = current(&store.state());
    let number = ItemNumber {
        space: SpaceNumber::new(7),
        item: 2,
    };
    let remote = EditThread::Remote(RemoteThread {
        space_id: "elsewhere".into(),
        id: 41,
        number,
    });
    let switched = space.clone();
    (store.write(move |tx| switching::switch(tx, &switched, Some(remote))))
        .await
        .unwrap();

    assert_eq!(while_local, (Some(local.canonical()), Some(local.id)));
    assert_eq!(current(&store.state()), (Some(number), None));
}
