use super::acquire::renew_lease;
use super::catalog::pool_status;
use super::records::{
    LEASE_COLUMNS, insert_lease, leases_query, named_lease, pool_leases, row_lease,
};
use super::usage::{PoolUsage, grouped_usage, select_member};
use super::*;
use crate::allocation::Allocation;
use crate::stand_in::Fixture;
use anyhow::Result;
use rusqlite::Connection;
use shoal_daemon_base::callers::Caller;
use shoal_daemon_base::claims::ClaimMode;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::acquirers::Acquirer;
use shoal_protocol::approvals::{DecisionStatus, PortSpecification, Specification};
use shoal_store::test_support::queries::{check_query_growth, populated_database_with};
use shoal_store::test_support::seeds;
use std::collections::BTreeSet;
use uuid::Uuid;

mod accounting;

#[test]
fn owner_lease_reads_search_existing_index() -> Result<()> {
    let db = populated_database_with(crate::migrations::TESTED)?;
    check_query_growth(
        &db,
        &leases_query(true),
        "resource_leases",
        "workspace_id",
        "owner-0",
    )
}

#[test]
fn lease_lists_preserve_global_order_and_owner_selection() -> Result<()> {
    let db = populated_database_with(crate::migrations::TESTED)?;
    let all_leases = leases(&db, None)?;
    assert_eq!(all_leases.len(), 20);
    let lease_key = |lease: &ResourceLease| {
        (
            lease.scope.to_string(),
            lease.pool.clone(),
            lease.resource.clone(),
            lease.name.clone(),
            lease.id.clone(),
        )
    };
    assert!(
        all_leases
            .windows(2)
            .all(|pair| lease_key(&pair[0]) < lease_key(&pair[1]))
    );
    for owner in ["owner-0", "owner-9", "missing", ""] {
        let expected_leases: Vec<_> = all_leases
            .iter()
            .filter(|l| l.workspace_id == owner)
            .collect();
        assert_eq!(
            serde_json::to_value(leases(&db, Some(&SpaceId::from(owner)))?)?,
            serde_json::to_value(expected_leases)?
        );
    }
    Ok(())
}

#[test]
fn lease_lists_propagate_decoding_and_prepare_errors() -> Result<()> {
    let db = populated_database_with(crate::migrations::TESTED)?;
    db.execute_batch(
        "PRAGMA ignore_check_constraints=ON;
        UPDATE resource_leases SET mode='invalid' WHERE workspace_id='owner-0';",
    )?;
    for owner in [None, Some(SpaceId::from("owner-0"))] {
        assert!(leases(&db, owner.as_ref()).is_err());
    }
    assert_eq!(leases(&db, Some(&SpaceId::from("owner-1")))?.len(), 2);
    db.execute_batch("DROP TABLE resource_leases;")?;
    for owner in [None, Some(SpaceId::from("owner-0"))] {
        assert!(leases(&db, owner.as_ref()).is_err());
    }
    Ok(())
}

#[test]
fn scopes_keep_their_stored_spelling() -> Result<()> {
    let db = Connection::open_in_memory()?;
    for (scope, text) in [
        (Scope::Global, "global"),
        (Scope::Repo("repo-id".into()), "repo/repo-id"),
    ] {
        assert_eq!(scope.to_string(), text);
        assert_eq!(text.parse::<Scope>()?, scope);
        assert_eq!(serde_json::to_value(&scope)?, text);
        assert_eq!(serde_json::from_value::<Scope>(text.into())?, scope);
        let stored: Scope = db.query_row("SELECT ?1", [&scope], |row| row.get(0))?;
        assert_eq!(stored, scope);
        assert_eq!(
            db.query_row("SELECT ?1", [&scope], |row| row.get::<_, String>(0))?,
            text
        );
    }
    for text in ["", "repo", "repo/", "local", "Global"] {
        assert!(text.parse::<Scope>().is_err(), "{text}");
        assert!(
            db.query_row("SELECT ?1", [text], |row| row.get::<_, Scope>(0))
                .is_err(),
            "{text}"
        );
    }
    Ok(())
}

