use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, Params, params};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::config::repo::Lifetime;
use shoal_protocol::resources::{Definition, LockMode, Scope};
use shoal_store::test_support::{lifecycles, seeds};

use super::routing::{decide, route};
use super::row::RequestLifecycle;
use super::store::{
    BY_KEY, CANDIDATES, CURRENT, MergeRun, by_key, list, merge_run, record_withdrawal,
    request_merge, undecodable, withdraw,
};
use super::text::RequestText;
use super::*;
use crate::{
    alerts::NewAlert,
    follow_ups::{FollowUp, FollowUps},
    item_numbers::{self, ItemNumber},
    notifications::{About, AlertKind},
    stand_in::Fixture,
    store,
};
use shoal_protocol::test_support::generators;

fn resource(mode: LockMode) -> Specification {
    let definition = Definition {
        capacity: 1,
        reason: None,
        resources: std::collections::BTreeMap::from([(
            "lock".to_owned(),
            shoal_protocol::resources::ResourceConfig::default(),
        )]),
    };
    Specification::Resource(shoal_protocol::approvals::ResourceSpecification {
        repository: None,
        definition,
        member: "lock".into(),
        mode,
    })
}

fn owners(db: &Connection) -> Result<()> {
    seeds::ready_workspace(db, "repo", "owner", "worker")?;
    seeds::ready_workspace(db, "repo", "other", "other")?;
    Ok(())
}

/// Store `request` under its key, keeping the number a stored request
/// with that key holds or taking a free one.
fn save(db: &shoal_store::Write<'_>, request: &ApprovalRequest) -> Result<()> {
    let number = match db
        .query_row(
            "SELECT space_number,number FROM access_requests WHERE id=?1",
            [&request.key],
            |r| {
                Ok(ItemNumber {
                    space: r.get(0)?,
                    item: r.get(1)?,
                })
            },
        )
        .optional()?
    {
        Some(number) => number,
        None => item_numbers::next(db, &request.space_id)?,
    };
    db.execute("DELETE FROM access_requests WHERE id=?1", [&request.key])?;
    row::insert(
        db,
        &ApprovalRequest {
            number,
            ..request.clone()
        },
    )
}

/// Item `item` of the space numbered `space`.
fn item(space: u32, item: u32) -> ItemNumber {
    ItemNumber {
        space: space.into(),
        item,
    }
}

fn sample(owner: &SpaceId, target: Target) -> ApprovalRequest {
    ApprovalRequest::new(
        owner,
        target,
        "default",
        resource(LockMode::Read),
        Lifetime::Workspace,
        Some("read shared data"),
    )
}

#[tokio::test]
async fn only_a_request_nothing_else_carries_out_waits_for_the_user() -> Result<()> {
    let fixture = &Fixture::new().await;
    fixture
        .store()
        .write(|db| {
            owners(db)?;
            let owner = SpaceId::from("owner");
            let held = [
                ("deciding", Some(GateStep::Deciding), None, None),
                ("allowed", Some(GateStep::Allowed), None, None),
                ("pushing", None, Some("running"), None),
                ("routed", None, None, Some("other")),
            ];
            for (key, gate, operation, decider) in held {
                let mut request = sample(
                    &owner,
                    Target::Resource {
                        scope: Scope::Global,
                        pool: key.into(),
                    },
                );
                request.key = key.into();
                request.gate = gate;
                request.operation = operation.map(Into::into);
                request.decider = decider.map(SpaceId::from);
                save(db, &request)?;
            }
            let pushing = |operation: &str| operation == "running";
            assert!(oldest_for_user(db, &owner, &pushing)?.is_none());
            // A push that no longer runs, as after a restart, leaves its
            // request to the user again.
            let restarted = |_: &str| false;
            let left = oldest_for_user(db, &owner, &restarted)?;
            assert_eq!(left.unwrap().key, "pushing");
            Ok(())
        })
        .await
}

#[tokio::test]
async fn only_a_pending_request_of_its_own_waits_for_a_decision() -> Result<()> {
    let fixture = &Fixture::new().await;
    fixture
        .store()
        .write(|db| {
            owners(db)?;
            let (owner, other) = (SpaceId::from("owner"), SpaceId::from("other"));
            let pool = |pool: &str| Target::Resource {
                scope: Scope::Global,
                pool: pool.into(),
            };
            let mut decided = sample(&owner, pool("decided"));
            decided.key = "decided".into();
            decided.status = DecisionStatus::Approved;
            save(db, &decided)?;
            let mut others = sample(&other, pool("others"));
            others.key = "others".into();
            save(db, &others)?;
            assert!(!waits_for_decision(db, &owner)?);
            let mut pending = sample(&owner, pool("pending"));
            pending.key = "pending".into();
            save(db, &pending)?;
            assert!(waits_for_decision(db, &owner)?);
            Ok(())
        })
        .await
}

