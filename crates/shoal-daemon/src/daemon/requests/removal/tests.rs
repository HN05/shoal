use super::*;
use crate::daemon::scope::Access;
use crate::daemon::scope::Scoped;
use crate::{
    daemon::test_support::{chat, manager, vouched_admin},
    removal::UnsavedWork,
};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::space_names::SpaceSelector;

fn caller(space: &SpaceId) -> Caller {
    Caller {
        space_id: space.clone(),
        execution: None,
        granted: None,
        access: Access::Full,
        vouched: None,
        device: None,
    }
}

/// A caller on another machine reads the package of a removed space's
/// record kept here where it may restore it, as its `admin` permission
/// allows; one whose scope misses the record's parent is refused.
#[tokio::test]
async fn a_removed_record_s_package_goes_to_a_caller_that_may_restore_it() {
    use crate::removal::InspectionPolicy;
    use shoal_protocol::config::permissions::Acting;

    let (_root, manager) = manager().await;
    let planner = chat(&manager, "planner", "chat", None, None).await;
    let notes = chat(&manager, "notes", "chat", None, Some(&planner.id)).await;
    let other = chat(&manager, "other", "chat", None, None).await;
    let selector = SpaceSelector::id(&notes.id);
    (manager.spaces.remove_selected(
        &*manager,
        &selector,
        UnsavedWork::default(),
        InspectionPolicy::GitOnly,
    ))
    .await
    .unwrap();
    let reading = || RemovalMethod::ReadHeldPackage {
        space: selector.clone(),
        of: shoal_protocol::protocol::HeldPackageOf::Copy,
    };
    let direct = vouched_admin(&manager, &planner.id, Acting::Direct).await;
    let denied = vouched_admin(&manager, &planner.id, Acting::Deny).await;

    let refused = async |caller: &Caller| reading().scope(&manager, caller).await.is_err();
    assert!(reading().scope(&manager, &direct).await.unwrap().is_none());
    assert!(refused(&denied).await);
    assert!(refused(&caller(&other.id)).await);
}

#[tokio::test]
async fn restore_requires_control_of_the_recorded_and_chosen_parents() {
    let (_root, manager) = manager().await;
    let lead = chat(&manager, "lead", "chat", None, None).await;
    let child = chat(&manager, "notes", "chat", None, Some(&lead.id)).await;
    let other = chat(&manager, "other", "chat", None, None).await;
    let space = SpaceSelector::id(&child.id);
    manager
        .spaces
        .remove_selected(
            &*manager,
            &space,
            UnsavedWork::default(),
            InspectionPolicy::GitOnly,
        )
        .await
        .unwrap();
    let restore = |parent| RemovalMethod::RestoreSpace {
        space: space.clone(),
        parent: Some(parent),
    };
    let scoped = caller(&lead.id);
    let outside = SpaceSelector::id(&other.id);
    for parent in [outside.clone(), SpaceSelector::parse("0").unwrap()] {
        restore(parent).scope(&manager, &scoped).await.unwrap_err();
    }
    restore(outside)
        .scope(&manager, &caller(&other.id))
        .await
        .unwrap_err();
    let mut request = restore(SpaceSelector::Number(lead.number));
    request.scope(&manager, &scoped).await.unwrap();
    let RemovalMethod::RestoreSpace { parent, .. } = request else {
        unreachable!()
    };
    assert_eq!(parent, Some(SpaceSelector::id(&lead.id)));
}

#[tokio::test]
async fn import_with_admin_still_requires_control_of_the_chosen_parent() {
    let (_root, manager) = manager().await;
    let given = shoal_protocol::config::permissions::PermissionsConfig {
        admin: Some(shoal_protocol::config::permissions::Acting::Direct),
        ..Default::default()
    };
    let lead =
        crate::daemon::test_support::given_chat(&manager, "lead", "chat", None, None, given).await;
    let direct = caller(&lead.id);
    let import = |parent| {
        RemovalMethod::ImportPackage(Box::new(PackageImport {
            package: PackageSource::Stream,
            parent: Some(parent),
            repository: None,
            sessions: None,
            claim: crate::transfer::Claim::Plain,
        }))
    };
    import(SpaceSelector::parse("0").unwrap())
        .scope(&manager, &direct)
        .await
        .unwrap_err();
    import(SpaceSelector::id(&lead.id))
        .scope(&manager, &direct)
        .await
        .unwrap();
}
