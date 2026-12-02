use anyhow::Result;
use rusqlite::Connection;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::config::repo::Lifetime;
use shoal_store::test_support::seeds;
use shoal_store::transitions::Transition;

use super::super::{
    ApprovalRequest, ApprovalRequestExt, GateStep, HoldSpecification, Specification, Target, store,
};
use super::*;
use crate::stand_in::Fixture;

fn hold(owner: &SpaceId) -> ApprovalRequest {
    let mut request = ApprovalRequest::new(
        owner,
        Target::Hold("review".into()),
        "review",
        Specification::Hold(HoldSpecification {
            hold: "review".into(),
        }),
        Lifetime::Workspace,
        Some("keep it for review"),
    );
    request.key = "hold".into();
    request.space = Some("worker".parse().unwrap());
    request.number = ItemNumber {
        space: 1.into(),
        item: 4,
    };
    request
}

/// `request` as its row gives it back.
fn stored(db: &Connection, request: &ApprovalRequest) -> Result<serde_json::Value> {
    let read = store::by_key(db, &request.key)?.expect("the request is stored");
    Ok(serde_json::to_value(read)?)
}

#[tokio::test]
async fn a_request_comes_back_from_its_columns_and_record_as_it_went_in() -> Result<()> {
    let fixture = &Fixture::new().await;
    fixture
        .store()
        .write(|db| {
            seeds::ready_workspace(db, "repo", "owner", "worker")?;
            let mut request = hold(&SpaceId::from("owner"));
            insert(db, &request)?;
            assert_eq!(stored(db, &request)?, serde_json::to_value(&request)?);
            request.status = DecisionStatus::Approved;
            request.decided_at = Some(UnixTime::now());
            request.decider = Some(SpaceId::from("owner"));
            request.routed = true;
            request.operation = Some("push-1".into());
            request.warnings = vec!["the comment lost its files".into()];
            request.active = false;
            request.gate = Some(GateStep::Escalated {
                reason: "unsure".into(),
                rule: "ask the user".into(),
            });
            let pending = [DecisionStatus::Pending];
            let moved = RequestLifecycle::transition(db, &request.key, &pending, request.status)?;
            assert_eq!(moved, Transition::Moved);
            write(db, &request)?;
            assert_eq!(stored(db, &request)?, serde_json::to_value(&request)?);
            Ok(())
        })
        .await
}