#[tokio::test]
async fn current_lookup_isolates_names_and_ignores_unrelated_history() -> Result<()> {
    let fixture = &Fixture::new().await;
    fixture.store().write(|db| {
            owners(db)?;
            let target = Target::Resource { scope: Scope::Global, pool: "lock".into() };
            for (id, owner, target) in [
                ("wanted", "owner", target.clone()),
                ("other-owner", "other", target.clone()),
                ("other-target", "owner", Target::Resource { scope: Scope::Global, pool: "other".into() }),
            ] {
                let owner = &SpaceId::from(owner);
                let mut request = sample(owner, target.clone());
                request.key = id.into();
                save(db, &request)?;
                assert_eq!(current(db, owner, &target, "default")?.unwrap().key, id);
            }
            db.execute("INSERT INTO access_requests(id,space_id,target_key,name,status,record,active,number,decider) VALUES ('history','owner',?1,'default','pending','\"invalid\"',0,100,'00000000-0000-0000-0000-000000000000')", [&target])?;
            let listed = list(db, Some(&SpaceId::from("owner")))?;
            let keys: Vec<_> = listed.iter().map(|request| request.key.as_str()).collect();
            assert_eq!(keys, ["wanted", "other-target"]);
            assert_eq!(current(db, &SpaceId::from("owner"), &target, "default")?.unwrap().key, "wanted");
            assert!(current(db, &SpaceId::from("owner"), &target, "absent")?.is_none());
            let request = sample(&SpaceId::from("owner"), target.clone());
            assert_eq!(check(db, request.clone())?.unwrap().key, "wanted");
            let mut changed = request.clone();
            changed.lifetime = Lifetime::Lease;
            assert!(check(db, changed).is_err());
            let mut changed = request;
            changed.reason = "different reason".into();
            assert!(check(db, changed).is_err());
            db.execute("UPDATE access_requests SET record='\"invalid\"' WHERE id='wanted'", [])?;
            assert!(current(db, &SpaceId::from("owner"), &target, "default").is_err());
            Ok(())
        }).await
}

/// The owner's request to merge `feature` at `head`, for `reason`.
fn merge(head: &str, reason: &str) -> ApprovalRequest {
    ApprovalRequest::new(
        &SpaceId::from("owner"),
        Target::Merge,
        MERGE,
        Specification::Merge(MergeSpecification {
            branch: "feature".into(),
            head: head.into(),
            method: crate::forge::items::action::MergeMethod::Merge,
            message: None,
            push: None,
            unpushed: None,
            changed_on_both_sides: Vec::new(),
        }),
        Lifetime::Lease,
        Some(reason),
    )
}

#[tokio::test]
async fn replaced_merge_requests_keep_their_numbers_and_refuse_decisions() -> Result<()> {
    let fixture = &Fixture::new().await;
    fixture
        .store()
        .write(|db| {
            owners(db)?;
            let mut requests = Vec::new();
            for head in ["first", "second", "third"] {
                requests.push(request_merge(db, merge(head, "merge it"))?.unwrap());
            }
            let numbers: Vec<_> = requests.iter().map(|request| request.number).collect();
            assert_eq!(numbers, [item(1, 1), item(1, 2), item(1, 3)]);
            for outdated in &requests[..2] {
                assert!(decide(db, &outdated.key, true).is_err());
                let stored = by_key(db, &outdated.key)?.unwrap();
                assert_eq!(stored.status, DecisionStatus::Outdated);
                assert!(!stored.active);
            }
            assert!(decide(db, &requests[2].key, true)?.new);
            Ok(())
        })
        .await
}

#[tokio::test]
async fn a_merge_retried_with_other_wording_keeps_its_request_and_approval() -> Result<()> {
    let fixture = &Fixture::new().await;
    fixture
        .store()
        .write(|db| {
            owners(db)?;
            let request = |reason: &str| merge("abc", reason);
            // As a request stored before the reason named the commit count.
            let pending = request_merge(db, request("merge feature into main"))?.unwrap();
            let retried = request_merge(db, request("Merge feature (1 commit) into main."))?;
            assert_eq!(retried.unwrap().key, pending.key);
            assert!(decide(db, &pending.key, true)?.new);
            let approved = request_merge(db, request("Merge feature (2 commits) into main."))?;
            assert!(approved.is_none());
            assert_eq!(
                by_key(db, &pending.key)?.unwrap().reason,
                "merge feature into main"
            );
            Ok(())
        })
        .await
}

#[test]
fn a_merge_run_proceeds_only_on_an_approval_for_the_same_merge() {
    let request = merge("abc", "merge it");
    let held = |head: &str, status| ApprovalRequest {
        status,
        ..merge(head, "merged before")
    };
    let run = merge_run(None, &request);
    assert!(matches!(run, MergeRun::Asks), "{run:?}");
    let run = merge_run(Some(held("abc", DecisionStatus::Approved)), &request);
    assert!(matches!(run, MergeRun::Proceeds(_)), "{run:?}");
    let run = merge_run(Some(held("old", DecisionStatus::Approved)), &request);
    assert!(matches!(run, MergeRun::Replaces(_)), "{run:?}");
    for status in [DecisionStatus::Pending, DecisionStatus::Denied] {
        let run = merge_run(Some(held("abc", status)), &request);
        assert!(matches!(run, MergeRun::AsksAgain(_)), "{run:?}");
    }
}

