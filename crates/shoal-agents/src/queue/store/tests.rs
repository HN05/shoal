use super::*;
use crate::stand_in::Fixture;

#[tokio::test]
async fn the_last_sequence_number_holds_after_the_newest_entry_leaves() {
    let fixture = Fixture::new().await;
    let repo = fixture.repository().await;
    let id = repo.id.clone();
    let (before, after) = (fixture.agents.store)
        .write(move |db| {
            db.execute(
                "INSERT INTO agent_queue(id,kind,repository_id,plan,env,state,record)
                 VALUES ('gone','launch',?1,'{}','{}','queued','{\"name\":\"gone\",\"agent\":\"claude\",\"created_at\":10}')",
                [&id],
            )?;
            let before = last_seq(db)?;
            db.execute("DELETE FROM agent_queue WHERE id='gone'", [])?;
            Ok((before, last_seq(db)?))
        })
        .await
        .unwrap();
    assert!(before > 0);
    assert_eq!(after, before);
}

#[tokio::test]
async fn the_waiting_launches_are_read_with_their_issues_labels() {
    let fixture = Fixture::new().await;
    crate::queue::tests::limit_globally(&fixture, 1);
    let labelled = async |name: &str| {
        let mut request = crate::queue::tests::request(&fixture, name, false).await;
        request.start.launch.issue = Some(crate::protocol::operations::LaunchIssue {
            url: "https://forge.example/team/repo/issues/1".parse().unwrap(),
            title: "Labelled".into(),
            labels: vec![format!("area/{name}")],
        });
        let admission = fixture.agents.queue_add(&*fixture.daemon, request).await;
        admission.unwrap().entry.unwrap()
    };
    let started = labelled("started").await;
    let waiting = labelled("waiting").await;
    assert_eq!(started.state, QueueState::Starting);

    let read = fixture.agents.store.write(|db| labelled_launches(db));
    let launch = LabelledLaunch {
        id: waiting.id,
        repository: waiting.repository_id.unwrap(),
        labels: vec!["area/waiting".into()],
    };
    assert_eq!(read.await.unwrap(), [launch]);
}

#[tokio::test]
async fn a_launch_queues_the_agent_of_the_workspace_it_opens_alone() {
    let fixture = Fixture::new().await;
    let other = fixture.workspace("other").await;
    let launched = crate::queue::tests::add(&fixture, "launched").await;
    let launched = launched.entry.unwrap().space().unwrap().clone();

    let queues = fixture.agents.store.write(move |db| {
        Ok([launched, other.id].map(|space| queues_agent_of(db, &space).unwrap()))
    });
    assert_eq!(queues.await.unwrap(), [true, false]);
}

#[tokio::test]
async fn a_waiting_job_queues_in_its_repository_without_holding_work_there() {
    let fixture = Fixture::new().await;
    let repo = fixture.repository().await.id;
    let other = fixture.repository_named("other").await.id;
    let job = serde_json::from_value(serde_json::json!({
        "job": {"handle": "h", "id": 1, "run": 1, "name": "rust", "labels": ["shoal"]},
        "run": {"url": "https://forge.example/team/repo/actions/runs/1", "workflow": "ci.yml", "commit": "abc", "trigger": "other"},
    }))
    .unwrap();
    let read = fixture.agents.store.write(move |db| {
        crate::queue::jobs::queue(db, &repo, &job)?;
        let read = |repository| {
            Ok::<_, anyhow::Error>((queues_in(db, repository)?, queues_work_in(db, repository)?))
        };
        let waiting = [read(&repo)?, read(&other)?];
        let [entry] = &crate::queue::jobs::in_state(db, QueueState::Queued, None)?[..] else {
            panic!("the job is not the one waiting entry");
        };
        let moved =
            QueueLifecycle::transition(db, &entry.id, &[QueueState::Queued], QueueState::Starting)?;
        assert_eq!(moved, shoal_store::transitions::Transition::Moved);
        Ok((waiting, read(&repo)?))
    });
    let (waiting, admitted) = read.await.unwrap();
    assert_eq!(waiting, [(true, false), (false, false)]);
    assert_eq!(admitted, (true, true));
}

#[tokio::test]
async fn a_launch_in_a_space_removed_before_it_records_is_refused() {
    let fixture = Fixture::new().await;
    let request = crate::queue::tests::request(&fixture, "worker", false).await;
    let launch = Launch {
        id: QueueEntryId::generate(),
        repository: None,
        request: request.into(),
        state: QueueState::Queued,
        space: Some("gone".into()),
        scope: None,
        awaits: Awaits::FailedSetup,
    };
    let (records, removals) = (
        fixture.agents.records.clone(),
        fixture.agents.removals.clone(),
    );
    let recorded = (fixture.agents.store)
        .write(move |tx| {
            let refused = insert_launch(tx, &*records, &*removals, &launch);
            Ok((
                refused.map_err(|error| error.to_string()),
                queues_launch_in(tx, &"gone".into())?,
            ))
        })
        .await
        .unwrap();
    let (refused, queued) = recorded;
    let reason = refused.unwrap_err();
    assert!(reason.contains("was removed"), "{reason}");
    assert!(!queued);
}
