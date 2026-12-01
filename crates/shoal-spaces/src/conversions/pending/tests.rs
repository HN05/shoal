use super::*;
use crate::stand_in::Fixture;
use serde_json::json;
use shoal_store::Write;

/// A narrowing that sets every permission.
fn every_permission() -> serde_json::Value {
    json!({
        "issue_open": "propose", "pr_open": "gate", "issue_other_repositories": "deny",
        "merge": "direct", "push": "deny", "api_writes": "deny", "daemon": "propose",
        "admin": "direct", "limits": "deny", "user_holds": "propose", "notifications": "deny",
        "decide": "direct", "ci_approve": "direct", "pr_review": "propose", "triggers": "deny",
    })
}

/// The narrowings that take the values [`every_permission`] leaves out,
/// each leaving out the permissions that one sets.
fn other_permissions() -> [serde_json::Value; 3] {
    [
        json!({"issue_open": "gate", "issue_other_repositories": "propose", "push": "propose",
            "notifications": "direct", "api_writes": "propose"}),
        json!({"issue_open": "direct", "issue_other_repositories": "gate", "push": "gate",
            "api_writes": "direct"}),
        json!({"issue_other_repositories": "direct", "push": "direct"}),
    ]
}

/// Conversions as their rows keep them, which take every part of their
/// shape.
pub(super) fn samples() -> Vec<Pending> {
    let [some, more, rest] = other_permissions();
    let completion = |cause: &str| {
        json!({"record": {"head": "a".repeat(40), "cleanup": true, "integrated": false},
            "cause": cause})
    };
    let mut samples = vec![
        json!({
            "mode": "worker",
            "chat": {"scope_token": "token", "id": "c", "within_id": "w",
                "root_dir": "/home/user", "mode": "chat", "narrowing": every_permission(),
                "space_completion": {"record": {"head": "a".repeat(40), "cleanup": true,
                    "integrated": true, "results": [{"id": 3, "name": "report.md"}],
                    "summary": "found it"}, "error": "cleanup failed", "cause": "manual"}},
            "execution": "e1", "prepared": true, "hook_failure": "the hook failed",
            "carrying": {"model": {"model": "opus", "effort": "high"},
                "taking": {"agent": "codex", "mode": "worker", "model": {"model": "gpt"},
                    "narrowing": some, "note": "Carry on"}},
        }),
        json!({"mode": "worker", "chat": {"id": "c", "mode": "chat"}, "execution": "e2"}),
        json!({
            "chat": {"agent": "claude", "execution": "e3",
                "origin": {"host": "rex", "place": "block:1", "group": "session:01a1",
                    "data": {"bin_dir": "/usr/bin"}, "owned": true, "instance": "2",
                    "nested": {"host": "zmx", "place": "chat-1", "nested": {"host": "herdr"}}},
                "mode": "chat", "narrowing": more},
            "held": true, "carrying": {"model": {"effort": "low"}},
        }),
        json!({"chat": {"agent": "claude", "execution": "e4", "origin": null, "mode": "chat",
            "narrowing": {}}, "carrying": {"taking": {"agent": "claude", "mode": "chat",
                "model": {}, "narrowing": rest}}}),
        json!({"execution": "e5", "taking": {"agent": "codex", "mode": "worker",
            "model": {"model": "gpt", "effort": "low"}, "narrowing": {}}, "held": true}),
        json!({"execution": "e6", "taking": {"agent": "codex", "mode": "worker",
            "model": {}, "narrowing": {"merge": "propose"}}}),
    ];
    let hosts = ["tmux", "terminal", "zellij"];
    samples.extend(hosts.iter().map(|host| {
        json!({"chat": {"agent": "claude", "execution": "e7", "origin": {"host": host},
            "mode": "chat", "narrowing": {}}})
    }));
    let causes = [
        "idle",
        "issue",
        "pr",
        "completion",
        "missing_directory",
        "disk_space",
        "merged",
        "removed",
        "parent",
        "repository",
        "parent_completion",
        "start_failed",
        "blocker",
        "absorbed",
    ];
    samples.extend(causes.iter().map(|cause| {
        json!({"mode": "worker", "chat": {"id": "c", "mode": "chat",
            "space_completion": completion(cause)}, "execution": "e8"})
    }));
    serde_json::from_value(serde_json::Value::Array(samples)).unwrap()
}

