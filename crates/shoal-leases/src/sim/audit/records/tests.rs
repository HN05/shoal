use super::*;

fn clean_request(workspace: &str, name: &str) -> CleanRequest {
    let mut request = SimRequest::new(name.into());
    (request.clean, request.reason) = (true, Some("first launch".into()));
    CleanRequest {
        workspace_id: workspace.into(),
        workspace_name: "fix".into(),
        repository_id: "repo".into(),
        execution_id: Some("execution".into()),
        requested_at: UnixTime::from_seconds(1),
        updated_at: UnixTime::from_seconds(2),
        attempts: 1,
        request,
        status: CleanRequestStatus::Requested,
        action: Some(CleanAction::CreateAfterEviction),
        simulator_id: Some("sim".into()),
        udid: Some("U".into()),
        apps_removed: Some(3),
        erase_completed: false,
        evicted: vec![EvictedDevice {
            id: "old".into(),
            udid: None,
            installed_apps: Some(1),
        }],
        error: None,
    }
}

#[test]
fn a_clean_request_round_trips_through_its_record() -> Result<()> {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED)?;
    let db = &shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED)?;
    let mut audit = clean_request("A", "default");
    insert(db, &audit);
    (audit.status, audit.attempts) = (CleanRequestStatus::Busy, 2);
    record(db, &audit)?;

    let found = find(&db.state(), &audit.request.request_id).expect("the saved request");
    assert_eq!(serde_json::to_value(&found)?, serde_json::to_value(&audit)?);
    Ok(())
}

#[test]
fn history_lists_a_workspace_s_requests_newest_first() -> Result<()> {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED)?;
    let db = &shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED)?;
    for (workspace, name) in [("A", "first"), ("B", "other"), ("A", "second")] {
        insert(db, &clean_request(workspace, name));
    }
    let names = |entries: Vec<AuditEntry>| -> Vec<String> {
        entries
            .into_iter()
            .map(|e| e.request.request.name)
            .collect()
    };
    let owner = SpaceId::from("A");
    assert_eq!(
        names(history(&db.state(), Some(&owner), 10, None)),
        ["second", "first"]
    );
    assert_eq!(
        names(history(&db.state(), None, 10, Some(3))),
        ["other", "first"]
    );
    Ok(())
}

#[test]
fn interrupting_marks_only_requests_in_progress() -> Result<()> {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED)?;
    let db = &shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED)?;
    let mut busy = clean_request("A", "busy");
    busy.status = CleanRequestStatus::Busy;
    let running = clean_request("A", "running");
    insert(db, &busy);
    insert(db, &running);
    interrupt(db)?;
    let status = |audit: &CleanRequest| -> Result<CleanRequestStatus> {
        Ok(find(&db.state(), &audit.request.request_id)
            .expect("saved")
            .status)
    };
    assert_eq!(status(&busy)?, CleanRequestStatus::Busy);
    assert_eq!(status(&running)?, CleanRequestStatus::Interrupted);
    Ok(())
}

#[test]
fn only_a_busy_request_begins_another_attempt() -> Result<()> {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED)?;
    let db = &shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED)?;
    let mut busy = clean_request("A", "busy");
    busy.status = CleanRequestStatus::Busy;
    insert(db, &busy);

    let retried = begin(db, clean_request_like(&busy))?;
    assert_eq!(
        (retried.status, retried.attempts),
        (CleanRequestStatus::Requested, 2)
    );
    // The attempt it began is in progress when the same request comes again.
    let error = begin(db, clean_request_like(&busy))
        .unwrap_err()
        .to_string();
    assert!(error.contains("is requested"), "{error}");
    let found = find(&db.state(), &busy.request.request_id).expect("the request");
    assert_eq!(
        (found.status, found.attempts),
        (CleanRequestStatus::Requested, 2)
    );
    Ok(())
}