#[test]
fn leases_use_named_columns() -> Result<()> {
    let db = Connection::open_in_memory()?;
    // Deliberately use a physical order different from LEASE_COLUMNS.
    db.execute_batch(
        r#"CREATE TABLE repository_resource_leases (lease_id TEXT, repository_id TEXT, record TEXT);
            CREATE TABLE resource_leases AS SELECT
            '{"resource":"member","reason":null,"created_at":123}' AS record,
            'space' AS acquirer_id, 'agent' AS acquirer, 'read' AS mode,
            'default' AS name, 'pool' AS pool, 'global' AS scope,
            'workspace' AS workspace_id, 'lease' AS id;"#,
    )?;
    let expected = serde_json::json!({
        "id": "lease", "workspace_id": "workspace", "scope": "global", "pool": "pool",
        "name": "default", "resource": "member", "reason": null, "created_at": 123, "mode": "read",
        "acquirer": {"kind": "agent", "space_id": "space"}
    });
    assert_eq!(serde_json::to_value(&leases(&db, None)?[0])?, expected);
    assert_eq!(leases(&db, Some(&SpaceId::from("workspace")))?.len(), 1);
    assert!(leases(&db, Some(&SpaceId::from("other")))?.is_empty());
    let reordered = LEASE_COLUMNS.split(',').rev().collect::<Vec<_>>().join(",");
    let lease = db.query_row(
        &format!("SELECT {reordered} FROM resource_leases"),
        [],
        row_lease,
    )?;
    assert_eq!(serde_json::to_value(lease)?, expected);
    Ok(())
}

/// The user's lease `id` of `member` in `pool` of `scope`, held by the
/// workspace `owner` in `mode`.
fn granted(
    id: &str,
    owner: &str,
    scope: &str,
    pool: &str,
    member: &str,
    mode: LockMode,
) -> ResourceLease {
    ResourceLease {
        repository: None,
        mode,
        id: id.into(),
        workspace_id: SpaceId::from(owner),
        scope: scope.parse().unwrap(),
        pool: pool.into(),
        name: id.into(),
        resource: member.into(),
        reason: None,
        created_at: shoal_protocol::time::UnixTime::from_seconds(0),
        acquirer: Acquirer::User,
    }
}

#[test]
fn allocation_reads_only_the_named_lease_and_selected_pool() -> Result<()> {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED)?;
    for owner in ["a", "b"] {
        seeds::ready_workspace(&db, owner, owner, owner)?;
    }
    db.execute_batch(
        "INSERT INTO resource_pools VALUES ('global','target','{}'),('repo/a','target','{}'),
             ('repo/b','target','{}'),('global','other','{}');",
    )?;
    let tx = shoal_store::test_support::write(&mut db)?;
    for (id, owner, scope, pool, member, mode) in [
        ("one", "a", "global", "target", "z", LockMode::Permit),
        ("two", "b", "global", "target", "a", LockMode::Read),
        ("three", "a", "repo/a", "target", "a", LockMode::Write),
        ("four", "b", "repo/b", "target", "a", LockMode::Read),
        ("five", "a", "global", "other", "a", LockMode::Permit),
    ] {
        insert_lease(&tx, &granted(id, owner, scope, pool, member, mode))?;
    }
    // Leases of another pool are left out of the selection.
    for i in 0..100 {
        let id = format!("noise-{i}");
        insert_lease(
            &tx,
            &granted(&id, "b", "global", "other", "a", LockMode::Permit),
        )?;
    }
    tx.commit()?;
    let all = leases(&db, None)?;
    for scope in [
        Scope::Global,
        Scope::Repo("a".into()),
        Scope::Repo("b".into()),
    ] {
        let selected = pool_leases(&db, &scope, "target")?;
        let expected: Vec<_> = all
            .iter()
            .filter(|l| l.scope == scope && l.pool == "target")
            .collect();
        assert_eq!(
            serde_json::to_value(&selected)?,
            serde_json::to_value(expected)?
        );
    }
    let selected = pool_leases(&db, &Scope::Global, "target")?;
    assert_eq!(selected.len(), 2);
    db.execute(
        "UPDATE resource_leases SET acquirer='agent',acquirer_id='agent' WHERE id='three'",
        [],
    )?;
    let agent = Acquirer::Agent {
        space_id: "agent".into(),
    };
    let existing = named_lease(&db, &SpaceId::from("a"), "target", "three")?.unwrap();
    assert_eq!(existing.scope, Scope::Repo("a".into()));
    assert!(named_lease(&db, &SpaceId::from("b"), "target", "three")?.is_none());
    assert!(named_lease(&db, &SpaceId::from("a"), "other", "three")?.is_none());
    let request = ResourceRequest {
        mode: None,
        kind: None,
        pool: "target".into(),
        name: "three".into(),
        resource: None,
        reason: Some("renewed".into()),
        queue: false,
    };
    // A new global definition cannot hide a repository-scoped name.
    let renewed = renew_lease(
        shoal_store::test_support::write(&mut db)?,
        &existing,
        &Scope::Global,
        request.clone(),
        &Acquirer::User,
    );
    assert!(renewed.is_err());
    // Another agent's acquire leaves the lease the agent's.
    let other = Acquirer::Agent {
        space_id: "other".into(),
    };
    renew_lease(
        shoal_store::test_support::write(&mut db)?,
        &existing,
        &existing.scope,
        request.clone(),
        &other,
    )?;
    let renewed = named_lease(&db, &SpaceId::from("a"), "target", "three")?.unwrap();
    assert_eq!(renewed.id, existing.id);
    assert_eq!(renewed.reason.as_deref(), Some("renewed"));
    assert_eq!(renewed.acquirer, agent);
    // The user's makes it the user's.
    renew_lease(
        shoal_store::test_support::write(&mut db)?,
        &renewed,
        &renewed.scope,
        request,
        &Acquirer::User,
    )?;
    let taken = named_lease(&db, &SpaceId::from("a"), "target", "three")?.unwrap();
    assert_eq!(taken.acquirer, Acquirer::User);
    Ok(())
}

