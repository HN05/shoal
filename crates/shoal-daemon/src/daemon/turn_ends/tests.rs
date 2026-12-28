use shoal_core::test_support::stalls::guard;
use shoal_ids::{execution_ids::ExecutionId, space_ids::SpaceId};

use super::relocations::Relocations;
use crate::daemon::{
    conversions::pending::ConvertedChat,
    test_support::{manager, repository},
};

/// Ends `relocations` until the conversion of `space` did, and returns
/// whether it was asked for again.
async fn ended(relocations: &mut Relocations, space: &SpaceId) -> bool {
    let mut again = false;
    while relocations.spaces().contains(space) {
        again = relocations.ended().await.as_ref() == Some(space);
    }
    again
}

#[tokio::test]
async fn a_conversion_that_waits_holds_back_no_other_and_runs_again_when_asked() {
    let (root, manager) = manager().await;
    let path = repository(root.path(), "repo");
    let repo = (manager.repositories)
        .register(path.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let mut spaces = Vec::new();
    for branch in ["waits", "goes"] {
        let workspace = manager
            .create_workspace(&repo.id, branch.into(), None, None, None)
            .await
            .unwrap();
        let chat = ConvertedChat {
            agent: "claude".into(),
            execution: ExecutionId::generate(),
            origin: None,
            mode: crate::model::chat_mode(),
            narrowing: Default::default(),
        };
        crate::daemon::test_support::record_chat_conversion(&manager, &workspace, chat).await;
        spaces.push(workspace.id);
    }
    let [waits, goes] = &spaces[..] else {
        unreachable!()
    };
    let stop = manager.claims.handovers([waits]).await.unwrap();
    let mut relocations = Relocations::default();

    relocations.start(&manager, spaces.clone());
    guard("the other conversion", ended(&mut relocations, goes)).await;

    assert!(!manager.spaces.converting(goes).await.unwrap());
    assert!(manager.spaces.converting(waits).await.unwrap());
    assert_eq!(relocations.spaces(), [waits.clone()].into());

    relocations.start(&manager, vec![waits.clone()]);
    stop.release().await.unwrap();
    let again = guard("the conversion", ended(&mut relocations, waits)).await;
    assert!(again, "one asked for while it runs starts again");
    assert!(!manager.spaces.converting(waits).await.unwrap());
}
