use crate::daemon::scope::Access;
use shoal_protocol::approvals::PushSpecification;
use std::{path::PathBuf, sync::Arc};

use super::*;
use crate::daemon::{
    approvals::{DecisionStatus, GateStep},
    scope::Caller,
    test_support::{configure, install_test_script, manager, repository},
};
use crate::model::Workspace;
use shoal_protocol::{alerts::AlertKind, links::PushOutcome};
use shoal_protocol::{scope_tokens::ScopeToken, space_names::SpaceSelector};

/// A fake gate agent: it records each run as `new` or `resume <session>`,
/// the latest resumed run's prompt in `resumed`, its scope token and state
/// directory in `scope`,
/// reports session `s<run>` or the one it resumes, fails while `fail`
/// exists, cannot resume while `stale` exists, waits while `hold` exists, and returns `verdict.json`.
const AGENT: &str = r#"#!/bin/sh
dir='{dir}'
if [ "$1" = resume ]; then echo "resume $2" >> "$dir/runs"; session=$2; printf '%s' "$3" > "$dir/resumed"
else echo new >> "$dir/runs"; session="s$(wc -l < "$dir/runs" | tr -d ' ')"; fi
echo "session id: $session" >&2
printf '%s\n%s' "$SHOAL_SCOPE_TOKEN" "$SHOAL_STATE_DIR" > "$dir/scope.tmp" && mv "$dir/scope.tmp" "$dir/scope"
[ -e "$dir/fail" ] && exit 1
[ "$1" = resume ] && [ -e "$dir/stale" ] && exit 1
while [ -e "$dir/hold" ]; do sleep 0.1; done
cat "$dir/verdict.json"
"#;

struct Fixture {
    root: tempfile::TempDir,
    manager: Arc<Manager>,
    workspace: Workspace,
    caller: Caller,
}

/// A workspace whose pushes the gate decides, by the fake [`AGENT`], with
/// `a push to a tag` as the one case it passes on.
async fn fixture() -> Fixture {
    fixture_deciding_by("fake").await
}

