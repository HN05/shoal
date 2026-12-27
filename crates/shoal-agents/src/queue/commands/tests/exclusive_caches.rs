//! Commands that name caches one consumer writes at a time.
use std::path::PathBuf;

use shoal_ids::{cache_claim_ids::CacheClaimId, execution_ids::ExecutionId};
use shoal_protocol::executions::ExecutionKind;
use shoal_schedule::exclusive::{Need, WhenBusy};

use super::*;
use crate::{
    cache_claims::{self, Claimant, Request},
    executions::ExecutionRequest,
    model::{BusyCache, CacheHolder, HeldBy},
};

async fn naming_fixture(access: &str) -> Fixture {
    let config = format!(
        "[commands]\ntest = {{ cmd = [\"cargo\", \"test\"], caches = [\"release\"] }}\n\
         [caches.release]\naccess = \"{access}\"\n\
         [env]\nRELEASE_DIR = \"{{cache.release}}\"\n\
         [machine.overload.disk]\nenabled = false"
    );
    Fixture::with_config(&config).await
}

async fn admitted(wrapper: &mut Wrapper) -> Option<CacheClaimId> {
    loop {
        match wrapper.frame().await {
            AdmissionFrame::Admitted { cache_claim, .. } => return cache_claim,
            AdmissionFrame::Waiting { .. } => {}
            frame => panic!("the command is admitted, not {frame:?}"),
        }
    }
}

async fn waits_for(wrapper: &mut Wrapper) -> HeldBy {
    match wrapper.frame().await {
        AdmissionFrame::Waiting {
            held: Some(held), ..
        } => held,
        frame => panic!("the command waits, not {frame:?}"),
    }
}

fn released_by(holder: CacheHolder) -> HeldBy {
    HeldBy::CachesBusy {
        caches: vec![BusyCache {
            cache: "release".into(),
            holder,
        }],
    }
}

fn used_by(workspace: &Workspace) -> HeldBy {
    released_by(CacheHolder::Space {
        number: Some(workspace.number),
    })
}

#[tokio::test]
async fn a_command_waits_until_the_run_that_holds_its_cache_ends() {
    let fixture = naming_fixture("wait").await;
    let holder = fixture.workspace("holder").await;
    let waiting = fixture.workspace("waiting").await;
    let mut first = admit(&fixture, &holder, false).await;
    assert!(admitted(&mut first).await.is_some());

    let mut second = admit(&fixture, &waiting, false).await;
    assert_eq!(waits_for(&mut second).await, used_by(&holder));

    first.end(whole_run(GIB)).await;
    crate::queue::tests::dispatch(&fixture).await;
    assert!(admitted(&mut second).await.is_some());
}

#[tokio::test]
async fn a_registered_command_keeps_its_cache_until_its_execution_goes() {
    let fixture = naming_fixture("wait").await;
    let holder = fixture.workspace("holder").await;
    let mut first = admit(&fixture, &holder, false).await;
    let claim = admitted(&mut first).await.unwrap();
    command_execution(&fixture, &holder, "running", std::process::id()).await;
    let running = ExecutionId::from("running");
    (fixture.agents.store)
        .write(move |tx| cache_claims::give_to_execution(tx, &claim, &running))
        .await
        .unwrap();
    first.end(whole_run(GIB)).await;

    let mut second = admit(&fixture, &fixture.workspace("waiting").await, false).await;
    assert_eq!(waits_for(&mut second).await, used_by(&holder));

    (fixture.agents.store)
        .write(|tx| {
            crate::executions::records::remove(tx, &"running".into(), None);
            Ok(())
        })
        .await
        .unwrap();
    crate::queue::tests::dispatch(&fixture).await;
    assert!(admitted(&mut second).await.is_some());
}

/// Where a command that `workspace` registers under `claim` finds the cache.
async fn release_dir(
    fixture: &Fixture,
    workspace: &Workspace,
    claim: Option<CacheClaimId>,
) -> Option<PathBuf> {
    let request = ExecutionRequest {
        shoal_run: true,
        cache_claim: claim,
        ..Default::default()
    };
    let space = SpaceSelector::id(&workspace.id);
    let started = fixture.agents.begin_execution_placed(
        &*fixture.daemon,
        &space,
        None,
        ExecutionKind::Command,
        Caller::root(),
        request,
    );
    let environment = started.await.unwrap().plan.environment;
    environment.get("RELEASE_DIR").map(PathBuf::from)
}

#[tokio::test]
async fn a_command_that_waits_for_nobody_gets_an_empty_directory_of_its_own() {
    let fixture = naming_fixture("none").await;
    let mut directories = Vec::new();
    let mut wrappers = Vec::new();
    for name in ["first", "second"] {
        let workspace = fixture.workspace(name).await;
        let mut wrapper = admit(&fixture, &workspace, false).await;
        let claim = admitted(&mut wrapper).await.unwrap();
        let directory = release_dir(&fixture, &workspace, Some(claim)).await;
        directories.push(directory.unwrap());
        wrappers.push(wrapper);
    }
    let [held, temporary] = &directories[..] else {
        panic!("{directories:?}");
    };
    assert!(held.ends_with(".caches/exclusive/release"), "{held:?}");
    assert!(temporary.is_dir());
    assert_ne!(held, temporary);

    let other = fixture.workspace("other").await;
    assert_eq!(release_dir(&fixture, &other, None).await, None);
}

#[tokio::test]
async fn no_requested_start_skips_the_holder_of_a_cache() {
    let fixture = naming_fixture("wait").await;
    let holder = fixture.workspace("holder").await;
    let mut first = admit(&fixture, &holder, false).await;
    assert!(admitted(&mut first).await.is_some());

    let mut second = admit(&fixture, &fixture.workspace("impatient").await, true).await;
    let AdmissionFrame::Stop { reason, .. } = second.frame().await else {
        panic!("the start is refused");
    };
    let selector = shoal_selectors::Selector::Space(holder.number);
    assert!(
        reason.contains(&format!("which {selector} uses")),
        "{reason}"
    );
}

#[tokio::test]
async fn a_command_waits_for_the_warming_that_holds_its_cache() {
    let fixture = naming_fixture("wait").await;
    let workspace = fixture.workspace("waiting").await;
    let warming = Request {
        repository: workspace.repository_id().clone(),
        claimant: Claimant::Warming("docs".into()),
        needs: vec![Need {
            cache: "release".into(),
            when_busy: WhenBusy::Wait,
        }],
    };
    let claim = (fixture.agents.store)
        .write(move |tx| Ok(cache_claims::claim(tx, &warming).unwrap()))
        .await
        .unwrap();

    let mut wrapper = admit(&fixture, &workspace, false).await;
    // It lends the warming its rank, and has no patience that would end.
    let awaited = HeldBy::Warming {
        caches: vec!["docs".into()],
        until: None,
    };
    assert_eq!(waits_for(&mut wrapper).await, awaited);

    fixture.agents.agent_queue.end_claims([claim.id]);
    crate::queue::tests::dispatch(&fixture).await;
    assert!(admitted(&mut wrapper).await.is_some());
}