fn to_workspace() -> ToWorkspace {
    ToWorkspace {
        mode: crate::model::chat_mode(),
        chat: serde_json::from_value(json!({"scope_token": "token", "id": "w", "mode": "chat"}))
            .unwrap(),
        execution: ExecutionId::generate(),
        preparation: Some("operation".into()),
        prepared: false,
        hook_failure: None,
        carrying: Carrying::default(),
    }
}

fn to_chat() -> ToChat {
    ToChat {
        chat: Box::new(ConvertedChat {
            agent: "claude".into(),
            execution: ExecutionId::generate(),
            origin: None,
            mode: crate::model::chat_mode(),
            narrowing: Default::default(),
        }),
        held: false,
        carrying: Carrying::default(),
    }
}

fn to_agent() -> ToAgent {
    ToAgent {
        execution: ExecutionId::generate(),
        taking: Box::new(Taking {
            agent: "codex".into(),
            mode: crate::model::chat_mode(),
            model: Default::default(),
            narrowing: Default::default(),
            note: Some("carry on".into()),
        }),
        held: false,
    }
}

/// What a conversion holds, comparable: its target, preparation and the
/// rest as JSON.
fn shown(pending: &Pending) -> (ConversionTarget, Option<String>, serde_json::Value) {
    let (target, preparation, record) = pending.columns();
    (
        target,
        preparation.map(str::to_owned),
        serde_json::to_value(record.into_inner()).unwrap(),
    )
}

/// `pending` after recording it as space `id`'s conversion in `store`,
/// `edit` and reading it back, with the target and preparation its columns
/// hold.
async fn stored_in(
    store: &shoal_store::Store,
    id: &str,
    pending: Pending,
    edit: impl FnOnce(&Write<'_>, &SpaceId) -> Result<()> + Send + 'static,
) -> (Pending, (ConversionTarget, Option<String>)) {
    let id = SpaceId::from(id);
    store
        .write(move |tx| {
            shoal_store::test_support::seeds::bare_space(tx, &id)?;
            record(tx, &id, &pending)?;
            edit(tx, &id)?;
            let columns = tx.query_row(
                "SELECT target,preparation FROM space_conversions WHERE space_id=?1",
                [&id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )?;
            Ok((super::pending(tx, &id)?.unwrap(), columns))
        })
        .await
        .unwrap()
}

async fn stored(
    pending: Pending,
    edit: impl FnOnce(&Write<'_>, &SpaceId) -> Result<()> + Send + 'static,
) -> (Pending, (ConversionTarget, Option<String>)) {
    let manager = Fixture::new().await;
    stored_in(&manager.store, "w", pending, edit).await
}

#[tokio::test]
async fn each_conversion_round_trips_through_its_columns_and_record() {
    let manager = Fixture::new().await;
    for (id, pending) in [
        ("w", Pending::Workspace(to_workspace())),
        ("c", Pending::Chat(to_chat())),
        ("a", Pending::Agent(to_agent())),
    ] {
        let expected = shown(&pending);
        let (read, columns) = stored_in(&manager.store, id, pending, |_, _| Ok(())).await;
        assert_eq!(shown(&read), expected);
        assert_eq!(columns, (expected.0, expected.1));
    }
}

#[tokio::test]
async fn a_preparation_s_end_keeps_its_preparation_and_records_the_hook_failure() {
    let (read, columns) = stored(Pending::Workspace(to_workspace()), |tx, id| {
        record_prepared(tx, id, "operation", Some("hook exited 1"))
    })
    .await;
    let Pending::Workspace(to) = read else {
        panic!("expected the workspace's conversion: {read:?}");
    };
    assert!(to.prepared);
    assert_eq!(to.hook_failure.as_deref(), Some("hook exited 1"));
    assert_eq!(
        columns,
        (ConversionTarget::Workspace, Some("operation".into()))
    );
}

#[tokio::test]
async fn the_end_of_another_preparation_changes_nothing() {
    let (read, _) = stored(Pending::Workspace(to_workspace()), |tx, id| {
        record_prepared(tx, id, "other", None)
    })
    .await;
    let Pending::Workspace(to) = read else {
        panic!("expected the workspace's conversion: {read:?}");
    };
    assert!(!to.prepared);
    assert_eq!(to.preparation.as_deref(), Some("operation"));
}

#[tokio::test]
async fn a_hold_keeps_the_agent_that_carries_on_stopped() {
    let (read, _) = stored(Pending::Agent(to_agent()), hold).await;
    assert!(!read.restarts_agent());
}