#[test]
fn config_defaults_sum_member_capacities_and_reject_invalid_definitions() {
    let config: crate::config::repo::RepoConfig = toml::from_str("[resources.lock]\n[resource_pools.workers.resources.a]\n[resource_pools.workers.resources.b]\ncapacity=2\n").unwrap();
    let normalized = definitions(&config.resources, &config.resource_pools).unwrap();
    assert_eq!(normalized["lock"].capacity, 1);
    assert_eq!(normalized["workers"].capacity, 3);
    for text in [
        "[resources.lock]\ncapacity=0",
        "[resource_pools.empty]\ncapacity=2",
        "[resources.lock]\n[resource_pools.lock.resources.a]",
        "[resources.'invalid/name']",
        "[resource_pools.p.resources.a]\ncapacity=65536",
        "[resources.x]\nreason='  '",
        "[resources.cache]\nkind='rwlock'\ncapacity=2",
        "[resources.server]\nkind='repo'",
        "[resources.server]\nkind='repo'\nrepo=''",
        "[resources.server]\nkind='repo'\nrepo='../server'",
        "[resources.server]\nkind='repo'\nrepo='https://'",
        "[resources.server]\nkind='repo'\nrepo='server'\ncapacity=2",
        "[resources.server]\nrepo='server'",
    ] {
        let config: crate::config::repo::RepoConfig = toml::from_str(text).unwrap();
        assert!(
            definitions(&config.resources, &config.resource_pools).is_err(),
            "{text}"
        );
    }
    assert!(toml::from_str::<crate::config::repo::RepoConfig>("[resources.x]\ncapcity=2").is_err());
    assert!(
        toml::from_str::<crate::config::repo::RepoConfig>("[resources.x]\nkind='unknown'").is_err()
    );
}

#[test]
fn repository_resources_validate_and_layer_by_name() -> Result<()> {
    let base = crate::config::repo::parse(
        "[resources.server]\nkind='repo'\nrepo='server'\nrequires_approval=true",
    )?;
    let local = crate::config::repo::parse("[resources.server]\nkind='repo'\nrepo='other-server'")?;
    let merged = local.over(base);
    assert_eq!(
        merged.resources["server"].repo.as_deref(),
        Some("other-server")
    );
    assert!(!merged.resources["server"].requires_approval);
    for url in [
        "https://example.test/team/server.git",
        "git@example.test:team/server.git",
    ] {
        let config =
            crate::config::repo::parse(&format!("[resources.server]\nkind='repo'\nrepo='{url}'"))?;
        definitions(&config.resources, &config.resource_pools)?;
    }
    let json = serde_json::to_value(&merged.resources["server"])?;
    let restored: ResourceConfig = serde_json::from_value(json)?;
    assert_eq!(restored, merged.resources["server"]);
    Ok(())
}