proptest::proptest! {
    #![proptest_config(shoal_core::test_support::properties::config())]

    /// A run proceeds only on an approval that binds exactly its merge,
    /// replaces only a request that binds another, and keeps the reason of
    /// one for the same merge that has no approval.
    #[test]
    fn a_merge_run_proceeds_only_on_an_approval_that_binds_its_merge(
        held in proptest::option::of((generators::merge_binding(), generators::decision_status())),
        asked in generators::merge_binding(),
        same in proptest::prelude::any::<bool>(),
    ) {
        let held = held.map(|(binding, status)| ApprovalRequest {
            specification: binding,
            status,
            ..merge("abc", "merged before")
        });
        let specification = match (&held, same) {
            (Some(held), true) => held.specification.clone(),
            _ => asked,
        };
        let request = ApprovalRequest {
            specification,
            ..merge("abc", "merge it")
        };
        let binds = |held: &ApprovalRequest| held.specification == request.specification;
        match (merge_run(held.clone(), &request), held) {
            (MergeRun::Asks, None) => {}
            (MergeRun::Proceeds(held), Some(_)) => {
                proptest::prop_assert!(binds(&held) && held.status == DecisionStatus::Approved);
            }
            (MergeRun::AsksAgain(held), Some(_)) => {
                proptest::prop_assert!(binds(&held) && held.status != DecisionStatus::Approved);
            }
            (MergeRun::Replaces(held), Some(_)) => proptest::prop_assert!(!binds(&held)),
            (run, held) => {
                let failure = format!("{run:?} for {held:?}");
                return Err(proptest::test_runner::TestCaseError::fail(failure));
            }
        }
    }
}

#[tokio::test]
async fn an_approved_merge_lets_one_merge_proceed() -> Result<()> {
    let fixture = &Fixture::new().await;
    fixture
        .store()
        .write(|db| {
            owners(db)?;
            let request = || merge("abc", "merge it");
            let approved = request_merge(db, request())?.unwrap();
            assert!(decide(db, &approved.key, true)?.new);
            assert!(request_merge(db, request())?.is_none());
            // The same merge at the same commit, as after an unmerge, asks
            // again under a new number.
            let again = request_merge(db, request())?.unwrap();
            assert_eq!(again.status, DecisionStatus::Pending);
            assert_eq!(again.number, item(1, 2));
            let used = by_key(db, &approved.key)?.unwrap();
            assert_eq!(used.status, DecisionStatus::Approved);
            assert!(!used.active);
            Ok(())
        })
        .await
}

#[tokio::test]
async fn withdrawal_never_reaches_a_request_that_took_the_number_meanwhile() -> Result<()> {
    let fixture = &Fixture::new().await;
    fixture
        .store()
        .write(|db| {
            owners(db)?;
            let selected = check(
                db,
                sample(&SpaceId::from("owner"), Target::Port("web".into())),
            )?
            .unwrap();
            // Decided and gone while the withdrawal waited for its gate.
            release(
                db,
                &SpaceId::from("owner"),
                &Target::Port("web".into()),
                "default",
            )?;
            let later = check(
                db,
                sample(&SpaceId::from("owner"), Target::Port("api".into())),
            )?
            .unwrap();
            assert_eq!(later.number, selected.number);
            assert!(withdraw(db, &selected).is_err());
            let stored = by_key(db, &later.key)?.unwrap();
            assert_eq!(stored.status, DecisionStatus::Pending);
            Ok(())
        })
        .await
}

#[test]
fn decision_messages_name_the_request_target_and_next_step() {
    let mut request = sample(&SpaceId::from("owner"), Target::Port("web".into()));
    request.number = item(2, 7);
    request.status = DecisionStatus::Approved;
    let approved = request.decision_message();
    request.status = DecisionStatus::Denied;
    let denied = request.decision_message();
    assert!(
        approved.contains("2.7") && approved.contains("port web"),
        "{approved}"
    );
    assert_ne!(approved, denied);
    crate::validate::message(&approved).unwrap();
}

