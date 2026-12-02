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
            tx.execute_batch(
                "INSERT INTO threads(id,space_number,number) VALUES (1,1,1);
                 INSERT INTO thread_states(id,space_id,opener,opener_id,holder_id,record)
                     VALUES (1,'w','space','w','00000000-0000-0000-0000-000000000000',
                         '{\"kind\":\"question\",\"name\":\"Which?\",\"created_at\":1}');",
            )?;
            let number = |item| shoal_protocol::item_numbers::ItemNumber {
                space: 1.into(),
                item,
            };
            let space = "w".into();
            seeds::access_request(tx, "action", &space, ("action/merge", "merge"), number(2))?;
            seeds::access_request(tx, "port", &space, ("port/web", "web"), number(3))?;
            let replaced =
                crate::conversions::record::replace_workspace(tx, &*records, &"w".into(), &chat)?;
            let mut kept: Vec<(String, String)> = tx
                .prepare(
                    "SELECT 'thread',space_id FROM thread_states
                     UNION ALL SELECT id,space_id FROM access_requests",
                )?
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<rusqlite::Result<_>>()?;
            kept.sort();
            Ok((kept, replaced))
        })
        .await
        .unwrap();
    let owned = |item: &str| (item.to_owned(), "w".to_owned());
    // A request for the worktree's port goes with it.
    assert_eq!(kept, [owned("action"), owned("thread")]);
    // It decided none of them, and passes none on.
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
            type Columns = (String, Option<String>, Option<String>);
            let read = |tx: &rusqlite::Connection| -> rusqlite::Result<Columns> {
                tx.query_row(
                    "SELECT id,within_id,root_dir FROM spaces WHERE id='c'",
                    [],
                    |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
                )
            };
            let before = read(tx)?;
            let kept = super::chat_row(tx, &id)?;
            tx.execute("UPDATE spaces SET root_dir=NULL WHERE id='c'", [])?;
            super::give_back_chat_row(tx, &id, &kept)?;
            Ok((serde_json::to_value(&kept)?, before, read(tx)?))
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
            super::relocated_chat(tx, &"c".into(), None)
        })
        .await
        .unwrap();

    assert_eq!(relocated, FollowUps::wake(Wake::Agents));
}
