use crate::daemon::test_support::{
    manager,
    readers::{NARROW, READING, allowed, refusal, workspace_beside_readers},
};
use crate::protocol::{ConfigMethod, DemoMethod};
use shoal_protocol::{demos::DemoUse, space_names::SpaceSelector};

/// A caller watches the demos of a workspace it reads, configured and
/// running, and types into none of them without controlling it.
#[tokio::test]
async fn a_caller_watches_the_demos_of_a_workspace_it_reads_and_operates_none() {
    let (temp, manager) = manager().await;
    let top = workspace_beside_readers(&manager, temp.path()).await;
    let listing = |purpose| DemoMethod::ListDemos {
        workspace: Some(SpaceSelector::id(&top.id)),
        purpose,
    };
    let screen = || DemoMethod::ReadDemoScreen {
        workspace: SpaceSelector::id(&top.id),
        name: "tui".into(),
        lines: 1,
    };
    let keys = || DemoMethod::SendDemoKeys {
        workspace: SpaceSelector::id(&top.id),
        name: "tui".into(),
        keys: "q".into(),
    };
    let configured = || ConfigMethod::Demos {
        space: SpaceSelector::id(&top.id),
    };
    assert!(allowed(&manager, READING, listing(DemoUse::Watch)).await);
    assert!(allowed(&manager, READING, screen()).await);
    assert!(allowed(&manager, READING, configured()).await);
    assert!(!allowed(&manager, NARROW, listing(DemoUse::Watch)).await);
    assert!(!allowed(&manager, NARROW, screen()).await);
    assert!(!allowed(&manager, NARROW, configured()).await);
    for operating in [listing(DemoUse::Operate), keys()] {
        let refused = refusal(&manager, READING, operating).await.unwrap();
        assert!(refused.contains("the user coordinates it"), "{refused}");
    }
}