#[tokio::test]
async fn reuse_refuses_an_unreadable_column_and_leaves_out_an_undecodable_record() -> Result<()> {
    let fixture = &Fixture::new().await;
    fixture
        .store()
        .write(|db| {
            owners(db)?;
            unrelated_history(db, 10_000)?;
            let target = Target::Resource {
                scope: Scope::Global,
                pool: "lock".into(),
            };
            let request = sample(&SpaceId::from("owner"), target.clone());
            let mut grant = check(db, request.clone())?.unwrap();
            grant.status = DecisionStatus::Approved;
            save(db, &grant)?;
            assert!(release(db, &SpaceId::from("owner"), &target, "default")?);
            assert!(!by_key(db, &grant.key)?.unwrap().active);
            assert!(check(db, request.clone())?.is_none());
            let mut another = request.clone();
            another.name = "another".into();
            assert!(check(db, another.clone())?.is_none());
            another.specification = resource(LockMode::Write);
            assert!(check(db, another)?.is_some());

            // Neither a different workspace nor target can authorize this request.
            for (owner, target) in [
                ("other", target.clone()),
                ("owner", Target::Port("other".into())),
            ] {
                let mut unrelated = grant.clone();
                unrelated.key = format!("unrelated-{owner}");
                unrelated.space_id = owner.into();
                unrelated.target = target;
                save(db, &unrelated)?;
            }
            grant.status = DecisionStatus::Denied;
            grant.active = false;
            save(db, &grant)?;
            assert!(check(db, request.clone())?.is_some());
            assert!(release(db, &SpaceId::from("owner"), &target, "default")?);
            grant.status = DecisionStatus::Approved;
            save(db, &grant)?;

            let mut broken = grant.clone();
            broken.key = "broken".into();
            // Put corruption after a reusable grant: a column no candidate
            // can read fails reuse, and a record that does not decode leaves
            // its candidate out, so the grant still applies.
            let corrupt_record = |field: &str, value: serde_json::Value| -> Result<()> {
                let text: String = db.query_row(
                    "SELECT record FROM access_requests WHERE id='broken'",
                    [],
                    |row| row.get(0),
                )?;
                let mut record: serde_json::Value = serde_json::from_str(&text)?;
                record[field] = value;
                db.execute(
                    "UPDATE access_requests SET record=?1 WHERE id='broken'",
                    [record.to_string()],
                )?;
                Ok(())
            };
            let corrupt_status =
                || lifecycles::overwrite::<RequestLifecycle>(db, &"broken".into(), "unknown");
            let corruptions: [(&dyn Fn() -> Result<()>, bool); 3] = [
                (&corrupt_status, true),
                (
                    &|| corrupt_record("lifetime", serde_json::json!("forever")),
                    false,
                ),
                (
                    &|| corrupt_record("specification", serde_json::json!({"member": "lock"})),
                    false,
                ),
            ];
            for (corrupt, refused) in corruptions {
                save(db, &broken)?;
                corrupt()?;
                match check(db, request.clone()) {
                    Ok(pending) => assert!(!refused && pending.is_none()),
                    Err(error) => assert!(refused, "{error:#}"),
                }
                assert!(by_key(db, "broken").is_err());
            }
            for owner in [None, Some(SpaceId::from("owner"))] {
                let listed = list(db, owner.as_ref())?;
                assert!(listed.iter().all(|request| request.key != "broken"));
            }
            // The unrelated history's records do not decode either.
            let undecodable: Vec<String> = (undecodable(db)?.into_iter())
                .map(|(key, _)| key)
                .filter(|key| !key.starts_with("history-"))
                .collect();
            assert_eq!(undecodable, ["broken"]);
            assert!(list(db, Some(&SpaceId::from("missing")))?.is_empty());
            Ok(())
        })
        .await
}

fn plan(db: &Connection, sql: &str, params: impl Params) -> Result<String> {
    Ok(db
        .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))?
        .query_map(params, |row| row.get::<_, String>(3))?
        .collect::<rusqlite::Result<Vec<_>>>()?
        .join("; "))
}

fn query_work(db: &Connection, sql: &str, params: impl Params) -> Result<(usize, i32)> {
    let mut statement = db.prepare(sql)?;
    let records = statement
        .query_map(params, row::read)?
        .map(|row| row::decode(row?))
        .collect::<Result<Vec<_>>>()?;
    assert_eq!(
        statement.get_status(rusqlite::StatementStatus::FullscanStep),
        0
    );
    Ok((
        records.len(),
        statement.get_status(rusqlite::StatementStatus::VmStep),
    ))
}

#[tokio::test]
async fn bundled_planner_bounds_lookups_and_limits_candidate_decoding() -> Result<()> {
    let fixture = &Fixture::new().await;
    fixture.store().write(|db| {
            owners(db)?;
            let target = Target::Resource { scope: Scope::Global, pool: "lock".into() };
            let mut request = sample(&SpaceId::from("owner"), target.clone());
            request.key = "wanted".into();
            save(db, &request)?;
            request.key = "released".into();
            request.active = false;
            request.status = DecisionStatus::Approved;
            save(db, &request)?;
            let id_work = query_work(db, BY_KEY, ["wanted"])?;
            let current_work = query_work(db, CURRENT, params!["owner", target, "default"])?;
            let candidate_work = query_work(db, CANDIDATES, params!["owner", target])?;
            assert_eq!((id_work.0, current_work.0, candidate_work.0), (1, 1, 2));
            unrelated_history(db, 10_000)?;
            assert_eq!(query_work(db, BY_KEY, ["wanted"])?, id_work);
            assert_eq!(query_work(db, CURRENT, params!["owner", target, "default"])?, current_work);
            assert_eq!(query_work(db, CANDIDATES, params!["owner", target])?, candidate_work);
            let id_plan = plan(db, BY_KEY, ["wanted"])?;
            let current_plan = plan(db, CURRENT, params!["owner", target, "default"])?;
            let candidate_plan = plan(db, CANDIDATES, params!["owner", target])?;
            assert!(id_plan.contains("SEARCH access_requests USING INDEX sqlite_autoindex_access_requests_1 (id=?)"), "{id_plan}");
            assert!(current_plan.contains("SEARCH access_requests USING INDEX access_request_name (space_id=? AND target_key=? AND name=?)"), "{current_plan}");
            assert!(candidate_plan.contains("SEARCH access_requests USING INDEX access_request_target (space_id=? AND target_key=?)"), "{candidate_plan}");
            db.execute_batch("SAVEPOINT without_index; DROP INDEX access_request_target;")?;
            let old_plan = plan(db, CANDIDATES, params!["owner", target])?;
            assert!(old_plan.contains("SCAN access_requests"), "{old_plan}");
            db.execute_batch("ROLLBACK TO without_index; RELEASE without_index;")?;
            eprintln!("SQLite {}: ID: {id_plan}; current: {current_plan}; candidates: {candidate_plan}; without target index: {old_plan}", rusqlite::version());
            eprintln!("Before/after 10,000 unrelated records, (decoded rows, VM steps): ID {id_work:?}, current {current_work:?}, candidates {candidate_work:?}; no full-scan steps");
            Ok(())
        }).await
}