/// [`fixture`] with `gate` as `[gate] agent`.
async fn fixture_deciding_by(gate: &str) -> Fixture {
    let (root, manager) = manager().await;
    let script = root.path().join("gate.sh");
    let dir = root.path().to_string_lossy();
    install_test_script(&script, AGENT.replace("{dir}", &dir));
    let config = format!(
        "[agents.fake]\nbase = 'codex'\ncommand = ['{}']\ngate = ['{{prompt}}', '{{schema}}']\n\
         gate_resume = ['resume', '{{session}}', '{{prompt}}', '{{schema}}']\n\
         [agents.reviewer]\ncommand = ['{}']\nreview = ['{{prompt}}']\n\
         [gate]\nagent = '{gate}'\nescalate = ['a push to a tag']\n\
         [permissions]\npush = 'gate'\n\
         [machine]\nmax_heavy_agents = 4\n[machine.overload.disk]\nenabled = false\n",
        script.display(),
        script.display(),
    );
    configure(&manager, &config).await;
    let path = repository(root.path(), "repo");
    let repo = manager
        .repositories
        .register(path.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let workspace = manager
        .create_workspace(&repo.id, "worker".into(), None, None, None)
        .await
        .unwrap();
    tokio::spawn(shoal_reviews::gate::run(
        manager.reviews.clone(),
        manager.clone(),
    ));
    tokio::spawn(crate::daemon::queued_starts::run(
        manager.agents.clone(),
        manager.clone(),
    ));
    let caller = Caller {
        space_id: workspace.id.clone(),
        execution: None,
        granted: None,
        access: Access::Full,
        vouched: None,
    };
    Fixture {
        root,
        manager,
        workspace,
        caller,
    }
}

impl Fixture {
    /// Have the gate return `verdict` from now on.
    fn verdict(&self, verdict: &str, reason: &str, rule: &str) {
        let output = serde_json::json!({"verdict": verdict, "reason": reason, "rule": rule});
        std::fs::write(self.root.path().join("verdict.json"), output.to_string()).unwrap();
    }

    /// The gate's runs so far, as the agent recorded them.
    fn runs(&self) -> Vec<String> {
        let runs = std::fs::read_to_string(self.root.path().join("runs")).unwrap_or_default();
        runs.lines().map(ToOwned::to_owned).collect()
    }

    /// The agent's push of HEAD to `destination`, as a request.
    async fn push(&self, destination: &str) -> anyhow::Result<ApprovalRequest> {
        let head = crate::git::run(&self.workspace.path, &["rev-parse", "HEAD"]).await?;
        let push = PushSpecification {
            remote: "origin".into(),
            url: None,
            destination: destination.into(),
            commit: Some(head.trim().into()),
            replaces: None,
            source: None,
            agent: None,
        };
        let selector = SpaceSelector::id(&self.workspace.id);
        match (self
            .manager
            .links
            .request_push(&*self.manager, &selector, push, Some(&self.caller)))
        .await?
        {
            PushOutcome::Proposed(proposed) => Ok(*proposed.proposed),
            PushOutcome::Direct => panic!("expected the push to wait for the gate"),
        }
    }

    /// The push of the workspace's own branch.
    async fn push_branch(&self) -> ApprovalRequest {
        self.push("refs/heads/worker").await.unwrap()
    }

    /// The scope token and state directory the latest run was given, once
    /// it started.
    async fn run_scope(&self) -> (ScopeToken, PathBuf) {
        let path = self.root.path().join("scope");
        loop {
            if let Ok(scope) = std::fs::read_to_string(&path) {
                let (token, state) = scope.split_once('\n').unwrap();
                return (ScopeToken::from(token.to_owned()), state.into());
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    }

    /// The next message the workspace's agent receives, which it takes as
    /// its hooks would, so the next one is not collapsed into it.
    async fn message(&self) -> String {
        let selector = SpaceSelector::id(&self.workspace.id);
        let mut changed = self.manager.store.watch_changes();
        loop {
            let received = self
                .manager
                .agents
                .agent_messages(&*self.manager, &selector)
                .await
                .unwrap();
            if let Some(next) = received.into_iter().next() {
                (self.manager.agents.mark_agent_messages_delivered(
                    &*self.manager,
                    &selector,
                    vec![shoal_protocol::alerts::MarkedAlert::of(&next)],
                ))
                .await
                .unwrap();
                return next.message;
            }
            changed.changed().await.unwrap();
        }
    }

    /// The request stored under `key` once `done` holds of it.
    async fn request_when(
        &self,
        key: &str,
        done: impl Fn(&ApprovalRequest) -> bool,
    ) -> ApprovalRequest {
        let mut changed = self.manager.store.watch_changes();
        loop {
            let stored = self
                .manager
                .coordination
                .approval_by_key(key)
                .await
                .unwrap();
            if let Some(stored) = stored.filter(|stored| done(stored)) {
                return stored;
            }
            changed.changed().await.unwrap();
        }
    }

    /// The user's approval notifications.
    async fn asked_user(&self) -> Vec<String> {
        let notifications = self.manager.notifications.list(false, 100).await.unwrap();
        (notifications.into_iter())
            .filter(|notification| notification.kind == AlertKind::ApprovalRequested)
            .map(|notification| notification.message)
            .collect()
    }

    /// The verdicts the workspace's log holds.
    async fn logged_verdicts(&self) -> Vec<String> {
        let id = self.workspace.id.clone();
        self.manager
            .store
            .read(move |tx| {
                let mut statement = tx.prepare(
                    "SELECT record FROM space_events
                     WHERE space_id=?1 AND kind='gate_decided' ORDER BY id",
                )?;
                let records = statement.query_map([&id], |row| row.get::<_, String>(0))?;
                let records = records.collect::<rusqlite::Result<Vec<_>>>()?;
                (records.iter())
                    .map(|record| {
                        let record: serde_json::Value = serde_json::from_str(record)?;
                        Ok(serde_json::from_value(record["gate"]["verdict"].clone())?)
                    })
                    .collect()
            })
            .await
            .unwrap()
    }
}

#[tokio::test]
async fn an_allowed_push_runs_as_an_approved_one_without_the_user() {
    let fixture = fixture().await;
    fixture.verdict("allow", "", "");
    let request = fixture.push_branch().await;
    let allowed = fixture
        .request_when(&request.key, |stored| stored.operation.is_some())
        .await;
    assert_eq!(allowed.gate, Some(GateStep::Allowed));
    assert_eq!(fixture.logged_verdicts().await, ["allow"]);
}

/// A run's `shoal` commands reach this daemon with a read-only scope of
/// the requesting space, which ends with the run.
#[tokio::test]
async fn a_run_holds_a_read_only_scope_of_the_space_until_it_ends() {
    let fixture = fixture().await;
    fixture.verdict("allow", "", "");
    let hold = fixture.root.path().join("hold");
    std::fs::write(&hold, "").unwrap();
    let request = fixture.push_branch().await;
    let (token, state) = fixture.run_scope().await;
    assert_eq!(state, fixture.manager.paths.state);
    let caller = fixture
        .manager
        .coordination
        .caller(&*fixture.manager, &token)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(caller.space_id, fixture.workspace.id);
    assert_eq!(caller.access, Access::ReadOnly);
    std::fs::remove_file(&hold).unwrap();
    fixture
        .request_when(&request.key, |stored| stored.operation.is_some())
        .await;
    assert!(
        fixture
            .manager
            .coordination
            .caller(&*fixture.manager, &token)
            .await
            .unwrap()
            .is_none()
    );
}

#[tokio::test]
async fn an_allowed_request_that_cannot_be_carried_out_goes_to_the_user() {
    let fixture = fixture().await;
    fixture.verdict("allow", "", "");
    std::fs::write(fixture.root.path().join("hold"), "").unwrap();
    let request = fixture.push_branch().await;
    // The workspace's worktree goes while the gate decides, so the push
    // its approval starts cannot run.
    let moved = fixture.workspace.path.with_extension("moved");
    std::fs::rename(&fixture.workspace.path, &moved).unwrap();
    std::fs::remove_file(fixture.root.path().join("hold")).unwrap();
    let mut changed = fixture.manager.store.watch_changes();
    let asked = loop {
        let asked = fixture.asked_user().await;
        if !asked.is_empty() {
            break asked;
        }
        changed.changed().await.unwrap();
    };
    assert!(asked[0].contains(&request.number.to_string()), "{asked:?}");
    let message = fixture.message().await;
    assert!(message.contains("carrying it out failed"), "{message}");
    // A restart leaves it to the decider it went to.
    (fixture.manager.reviews)
        .carry_out_stranded_allows(fixture.manager.as_ref())
        .await;
    let stored = fixture
        .manager
        .coordination
        .approval_by_key(&request.key)
        .await
        .unwrap();
    let stored = stored.unwrap();
    assert!(matches!(stored.gate, Some(GateStep::Unapplied { .. })));
    assert_eq!(fixture.asked_user().await.len(), 1);
}

#[tokio::test]
async fn an_allow_a_restart_cut_short_is_carried_out() {
    let fixture = fixture().await;
    fixture.verdict("deny", "Too late.", "");
    std::fs::write(fixture.root.path().join("hold"), "").unwrap();
    let request = fixture.push_branch().await;
    let key = request.key.clone();
    // The gate allowed it, and the daemon stopped before its approval.
    let allowed = fixture
        .manager
        .store
        .write(move |tx| crate::daemon::approvals::gated::allow(tx, &key))
        .await
        .unwrap();
    (fixture.manager.reviews)
        .carry_out_stranded_allows(fixture.manager.as_ref())
        .await;
    let started = fixture
        .request_when(&allowed.key, |stored| stored.operation.is_some())
        .await;
    assert_eq!(started.gate, Some(GateStep::Allowed));
    std::fs::remove_file(fixture.root.path().join("hold")).unwrap();
}

#[tokio::test]
async fn an_issue_proposal_whose_space_is_gone_goes_to_the_user() {
    let fixture = fixture().await;
    let space = fixture.workspace.clone().into();
    let request =
        crate::daemon::links::proposals::store_issue_proposal(&fixture.manager, &space).await;
    let manager = &fixture.manager;
    manager
        .spaces
        .remove_selected(
            &**manager,
            &SpaceSelector::id(&fixture.workspace.id),
            crate::removal::UnsavedWork::default(),
            crate::removal::InspectionPolicy::GitOnly,
        )
        .await
        .unwrap();
    // The proposal outlives its space, and reaches the gate after it went.
    let key = request.key.clone();
    let given = manager
        .store
        .write(move |tx| crate::daemon::approvals::gated::give_gate(tx, &key));
    given.await.unwrap();
    // A request given before the gate's start is decided once it starts.
    tokio::spawn(shoal_reviews::gate::run(
        manager.reviews.clone(),
        manager.clone(),
    ));
    let passed = fixture
        .request_when(&request.key, |stored| {
            matches!(stored.gate, Some(GateStep::Unjudged { .. }))
        })
        .await;
    assert_eq!(passed.status, DecisionStatus::Pending);
    assert!(fixture.runs().is_empty());
}

#[tokio::test]
async fn an_escalation_quoting_a_case_reaches_the_user_with_the_gates_reason() {
    let fixture = fixture().await;
    fixture.verdict("escalate", "It moves v1.", "a push to a tag");
    let request = fixture.push("refs/tags/v1").await.unwrap();
    let escalated = fixture
        .request_when(&request.key, |stored| {
            matches!(stored.gate, Some(GateStep::Escalated { .. }))
        })
        .await;
    assert_eq!(escalated.status, DecisionStatus::Pending);
    let mut changed = fixture.manager.store.watch_changes();
    let asked = loop {
        let asked = fixture.asked_user().await;
        if !asked.is_empty() {
            break asked;
        }
        changed.changed().await.unwrap();
    };
    assert!(asked[0].contains("It moves v1."), "{asked:?}");
}

#[tokio::test]
async fn a_gate_run_in_the_repository_directory_holds_back_its_removal() {
    let fixture = fixture().await;
    let manager = &fixture.manager;
    let repository = fixture.workspace.repository().clone();
    let registered = manager.repositories.repository(&repository).await.unwrap();
    let runs = crate::shoal_dirs::ShoalDir::of(&registered, crate::shoal_dirs::Contents::GateRuns);
    runs.create().unwrap();
    let run = runs.root().join("request");
    std::fs::create_dir_all(&run).unwrap();
    assert!(
        manager
            .repositories
            .remove(&**manager, &repository)
            .await
            .is_err()
    );
    assert!(run.exists());
}
