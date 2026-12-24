use shoal_core::test_support::stalls::guard;
use std::time::Duration;

use shoal_protocol::{caffeine::CaffeineEnd, keep_awake::KeepAwake};

use super::handle;
use crate::{
    daemon::{
        answer::Answer,
        scope::{Access, Caller, Scoped},
        test_support::{chat, manager},
    },
    protocol::{Body, MachineMethod},
};

#[tokio::test]
async fn only_the_user_pauses_a_machine_which_admits_nothing_until_unpaused() {
    let (_temp, manager) = manager().await;
    let space = chat(&manager, "talk", "worker", None, None).await;
    let caller = Caller {
        space_id: space.id.clone(),
        execution: None,
        granted: None,
        access: Access::Full,
        vouched: None,
        device: None,
    };
    let mut pause = MachineMethod::PauseMachine { machine: None };
    assert!(pause.scope(&manager, &caller).await.is_err());
    let Answer::Body(Body::MachinePaused(paused)) =
        handle(&manager, pause, Caller::root()).await.unwrap()
    else {
        panic!("not a pause's answer");
    };
    assert!(manager.agents.agent_queue().holds_admission());
    assert_eq!(manager.agents.paused_since(), Some(paused.since));
    // The unpause is refused until the pause's stop, in the background, ended.
    let unpaused = guard("the unpause", async {
        loop {
            let unpause = MachineMethod::UnpauseMachine { machine: None };
            if let Ok(Answer::Body(Body::MachineUnpaused(unpaused))) =
                handle(&manager, unpause, Caller::root()).await
            {
                return unpaused;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    });
    let unpaused = unpaused.await;
    assert_eq!(unpaused.paused_since, Some(paused.since));
    assert!(!manager.agents.agent_queue().holds_admission());
}

#[tokio::test]
async fn only_the_user_caffeinates_a_machine() {
    let (_temp, manager) = manager().await;
    let space = chat(&manager, "talk", "worker", None, None).await;
    let caller = Caller {
        space_id: space.id.clone(),
        execution: None,
        granted: None,
        access: Access::Full,
        vouched: None,
        device: None,
    };
    let until = crate::time::UnixTime::now() + Duration::from_secs(3600);
    let mut caffeinate = MachineMethod::CaffeinateMachine {
        machine: None,
        level: KeepAwake::Off,
        ends: CaffeineEnd::At(until),
    };
    assert!(caffeinate.scope(&manager, &caller).await.is_err());
    let Answer::Body(Body::MachineCaffeinated(caffeine)) =
        handle(&manager, caffeinate, Caller::root()).await.unwrap()
    else {
        panic!("not a caffeine's answer");
    };
    assert_eq!(
        (caffeine.level, caffeine.ends),
        (KeepAwake::Off, CaffeineEnd::At(until))
    );
    assert_eq!(manager.agents.caffeine(), Some(caffeine));
    assert_eq!(manager.agents.keep_awake(), KeepAwake::Off);
}

#[tokio::test]
async fn any_caller_lists_this_machines_skills() {
    let (_temp, manager) = manager().await;
    let space = chat(&manager, "talk", "worker", None, None).await;
    let caller = Caller {
        space_id: space.id.clone(),
        execution: None,
        granted: None,
        access: Access::Full,
        vouched: None,
        device: None,
    };
    let mut list = MachineMethod::ListSkills { machine: None };
    assert!(list.scope(&manager, &caller).await.unwrap().is_none());
    let Answer::Body(Body::Skills(_)) = handle(&manager, list, &caller).await.unwrap() else {
        panic!("not a listing of skills");
    };
}