#[test]
fn targets_keep_their_stored_spelling() -> Result<()> {
    let db = Connection::open_in_memory()?;
    for (target, text) in [
        (
            Target::Resource {
                scope: Scope::Global,
                pool: "lock".into(),
            },
            "resource/global/lock",
        ),
        (
            Target::Resource {
                scope: Scope::Repo("repo-id".into()),
                pool: "lock".into(),
            },
            "resource/repo/repo-id/lock",
        ),
        (Target::Port("web".into()), "port/web"),
        (Target::Simulator, "simulator"),
        (Target::Secret("TOKEN".into()), "secret/TOKEN"),
        (Target::Hold("review".into()), "hold/review"),
        (Target::Merge, "merge"),
        (
            Target::Action(crate::config::permissions::PermissionKey::Daemon),
            "action/daemon",
        ),
    ] {
        assert_eq!(target.to_string(), text);
        assert_eq!(text.parse::<Target>()?, target);
        assert_eq!(serde_json::to_value(&target)?, text);
        assert_eq!(serde_json::from_value::<Target>(text.into())?, target);
        let stored: Target = db.query_row("SELECT ?1", [&target], |row| row.get(0))?;
        assert_eq!(stored, target);
    }
    for text in [
        "",
        "port/",
        "resource/global",
        "resource/global/",
        "resource/local/lock",
        "resource//lock",
        "simulators",
        "secret/",
        "hold/",
        "keep",
    ] {
        assert!(text.parse::<Target>().is_err(), "{text}");
    }
    Ok(())
}

#[test]
fn specifications_round_trip_recorded_json_and_reject_mixed_shapes() -> Result<()> {
    let recorded = [
        serde_json::json!({"definition": {"capacity": 1, "reason": null,
                "resources": {"lock": {"requires_approval": true, "approval_lifetime": "lease",
                    "kind": "semaphore", "capacity": 1, "reason": null}}},
                "member": "lock", "mode": "permit"}),
        serde_json::json!({"preferred": null, "env": "PORT_WEB", "on_conflict": "suggest",
                "range": [3000, 3100]}),
        serde_json::json!({"profile": {"requires_approval": true, "approval_lifetime": "workspace",
                "device": "iPhone", "runtime": "iOS"}, "clean": false}),
        serde_json::json!({"value": {"cmd": ["op", "read", "op://Agents/key"]}, "tools": ["agent-browser"]}),
        serde_json::json!({"branch": "feature", "head": "abc", "method": "squash",
                "message": "Fix login"}),
        serde_json::json!({"hold": "review"}),
    ];
    for json in recorded {
        let specification: Specification = serde_json::from_value(json.clone())?;
        assert_eq!(serde_json::to_value(&specification)?, json);
    }
    assert!(matches!(
        serde_json::from_value(serde_json::json!({"branch": "feature", "head": "abc",
                "method": "merge"}))?,
        Specification::Merge(_)
    ));
    assert!(matches!(
        serde_json::from_value(serde_json::json!({"preferred": 8080, "env": "PORT_WEB",
                "on_conflict": "auto", "range": [1, 2]}))?,
        Specification::Port(shoal_protocol::approvals::PortSpecification {
            preferred: Some(8080),
            ..
        })
    ));
    for json in [
        serde_json::json!({}),
        serde_json::json!({"member": "lock", "mode": "permit"}),
        serde_json::json!({"profile": {"device": "iPhone", "runtime": "iOS"}, "clean": false,
                "member": "lock"}),
        serde_json::json!({"preferred": null, "env": "PORT_WEB", "on_conflict": "maybe",
                "range": [3000, 3100]}),
        serde_json::json!({"value": {"cmd": ["op"]}, "tools": [], "head": "abc"}),
        serde_json::json!({"branch": "feature"}),
        serde_json::json!({"branch": "feature", "head": "abc"}),
    ] {
        assert!(
            serde_json::from_value::<Specification>(json.clone()).is_err(),
            "{json}"
        );
    }
    Ok(())
}