#[tokio::test]
async fn a_request_its_repository_owns_names_its_space_as_the_proposer() -> Result<()> {
    let fixture = &Fixture::new().await;
    fixture
        .store()
        .write(|db| {
            seeds::ready_workspace(db, "repo", "owner", "worker")?;
            let mut request = hold(&SpaceId::from("owner"));
            request.repository_id = Some("repo".into());
            request.gate = Some(GateStep::Unapplied {
                error: "the push failed".into(),
            });
            insert(db, &request)?;
            let owner: (Option<String>, Option<String>) = db.query_row(
                "SELECT space_id,proposer_id FROM access_requests WHERE id='hold'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )?;
            assert_eq!(owner, (None, Some("owner".into())));
            assert_eq!(stored(db, &request)?, serde_json::to_value(&request)?);
            Ok(())
        })
        .await
}

#[test]
fn details_the_gate_s_state_does_not_take_are_refused() {
    let unjudged = StoredGate::of(&GateStep::Unjudged {
        reason: "the space is gone".into(),
    });
    assert!(matches!(unjudged.step(), Ok(GateStep::Unjudged { .. })));
    let allowed = StoredGate {
        state: GateState::Allowed,
        ..StoredGate::of(&GateStep::Unjudged {
            reason: "the space is gone".into(),
        })
    };
    assert!(allowed.step().is_err());
    let escalated = StoredGate {
        state: GateState::Escalated,
        ..StoredGate::of(&GateStep::Unjudged {
            reason: "the space is gone".into(),
        })
    };
    assert!(escalated.step().is_err());
}

/// Records as requests' rows keep them, which take every part of their
/// shape.
pub(super) fn records() -> Vec<Record> {
    (specifications().into_iter().enumerate())
        .map(|(index, specification)| {
            let mut record = serde_json::json!({
                "space": "worker", "specification": specification, "lifetime": "workspace",
                "reason": "keep it for review", "created_at": 1, "decided_at": null,
            });
            match index {
                0 => {
                    let extra = serde_json::json!({
                        "lifetime": "lease", "decided_at": 2, "routed": true,
                        "url": "https://forge.example/team/repo/issues/12",
                        "warnings": ["The issue repeats #11"],
                        "gate": {"state": "unapplied", "error": "no agent"},
                    });
                    record
                        .as_object_mut()
                        .unwrap()
                        .extend(extra.as_object().unwrap().clone());
                }
                1 => {
                    record["gate"] = serde_json::json!({
                        "state": "escalated", "reason": "a force push", "rule": "pushes",
                    })
                }
                2 => {
                    record["space"] = serde_json::Value::Null;
                    record["gate"] = serde_json::json!({"state": "deciding"});
                }
                3 => record["operation"] = "push-1".into(),
                4 => record["gate"] = serde_json::json!({"state": "allowed"}),
                5 => {
                    record["gate"] = serde_json::json!({
                        "state": "unjudged", "reason": "the space is gone",
                    })
                }
                _ => {}
            }
            serde_json::from_value(record).unwrap()
        })
        .collect()
}

/// Specifications of every kind, which take every part of their shape.
fn specifications() -> Vec<serde_json::Value> {
    let commit = "0123456789abcdef0123456789abcdef01234567";
    let resource = |kind: &str, repo: Option<&str>| {
        let mut config = serde_json::json!({"kind": kind, "capacity": 1});
        if let Some(repo) = repo {
            config["repo"] = repo.into();
        }
        serde_json::json!({"capacity": 1, "reason": null, "resources": {"devices": config}})
    };
    let full_edit = serde_json::json!({
        "title": "Fix login", "body": "Details", "base": "main", "add_labels": ["bug"],
        "remove_labels": ["triage"], "add_reviewers": ["reviewer"],
        "remove_reviewers": ["other"], "add_assignees": ["agent"],
        "remove_assignees": ["user"], "milestone": {"set": "v1"}, "draft": false,
        "attachments": [{"path": "/files/shot.png", "alt": "Screenshot"}],
    });
    let push = serde_json::json!({
        "remote": "origin", "url": "https://forge.example/team/repo.git",
        "destination": "refs/heads/fix", "commit": commit, "replaces": commit,
        "agent": "claude",
    });
    vec![
        serde_json::json!({
            "repository": {"id": "repo", "path": "/repo"}, "definition": resource("rwlock", Some("app")),
            "member": "devices", "mode": "write",
        }),
        serde_json::json!({"definition": resource("semaphore", None), "member": "devices", "mode": "permit"}),
        serde_json::json!({"definition": resource("repo", None), "member": "devices", "mode": "read"}),
        serde_json::json!({"env": "PORT", "on_conflict": "auto", "preferred": null, "range": [4000, 4100]}),
        serde_json::json!({"env": "WEB", "on_conflict": "suggest", "preferred": 4001, "range": [4000, 4100]}),
        serde_json::json!({
            "clean": true,
            "profile": {"requires_approval": true, "approval_lifetime": "lease", "device": "iPhone", "runtime": "iOS 18"},
        }),
        serde_json::json!({"value": "sha256:0f1e", "tools": ["gh"]}),
        serde_json::json!({"value": {"env": "TOKEN"}, "tools": []}),
        serde_json::json!({"value": {"cmd": ["pass", "token"], "on": "laptop"}, "tools": ["gh"]}),
        serde_json::json!({"value": {"cmd": ["pass", "token"]}, "tools": ["gh"]}),
        serde_json::json!({
            "branch": "fix", "head": commit, "method": "squash", "message": "Fix login",
            "push": {"remote": "origin", "reference": "refs/heads/main"}, "unpushed": commit,
            "changed_on_both_sides": ["crates/shoal-store/src/migrations.rs"],
        }),
        serde_json::json!({"branch": "fix", "head": commit, "method": "merge"}),
        serde_json::json!({"branch": "fix", "head": commit, "method": "rebase"}),
        serde_json::json!({"merge": 3, "branch": "fix", "source": commit, "result": commit}),
        serde_json::json!({
            "issue": {"title": "Fix login", "body": "Details", "labels": ["bug"], "assignees": ["agent"],
                "milestone": "v1", "attachments": [{"path": "/files/log.txt"}]},
            "repository": "team/other", "link": true,
            "workspace": {"branch": "fix", "commit": commit}, "agent": "claude",
            "duplicates": [{"body": "Same as #11", "attachments": [{"path": "/files/a.png"}]}],
            "follow_up": full_edit,
        }),
        serde_json::json!({
            "issue": {"title": "Flaky test", "body": "", "labels": []}, "link": false,
            "workspace": {"branch": null, "commit": commit},
            "duplicates": [{"body": "Maybe #9"}], "follow_up": {"milestone": "clear"},
        }),
        serde_json::json!({"issue": {"title": "Idea", "body": "", "labels": []}, "link": true}),
        serde_json::json!({
            "pull": {"title": "Fix login", "body": "Closes #12", "head": "fix",
                "head_repository": "fork/repo", "base": "main", "draft": true, "labels": ["bug"],
                "reviewers": ["reviewer"], "assignees": ["agent"], "milestone": "v1",
                "attachments": []},
            "commit": commit, "branch": "fix", "agent": "claude", "follow_up": {}, "push": push,
        }),
        serde_json::json!({
            "pull": {"title": "Docs", "body": "", "head": "docs", "base": "main", "draft": false,
                "labels": [], "reviewers": [], "attachments": []},
            "commit": commit, "branch": "docs",
        }),
        serde_json::json!({"remote": "origin", "destination": "refs/heads/fix"}),
        serde_json::json!({"hold": "review"}),
        serde_json::json!({"action": "shoal config set", "repository": "repo"}),
        serde_json::json!({
            "action": "shoal stop 4, reaching space 4 (top)", "space": "top",
        }),
        serde_json::json!({
            "remote": "pr-9", "destination": "refs/heads/main", "commit": commit,
            "source": "pr-9",
        }),
        serde_json::json!({
            "pull": {"title": "Fix", "body": "", "head": "main", "head_repository": "someone/repo",
                "base": "main", "draft": false, "labels": [], "reviewers": [], "attachments": []},
            "commit": commit, "branch": "pr-9",
        }),
    ]
}