#[tokio::test]
async fn queued_requests_take_freed_capacity_in_arrival_order() {
    let fixture = Fixture::new("[resources.lock]\n", "").await;
    let (leases, daemon) = (&fixture.leases, &fixture.daemon);
    let selector = fixture.selector();
    let request = |name: &str, queue: bool| ResourceRequest {
        mode: None,
        kind: None,
        pool: "lock".into(),
        name: name.into(),
        resource: None,
        reason: None,
        queue,
    };
    let acquire = async |name: &str, queue: bool| {
        let acquired =
            leases.acquire_resource(daemon, &selector, request(name, queue), Caller::root());
        match acquired.await {
            Ok(Allocation::Granted(lease)) => Ok(lease.name),
            Ok(Allocation::Busy(message)) => Err(message),
            Ok(Allocation::Approval(_)) => panic!("no approval configured"),
            Err(error) => panic!("{error:#}"),
        }
    };
    let hook = (leases.claims)
        .space_resources([&fixture.workspace.id], ClaimMode::Exclusive)
        .await
        .unwrap();
    assert!(acquire("held", true).await.is_err());
    let plain = leases.acquire_resource(daemon, &selector, request("plain", false), Caller::root());
    assert!(plain.await.is_err());
    hook.release().await.unwrap();
    assert_eq!(acquire("held", true).await.unwrap(), "held");
    let busy = acquire("first", true).await.unwrap_err();
    assert!(busy.starts_with("no compatible"), "{busy}");
    assert!(busy.ends_with("; held by worker"), "{busy}");
    let queued = acquire("second", true).await.unwrap_err();
    assert!(queued.starts_with("1 earlier"), "{queued}");
    (leases.release_resource(daemon, &selector, "lock".into(), "held".into()))
        .await
        .unwrap();
    let late = acquire("late", false).await.unwrap_err();
    assert!(
        late.starts_with("2 earlier"),
        "free capacity goes to the queue: {late}"
    );
    let queued = acquire("second", true).await.unwrap_err();
    assert!(queued.starts_with("1 earlier"), "{queued}");
    assert_eq!(acquire("first", true).await.unwrap(), "first");
    assert_eq!(acquire("first", false).await.unwrap(), "first", "renewal");
    assert!(
        acquire("second", true)
            .await
            .unwrap_err()
            .starts_with("no compatible")
    );
}

/// An approved request whose specification selects no member of its pool
/// fails the acquisition instead of letting it pick one.
#[tokio::test]
async fn an_approval_that_selects_no_member_fails_the_acquisition() {
    let fixture = Fixture::new("[resources.signing]\nrequires_approval=true\n", "").await;
    let (leases, daemon) = (&fixture.leases, &fixture.daemon);
    let selector = fixture.selector();
    let caller = Caller::of_space(fixture.workspace.id.clone());
    let request = || ResourceRequest {
        mode: None,
        kind: None,
        pool: "signing".into(),
        name: "default".into(),
        resource: None,
        reason: Some("sign build".into()),
        queue: false,
    };
    let acquire = || leases.acquire_resource(daemon, &selector, request(), &caller);
    let Allocation::Approval(pending) = acquire().await.unwrap() else {
        panic!("a scoped acquisition did not ask for approval");
    };
    let records = &fixture.records;
    records.decide(&pending.target, "default", DecisionStatus::Approved);
    let port = Specification::Port(PortSpecification {
        env: "PORT_WEB".into(),
        on_conflict: Default::default(),
        preferred: None,
        range: [3000, 3100],
    });
    records.respecify(&pending.target, "default", port);
    let Err(error) = acquire().await else {
        panic!("an approval that selects no member acquired a lease");
    };
    let error = format!("{error:#}");
    assert!(error.contains("does not select a pool member"), "{error}");
}

/// A global resource that takes another's definition stays global, as the
/// workspace's settings resolve it, rather than conflicting with it.
#[tokio::test]
async fn a_global_resource_takes_another_ones_definition() {
    let global = "[resources]\nlock = { capacity = 2 }\ncopy = { same_as = \"lock\" }\n";
    let fixture = Fixture::new(global, "").await;
    let definitions = (fixture.leases)
        .resource_definitions(&fixture.daemon, &fixture.workspace)
        .await
        .unwrap();
    let (scope, copy) = &definitions["copy"];
    assert_eq!(*scope, Scope::Global);
    assert_eq!(copy.capacity, 2);
}

#[test]
fn forgetting_a_repositorys_pools_keeps_every_other_scope() -> Result<()> {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED)?;
    db.execute_batch(
        "INSERT INTO resource_pools VALUES ('global','pool','{}'),('repo/a','pool','{}'),
             ('repo/a','other','{}'),('repo/b','pool','{}');",
    )?;
    let tx = shoal_store::test_support::write(&mut db)?;
    forget_repository_pools(&tx, &"a".into())?;
    let scopes = tx
        .prepare("SELECT scope FROM resource_pools ORDER BY scope")?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<Vec<String>>>()?;
    assert_eq!(scopes, ["global", "repo/b"]);
    Ok(())
}