#[tokio::test]
async fn decisions_bind_settings_and_release_obeys_configured_lifetime() {
    let root = tempfile::tempdir().unwrap();
    let store = store::Store::open(root.path().join("state.db"), crate::migrations::TESTED)
        .await
        .unwrap();
    store
        .write(|db| seeds::ready_workspace(db, "repo", "owner", "worker").map(drop))
        .await
        .unwrap();
    for lifetime in [Lifetime::Lease, Lifetime::Workspace] {
        store
            .write_committing(move |tx| {
                let target = Target::Resource {
                    scope: Scope::Global,
                    pool: "lock".into(),
                };
                let request = ApprovalRequest::new(
                    &SpaceId::from("owner"),
                    target,
                    "default",
                    resource(LockMode::Read),
                    lifetime,
                    Some("read shared data"),
                );
                let pending = check(&tx, request.clone())?.unwrap();
                assert_eq!(check(&tx, request.clone())?.unwrap().number, pending.number);
                assert_eq!(list(&tx, Some(&SpaceId::from("owner")))?.len(), 1);
                let mut changed = request.clone();
                changed.specification = resource(LockMode::Write);
                assert!(check(&tx, changed).is_err());
                assert!(decide(&tx, &pending.key, false)?.new);
                assert_eq!(
                    check(&tx, request.clone())?.unwrap().status,
                    DecisionStatus::Denied
                );
                tx.execute("DELETE FROM access_requests WHERE id=?1", [&pending.key])?;
                let approved = check(&tx, request.clone())?.unwrap();
                assert!(decide(&tx, &approved.key, true)?.new);
                assert!(check(&tx, request.clone())?.is_none());
                assert!(release(
                    &tx,
                    &SpaceId::from("owner"),
                    &request.target,
                    "default"
                )?);
                let result = check(&tx, request.clone())?;
                assert_eq!(result.is_some(), lifetime == Lifetime::Lease);
                if lifetime == Lifetime::Workspace {
                    let mut another = request.clone();
                    another.name = "another".into();
                    assert!(check(&tx, another.clone())?.is_none());
                    another.specification = resource(LockMode::Write);
                    assert!(check(&tx, another)?.is_some());
                }
                // Dropping the transaction rolls this lifetime's requests back.
                Ok(())
            })
            .await
            .unwrap();
    }
    assert!(serde_json::from_str::<DecisionStatus>("\"unknown\"").is_err());
    assert!(serde_json::from_str::<Lifetime>("\"forever\"").is_err());
}

fn unrelated_history(db: &Connection, count: i64) -> Result<()> {
    db.execute(
        "WITH RECURSIVE n(x) AS (VALUES(1) UNION ALL SELECT x+1 FROM n WHERE x<?1)
            INSERT INTO access_requests(id,space_id,target_key,name,status,record,active,number,
                decider)
            SELECT 'history-'||x, CASE WHEN x%2=0 THEN 'owner' ELSE 'other' END,
                CASE WHEN x%2=0 THEN 'port/other' ELSE 'resource/global/lock' END,
                'default', 'pending', '\"invalid\"', 0, 100000+x, '00000000-0000-0000-0000-000000000000' FROM n",
        [count],
    )?;
    Ok(())
}

#[tokio::test]
async fn a_chat_owns_its_requests_until_it_goes() -> Result<()> {
    let fixture = &Fixture::new().await;
    let chat = fixture.chat("master", "chat", None, None).await;
    let target = Target::Resource {
        scope: Scope::Global,
        pool: "lock".into(),
    };
    let requested = fixture
        .coordination
        .request_approval(sample(&chat.id, target.clone()));
    let pending = requested.await?.unwrap();
    assert_eq!(pending.number.space, chat.number);
    let id = chat.id.clone();
    fixture
        .store()
        .write(move |tx| {
            let current = || super::store::current(tx, &id, &target, "default");
            assert_eq!(current()?.unwrap().key, pending.key);
            assert_eq!(list(tx, Some(&id))?.len(), 1);
            tx.execute("DELETE FROM spaces WHERE id=?1", [&id])?;
            assert!(current()?.is_none());
            Ok(())
        })
        .await
}

#[test]
fn a_reserved_number_moves_only_a_removed_spaces_proposals() -> Result<()> {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED)?;
    let db = shoal_store::test_support::write(&mut db)?;
    let live = seeds::ready_workspace(&db, "repo", "live", "live")?.number;
    let repo = "repo".into();
    // The removed space "gone" held 2; "live" holds its own number.
    seeds::issue_proposal(&db, "of-gone", &repo, &"gone".into(), item(2, 1))?;
    seeds::issue_proposal(&db, "of-live", &repo, &"live".into(), item(live.get(), 1))?;
    assert!(renumber_reserved(&db, 2.into(), 4.into())?);
    assert!(!renumber_reserved(&db, live, 5.into())?);
    assert!(!renumber_reserved(&db, 2.into(), 6.into())?);
    let numbers: Vec<(String, u32)> = db
        .prepare("SELECT id, space_number FROM access_requests ORDER BY id")?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    assert_eq!(
        numbers,
        [("of-gone".into(), 4), ("of-live".into(), live.get())]
    );
    Ok(())
}

