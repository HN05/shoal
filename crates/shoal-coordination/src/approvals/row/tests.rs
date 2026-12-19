use anyhow::Result;
use shoal_protocol::config::repo::Lifetime;
use shoal_store::test_support::seeds;

use super::super::{ApprovalRequestExt, HoldSpecification};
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

/// `request` as its record gives it back.
fn stored(tx: &Write<'_>, request: &ApprovalRequest) -> Result<serde_json::Value> {
    let read = by_key(&tx.read(), &request.key)?.expect("the request is stored");
    Ok(serde_json::to_value(read)?)
}

#[tokio::test]
async fn a_request_comes_back_from_its_record_as_it_went_in() -> Result<()> {
    let fixture = &Fixture::new().await;
    fixture
        .store()
        .write(|tx| {
            seeds::ready_workspace(tx, "repo", "owner", "worker")?;
            let mut request = hold(&SpaceId::from("owner"));
            insert(tx, &request)?;
            assert_eq!(stored(tx, &request)?, serde_json::to_value(&request)?);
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
            let moved = transition(tx, &request.key, &pending, request.status)?;
            assert_eq!(moved, Transition::Moved);
            write(tx, &request)?;
            assert_eq!(stored(tx, &request)?, serde_json::to_value(&request)?);
            let again = transition(tx, &request.key, &pending, DecisionStatus::Denied)?;
            assert_eq!(again, Transition::Stale(DecisionStatus::Approved));
            Ok(())
        })
        .await
}

