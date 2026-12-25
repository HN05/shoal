use crate::conversions::record::ChatRow;
use crate::follow_ups::FollowUps;
use crate::stand_in::Fixture;
use shoal_daemon_base::signals::Wake;
use shoal_store::test_support::seeds;

#[test]
fn a_chat_row_keeps_its_scope_token_typed_and_out_of_its_debug() {
    let row: ChatRow = serde_json::from_value(
        serde_json::json!({"id": "c", "mode": "chat", "scope_token": "secret-token"}),
    )
    .unwrap();

    let shown = format!("{row:?}");
    let stored = serde_json::to_value(&row).unwrap();

    assert!(!shown.contains("secret-token"), "{shown}");
    assert_eq!(stored["scope_token"], "secret-token");
    assert_eq!(stored["id"], "c");
}

#[tokio::test]
async fn a_workspace_becoming_a_chat_keeps_its_threads_and_requests_to_take_actions() {
    let manager = Fixture::new().await;
    let chat = crate::conversions::pending::ConvertedChat {
        agent: "claude".into(),
        execution: shoal_ids::execution_ids::ExecutionId::generate(),
        origin: None,
        mode: crate::model::chat_mode(),
        narrowing: Default::default(),
    };
    let records = manager.spaces.records.clone();
    let (kept, replaced): (Vec<(String, String)>, _) = (manager.store)
        .write(move |tx| {
            seeds::ready_workspace(tx, "repo", "w", "fix")?;
            let removing = crate::state::WorkspaceState::Removing;
            shoal_store::test_support::lifecycles::put_workspace(tx, &"w".into(), removing)?;
            let number = |item| shoal_protocol::item_numbers::ItemNumber {
                space: 1.into(),
                item,
            };
            let space = "w".into();
            let coordination = shoal_coordination::test_support::access_request;
            shoal_coordination::test_support::thread(tx, &space, number(1))?;
            coordination(tx, "action", &space, ("action/merge", "merge"), number(2))?;
            coordination(tx, "port", &space, ("port/web", "web"), number(3))?;
            let replaced = crate::conversions::record::replace_workspace(
                tx,
                &*records,
                &"w".into(),
                crate::lifecycle::Chat {
                    mode: &chat.mode,
                    narrowing: chat.narrowing,
                    restart: Some(&chat.execution),
                },
            )?;
            let threads = shoal_coordination::test_support::thread_numbers(&tx.read(), &space)?;
            let mut kept: Vec<(String, String)> = (threads.iter())
                .map(|_| ("thread".to_owned(), space.to_string()))
                .collect();
            let requests = shoal_coordination::test_support::request_owners(tx)?;
            kept.extend(
                requests
                    .into_iter()
                    .map(|(key, owner)| (key, owner.to_string())),
            );
            kept.sort();
            Ok((kept, replaced))
        })
        .await
        .unwrap();
    let owned = |item: &str| (item.to_owned(), "w".to_owned());
    assert_eq!(kept, [owned("action"), owned("thread")]);
    let released = crate::approvals::Released {
        above: shoal_ids::space_ids::SpaceId::root(),
        requests: Vec::new(),
    };
    let passed_on = FollowUps::call(crate::follow_ups::FollowUp::PassOnReleased(released));
    assert_eq!(replaced, passed_on);
}

#[tokio::test]
async fn a_chat_s_row_kept_by_a_conversion_gives_back_where_it_ran() {
    let manager = Fixture::new().await;
    let (kept, before, after) = (manager.store)
        .write(|tx| {
            let root = std::path::Path::new("/root");
            let chat = shoal_protocol::test_support::chat("c", None, "chat", root);
            seeds::chat(tx, &chat)?;
            let id = "c".into();
            let read = |tx: &shoal_store::Write<'_>| {
                let state = tx.state();
                let space = shoal_store::spaces::space(&state, &id).cloned();
                space.map(|space| (space.id, space.root_dir))
            };
            let before = read(tx);
            let kept = super::chat_row(&tx.state(), &id)?;
            crate::spaces::records::update_space(tx, &id, |row| row.root_dir = None);
            super::give_back_chat_row(tx, &id, &kept)?;
            Ok((serde_json::to_value(&kept)?, before, read(tx)))
        })
        .await
        .unwrap();

    assert_eq!(after, before);
    assert_eq!(kept["mode"], "chat");
    assert_eq!(kept["root_dir"], "/root");
}

#[tokio::test]
async fn ending_a_conversion_into_the_chat_wakes_the_waits_for_its_agent() {
    let manager = Fixture::new().await;
    let relocated = (manager.store)
        .write(move |tx| {
            let root = std::path::Path::new("/root");
            let chat = shoal_protocol::test_support::chat("c", None, "chat", root);
            seeds::chat(tx, &chat)?;
            super::relocated_chat(tx, &"c".into(), None, None)
        })
        .await
        .unwrap();

    assert_eq!(relocated, FollowUps::wake(Wake::Agents));
}

#[test]
fn a_chat_s_completion_given_back_replaces_the_workspace_s_without_a_withdrawal()
-> anyhow::Result<()> {
    use crate::migrations::TESTED;
    use shoal_store::test_support::{migrated_with, read_with, write_with};
    let mut db = migrated_with(TESTED)?;
    let id = shoal_ids::space_ids::SpaceId::from("w");
    let tx = write_with(&mut db, TESTED)?;
    seeds::bare_space(&tx, &id)?;
    crate::spaces::done::record_done(&tx, &id)?;
    tx.commit()?;
    let kept: super::KeptCompletion = serde_json::from_value(serde_json::json!({
        "record": {"head": "a".repeat(40), "cleanup": true, "integrated": false},
        "cause": "manual"
    }))?;

    let tx = write_with(&mut db, TESTED)?;
    super::give_back_completion(&tx, &id, &kept)?;
    tx.commit()?;

    let kinds = shoal_store::test_support::journal::kinds(&db, &id)?;
    assert_eq!(kinds, ["created", "completed", "completed"]);
    let recorded = crate::spaces::done::recorded(read_with(&db, TESTED)?.state(), &id);
    assert!(recorded.is_some_and(|completion| completion.cleanup));
    Ok(())
}

#[tokio::test]
async fn a_move_into_a_worktree_another_space_started_working_in_is_refused() {
    let manager = Fixture::new().await;
    let checkout = shoal_core::test_support::repository(manager.root.path(), "repo");
    let repo = manager
        .register_repository(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let create =
        |name: &'static str| manager.create_workspace(&repo.id, name.into(), None, None, None);
    let (fix, docs) = (create("fix").await.unwrap(), create("docs").await.unwrap());
    let worktree = fix.repository.worktree.id.clone();
    let read = crate::model::Access::Read;
    (manager.spaces)
        .set_worktree_access(&*manager, &docs.id, &worktree, read, None)
        .await
        .unwrap();

    let state = manager.store.state();
    let refused = super::ensure_moves_in(&state, &docs.id, &worktree).unwrap_err();

    assert!(
        refused.to_string().contains("fix started working in"),
        "{refused}"
    );
    assert!(super::ensure_moves_in(&state, &fix.id, &worktree).is_ok());
}