/// The owner's new pending request for the port `name`.
fn pending_port(db: &shoal_store::Write<'_>, name: &str) -> Result<ApprovalRequest> {
    let request = sample(&SpaceId::from("owner"), Target::Port(name.into()));
    Ok(check(db, request)?.expect("a new request waits for its decision"))
}

/// The stored status and whether the request is still current.
fn stands(db: &Connection, request: &ApprovalRequest) -> Result<(DecisionStatus, bool)> {
    let stored = by_key(db, &request.key)?.expect("the request is stored");
    Ok((stored.status, stored.active))
}

#[test]
fn deciding_a_request_withdrawn_meanwhile_is_refused_naming_its_status() -> Result<()> {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED)?;
    let db = shoal_store::test_support::write(&mut db)?;
    owners(&db)?;
    let request = pending_port(&db, "web")?;
    withdraw(&db, &request)?;
    let error = (decide(&db, &request.key, true).err()).expect("refused");
    let error = error.to_string();
    assert!(error.contains("withdrawn"), "{error}");
    assert_eq!(stands(&db, &request)?, (DecisionStatus::Withdrawn, false));
    Ok(())
}

#[test]
fn a_decision_repeats_as_recorded_and_refuses_the_opposite_one() -> Result<()> {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED)?;
    let db = shoal_store::test_support::write(&mut db)?;
    owners(&db)?;
    let request = pending_port(&db, "web")?;
    assert!(decide(&db, &request.key, true)?.new);
    assert!(!decide(&db, &request.key, true)?.new);
    let error = (decide(&db, &request.key, false).err()).expect("refused");
    let error = error.to_string();
    assert!(error.contains("approved"), "{error}");
    assert_eq!(stands(&db, &request)?, (DecisionStatus::Approved, true));
    Ok(())
}

#[test]
fn a_new_decision_tells_its_requester_and_a_repeated_one_no_one() -> Result<()> {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED)?;
    let db = shoal_store::test_support::write(&mut db)?;
    owners(&db)?;
    let request = pending_port(&db, "web")?;
    let decided = decide(&db, &request.key, true)?;
    let told = FollowUp::TellRequester(Box::new(decided.request.clone()));
    assert_eq!(decided.follow_ups, FollowUps::call(told));
    let repeated = decide(&db, &request.key, true)?;
    assert_eq!(repeated.follow_ups, FollowUps::default());
    Ok(())
}

#[test]
fn a_routed_request_is_announced_to_its_decider() -> Result<()> {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED)?;
    let db = shoal_store::test_support::write(&mut db)?;
    owners(&db)?;
    let request = pending_port(&db, "web")?;
    let (routed, follow_ups) = route(&db, &request.key, &SpaceId::from("other"), None)?;
    assert_eq!(routed.decider, Some(SpaceId::from("other")));
    let announced = FollowUp::AnnounceApproval(Box::new(routed));
    assert_eq!(follow_ups, FollowUps::call(announced));
    Ok(())
}

#[test]
fn a_withdrawal_tells_the_decider_only_once_the_request_s_notice_was_read() -> Result<()> {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED)?;
    let db = shoal_store::test_support::write(&mut db)?;
    owners(&db)?;
    let unread = pending_port(&db, "web")?;
    let about = About {
        name: None,
        id: Some(unread.space_id.clone()),
        subject: Some(unread.key.clone()),
    };
    let notice = NewAlert::shoal(AlertKind::ApprovalRequested, about, "web".into());
    crate::notifications::insert(&db, &notice)?;
    let (_, retracted) = record_withdrawal(&db, &unread)?;
    assert_eq!(retracted, FollowUps::default());
    let read = pending_port(&db, "api")?;
    let (withdrawn, told) = record_withdrawal(&db, &read)?;
    let announced = FollowUp::AnnounceWithdrawal(Box::new(withdrawn));
    assert_eq!(told, FollowUps::call(announced));
    Ok(())
}

#[test]
fn withdrawing_a_request_decided_meanwhile_is_refused_naming_its_decision() -> Result<()> {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED)?;
    let db = shoal_store::test_support::write(&mut db)?;
    owners(&db)?;
    let selected = pending_port(&db, "web")?;
    decide(&db, &selected.key, false)?;
    let error = withdraw(&db, &selected).unwrap_err().to_string();
    assert!(error.contains("denied"), "{error}");
    assert_eq!(stands(&db, &selected)?, (DecisionStatus::Denied, true));
    Ok(())
}

#[test]
fn retiring_a_request_withdrawn_meanwhile_leaves_it_withdrawn() -> Result<()> {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED)?;
    let db = shoal_store::test_support::write(&mut db)?;
    owners(&db)?;
    let request = pending_port(&db, "web")?;
    withdraw(&db, &request)?;
    retire(&db, &request.key)?;
    assert_eq!(stands(&db, &request)?, (DecisionStatus::Withdrawn, false));
    Ok(())
}