#[test]
fn a_request_interrupted_since_its_attempt_began_records_nothing_more() -> Result<()> {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED)?;
    let db = &shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED)?;
    let mut audit = begin(db, clean_request("A", "default"))?;
    interrupt(db)?;

    audit.erase_completed = true;
    let error = record(db, &audit).unwrap_err().to_string();
    assert!(error.contains("is interrupted"), "{error}");
    audit.status = CleanRequestStatus::Acquired;
    let error = record(db, &audit).unwrap_err().to_string();
    assert!(error.contains("is interrupted"), "{error}");
    let found = find(&db.state(), &audit.request.request_id).expect("the request");
    assert_eq!(found.status, CleanRequestStatus::Interrupted);
    assert!(!found.erase_completed);
    Ok(())
}

/// A new attempt of the request `audit` records, as a caller makes it.
fn clean_request_like(audit: &CleanRequest) -> CleanRequest {
    CleanRequest {
        status: CleanRequestStatus::Requested,
        attempts: 1,
        error: None,
        ..audit.clone()
    }
}

/// Clean requests as their records keep them, which take every part of
/// their shape.
pub(super) fn requests() -> Vec<StoredRequest> {
    let requests = serde_json::json!([
        {
            "id": 1, "request_id": "req-0", "workspace_id": "work", "status": "acquired",
            "workspace_name": "fix", "repository_id": "repo", "execution_id": "run",
            "requested_at": 1, "updated_at": 2, "attempts": 1,
            "request": {"clean": true, "name": "default", "profile": "phone",
                "device": "iPhone", "runtime": "iOS 18", "reason": "first launch",
                "queue": true},
            "action": "erase", "simulator_id": "sim", "udid": "U", "apps_removed": 2,
            "erase_completed": true,
            "evicted": [{"id": "old", "udid": "W", "installed_apps": 3}],
            "error": "simctl failed",
        },
        {
            "id": 2, "request_id": "req-1", "workspace_id": "work", "status": "busy",
            "workspace_name": "fix", "repository_id": "repo", "execution_id": null,
            "requested_at": 1, "updated_at": 1, "attempts": 0,
            "request": {"clean": false, "name": "default", "profile": null,
                "device": null, "runtime": null, "reason": null, "queue": false},
            "action": null, "simulator_id": null, "udid": null, "apps_removed": null,
            "erase_completed": false, "evicted": [], "error": null,
        },
        {
            "id": 3, "request_id": "req-2", "workspace_id": "other", "status": "requested",
            "workspace_name": "app", "repository_id": "repo", "execution_id": null,
            "requested_at": 5, "updated_at": 6, "attempts": 2,
            "request": {"clean": false, "name": "default", "profile": null,
                "device": null, "runtime": null, "reason": null, "queue": false},
            "action": "create_after_eviction", "simulator_id": "new", "udid": "Y",
            "apps_removed": null, "erase_completed": false,
            "evicted": [{"id": "old", "udid": null, "installed_apps": null}], "error": null,
        },
        {
            "id": 4, "request_id": "req-3", "workspace_id": "work", "status": "failed",
            "workspace_name": "app", "repository_id": "repo", "execution_id": null,
            "requested_at": 3, "updated_at": 4, "attempts": 1,
            "request": {"clean": false, "name": "default", "profile": null,
                "device": null, "runtime": null, "reason": null, "queue": false},
            "action": "create", "simulator_id": "new", "udid": "X", "apps_removed": null,
            "erase_completed": false, "evicted": [], "error": "simctl create failed",
        },
        {
            "id": 5, "request_id": "req-4", "workspace_id": "work", "status": "interrupted",
            "workspace_name": "app", "repository_id": "repo", "execution_id": null,
            "requested_at": 7, "updated_at": 7, "attempts": 1,
            "request": {"clean": true, "name": "default", "profile": null,
                "device": null, "runtime": null, "reason": "retry", "queue": false},
            "action": null, "simulator_id": null, "udid": null, "apps_removed": null,
            "erase_completed": false, "evicted": [], "error": null,
        },
    ]);
    serde_json::from_value(requests).unwrap()
}