#[tokio::test]
async fn a_request_its_repository_owns_names_its_space_as_the_proposer() -> Result<()> {
    let fixture = &Fixture::new().await;
    fixture
        .store()
        .write(|tx| {
            seeds::ready_workspace(tx, "repo", "owner", "worker")?;
            let mut request = hold(&SpaceId::from("owner"));
            request.repository_id = Some("repo".into());
            request.gate = Some(GateStep::Unapplied {
                error: "the push failed".into(),
            });
            insert(tx, &request)?;
            let state = tx.state();
            let record = state.get::<RequestKind>(&Key::new("hold")).unwrap();
            let owner = (record.space_id.clone(), record.proposer_id.clone());
            assert_eq!(owner, (None, Some("owner".into())));
            assert_eq!(stored(tx, &request)?, serde_json::to_value(&request)?);
            let held = number_holds::hold(&tx.state(), "hold").map(|hold| hold.number);
            assert_eq!(held, Some(1.into()), "the request holds its space's number");
            remove(tx, "hold")?;
            let holds = number_holds::held(&tx.state()).count();
            assert_eq!(holds, 0, "the hold goes with the request");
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

/// Requests as their records keep them, which take every part of their
/// shape: one of each specification, made in that order.
pub(super) fn records() -> Vec<StoredRequest> {
    (specifications().into_iter().enumerate())
        .map(|(index, specification)| {
            let (target, name) = match index {
                23 => ("push", "refs/heads/main".to_owned()),
                24 => ("pr_open", "pr".to_owned()),
                27 => ("label", "area/quay".to_owned()),
                28 | 29 => ("label", "type/bug".to_owned()),
                _ => ("hold", format!("review-{}", index + 1)),
            };
            let target = match target {
                "hold" => format!("hold/{name}"),
                target => target.to_owned(),
            };
            let item = index + 1;
            let mut record = serde_json::json!({
                "key": format!("request-{item}"), "order": item,
                "number": {"space_number": 3, "item": item, "number": format!("3.{item}")},
                "space_id": "work", "target": target, "name": name, "status": "pending",
                "decider": "00000000-0000-0000-0000-000000000000", "active": true,
                "space": "worker", "specification": specification, "lifetime": "workspace",
                "reason": "keep it for review", "created_at": 1,
            });
            // Decided and retired requests, which are no longer current.
            let decided = ["approved", "denied", "outdated", "withdrawn"];
            if let Some(status) = (6..10).position(|at| at == index).map(|at| decided[at]) {
                record["status"] = status.into();
                record.as_object_mut().unwrap().remove("active");
            }
            // A proposed issue its repository owns.
            if index == 16 {
                let fields = record.as_object_mut().unwrap();
                fields.remove("space_id");
                fields.insert("proposer_id".into(), "work".into());
                fields.insert("repository_id".into(), "repo".into());
                fields.insert("target".into(), "issue_open".into());
                fields.insert("name".into(), "issue".into());
            }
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
                    record.as_object_mut().unwrap().remove("space");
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
        serde_json::json!({
            "issue": {"title": "Idea", "body": "", "labels": []}, "link": true,
            "blockers": ["11", "https://forge.example/team/repo/pulls/12"],
        }),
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
        serde_json::json!({
            "action": "shoal read 4, reading worktree 2 (w2)", "worktree": "w2",
        }),
        serde_json::json!({
            "action": "add skill notes to source mac (sha256 0123456789abcdef)",
            "detail": "+Take notes\n",
        }),
        serde_json::json!({
            "repository": "https://forge.example/team/repo",
            "change": {"create": {"name": "area/quay", "color": "ededed", "description": "",
                "exclusive": null}},
            "result": {"name": "area/quay", "description": "", "color": "#ededed",
                "exclusive": false, "source": "repository"},
            "agent": "claude",
        }),
        serde_json::json!({
            "repository": "https://forge.example/team/repo",
            "change": {"edit": {
                "current": {"id": 4, "label": {"name": "type/bug", "description": "Broken",
                    "color": "#d73a4a", "exclusive": false, "source": "inherited"}},
                "edit": {"name": "type/defect", "color": "b60205", "description": "",
                    "exclusive": true},
            }},
            "result": {"name": "type/defect", "description": "", "color": "#b60205",
                "exclusive": true, "source": "repository"},
        }),
        serde_json::json!({
            "repository": "https://forge.example/team/repo",
            "change": {"delete": {
                "label": {"id": 4, "label": {"name": "type/bug",
                    "description": "Something is broken", "color": "#d73a4a",
                    "exclusive": false, "source": "repository"}},
                "uses": {"open_issues": 3, "open_prs": 1},
            }},
            "agent": "claude",
        }),
    ]
}

#[tokio::test]
async fn a_record_that_no_longer_reads_is_shown_as_no_request() -> Result<()> {
    let fixture = &Fixture::new().await;
    fixture
        .store()
        .write(|tx| {
            seeds::ready_workspace(tx, "repo", "owner", "worker")?;
            let request = hold(&SpaceId::from("owner"));
            insert(tx, &request)?;
            corrupt_gate(tx, &request.key)?;
            assert!(shown(&tx.read(), &request.key)?.is_none());
            Ok(())
        })
        .await
}

#[tokio::test]
async fn pending_requests_follow_the_current_decider_until_removal() -> Result<()> {
    use shoal_store::{kinds::Kind, watches::Changes};
    let fixture = Fixture::new().await;
    let store = fixture.store();
    let mut watch = store.watch_records([pending::interest()]);
    let keys = || Changes::Keys([(RequestKind::NAME, Key::from("hold"))].into());
    store
        .write(|tx| {
            let owner = SpaceId::from("owner");
            seeds::bare_space(tx, &owner)?;
            let mut request = hold(&owner);
            request.decider = Some("old".into());
            insert(tx, &request)
        })
        .await?;
    assert_eq!(watch.drain(), Some(keys()));
    store
        .write(|tx| {
            let mut request = by_key(&tx.read(), "hold")?.unwrap();
            request.decider = Some("new".into());
            write(tx, &request)
        })
        .await?;
    assert_eq!(watch.drain(), Some(keys()));
    store
        .write(|tx| {
            assert_eq!(
                pending::decided_by(&tx.state(), &"old".into()),
                Vec::<Key>::new()
            );
            let new = pending::decided_by(&tx.state(), &"new".into());
            assert_eq!(new, [Key::from("hold")]);
            let selected = pending::requests(&tx.read(), Some(&new.into_iter().collect()))?;
            assert_eq!(
                selected,
                super::super::store::list_of_space(&tx.read(), None)?
            );
            remove(tx, "hold")
        })
        .await?;
    assert_eq!(watch.drain(), Some(keys()));
    Ok(())
}