#[test]
fn retiring_a_request_approved_meanwhile_outdates_the_approval() -> Result<()> {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED)?;
    let db = shoal_store::test_support::write(&mut db)?;
    owners(&db)?;
    let request = pending_port(&db, "web")?;
    decide(&db, &request.key, true)?;
    retire(&db, &request.key)?;
    assert_eq!(stands(&db, &request)?, (DecisionStatus::Outdated, false));
    Ok(())
}

#[test]
fn the_gate_never_denies_a_request_the_user_approved_meanwhile() -> Result<()> {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED)?;
    let db = shoal_store::test_support::write(&mut db)?;
    owners(&db)?;
    let request = pending_port(&db, "web")?;
    assert!(gated::give_gate(&db, &request.key)?);
    decide(&db, &request.key, true)?;
    assert!(gated::deny(&db, &request.key).is_err());
    assert_eq!(stands(&db, &request)?, (DecisionStatus::Approved, true));
    Ok(())
}

#[test]
fn the_gate_takes_only_a_pending_request_nobody_else_decides() {
    use gated::{Handoff, handoff};
    let fresh = merge("abc", "merge it");
    assert_eq!(handoff(&fresh), Handoff::Gives);
    let deciding = ApprovalRequest {
        gate: Some(GateStep::Deciding),
        ..fresh.clone()
    };
    assert_eq!(handoff(&deciding), Handoff::Keeps);
    let refused = [
        ApprovalRequest {
            status: DecisionStatus::Approved,
            ..deciding.clone()
        },
        ApprovalRequest {
            routed: true,
            ..fresh.clone()
        },
        ApprovalRequest {
            gate: Some(GateStep::Allowed),
            ..fresh.clone()
        },
        // The user approved it before its announcement handed it on.
        ApprovalRequest {
            operation: Some("push".into()),
            ..fresh
        },
    ];
    for request in refused {
        assert_eq!(handoff(&request), Handoff::Refuses, "{request:?}");
    }
}

#[test]
fn a_restart_strands_an_allow_whose_push_it_forgot() -> Result<()> {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED)?;
    let db = shoal_store::test_support::write(&mut db)?;
    owners(&db)?;
    let request = pending_port(&db, "web")?;
    assert!(gated::give_gate(&db, &request.key)?);
    gated::allow(&db, &request.key)?;
    // Carrying out the allow started a push.
    let pushing = ApprovalRequest {
        operation: Some("push".into()),
        ..by_key(&db, &request.key)?.unwrap()
    };
    save(&db, &pushing)?;
    assert!(gated::stranded(&db)?.is_empty());

    proposals::forget_pushes(&db)?;
    let stranded = gated::stranded(&db)?;
    let keys: Vec<_> = stranded.iter().map(|request| &request.key).collect();
    assert_eq!(keys, [&request.key]);
    Ok(())
}

#[tokio::test]
async fn a_pr_proposal_whose_record_does_not_decode_keeps_no_space() -> Result<()> {
    use shoal_protocol::approvals::PullSpecification;
    let fixture = &Fixture::new().await;
    fixture
        .store()
        .write(|db| {
            owners(db)?;
            let owner = SpaceId::from("owner");
            let pull = PullSpecification {
                pull: Box::new(shoal_forge_types::items::create::NewPull {
                    head: "worker".into(),
                    ..Default::default()
                }),
                commit: "a".repeat(40).into(),
                branch: "worker".into(),
                agent: None,
                follow_up: None,
                push: None,
            };
            let mut proposal = sample(&owner, Target::PrOpen);
            (proposal.name, proposal.specification) =
                (proposals::PR.into(), Specification::Pull(pull));
            save(db, &proposal)?;
            let among = shoal_store::among::Among::new([&owner]);
            let pending = proposals::pull_pending_among(db, &among)?;
            assert_eq!(pending, std::collections::HashSet::from([owner.clone()]));
            db.execute(
                "UPDATE access_requests SET record='{}' WHERE id=?1",
                [&proposal.key],
            )?;
            assert!(proposals::pull_pending_among(db, &among)?.is_empty());
            Ok(())
        })
        .await
}

#[tokio::test]
async fn the_machine_s_own_work_asks_no_one_for_approval() -> Result<()> {
    let fixture = &Fixture::new().await;
    fixture
        .store()
        .write(|db| {
            owners(db)?;
            let job = SpaceId::from("owner");
            seeds::parent(db, &job, &SpaceId::system())?;
            let target = Target::Resource {
                scope: Scope::Global,
                pool: "simulators".into(),
            };
            let refused = super::store::check(db, sample(&job, target))
                .unwrap_err()
                .to_string();
            assert!(refused.contains("below the system space"), "{refused}");
            let recorded: i64 =
                db.query_row("SELECT count(*) FROM access_requests", [], |row| row.get(0))?;
            assert_eq!(recorded, 0);
            Ok(())
        })
        .await
}
