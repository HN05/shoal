use shoal_protocol::hub::Updating;

use super::handle;
use crate::daemon::{answer::Answer, scope::Access};
use crate::{
    daemon::{
        scope::Caller,
        test_support::{chat, manager, repository},
    },
    protocol::{Body, HubMethod},
};

fn caller(space: &shoal_ids::space_ids::SpaceId) -> Caller {
    Caller {
        space_id: space.clone(),
        execution: None,
        granted: None,
        access: Access::Full,
        vouched: None,
        device: None,
    }
}

#[tokio::test]
async fn a_space_updates_as_its_daemon_permission_allows() {
    let (temp, manager) = manager().await;
    let checkout = repository(temp.path(), "repo");
    let repo = (manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None))
    .await
    .unwrap();
    let config = "[modes.plan.permissions]\ndaemon = 'direct'\n";
    (manager.write_local_config(&repo.id, Some(config.into())))
        .await
        .unwrap();
    let direct = chat(&manager, "direct", "plan", Some(&repo), None).await;
    let denied = chat(&manager, "denied", "worker", Some(&repo), None).await;

    let update = |space| {
        let manager = manager.clone();
        async move {
            let update = HubMethod::UpdateHub { version: None };
            handle(&manager, update, &caller(space)).await
        }
    };
    let Err(refused) = update(&denied.id).await else {
        panic!("a space the daemon permission denies updated");
    };
    let refused = format!("{refused:#}");
    assert!(refused.contains("\"deny\""), "{refused}");
    // Past its permission, it finds this machine in no hub, which installs
    // the release itself.
    let allowed = update(&direct.id).await.unwrap();
    assert!(matches!(
        allowed,
        Answer::Body(Body::Updating(Updating::Here {
            version: None,
            hub_release: None
        }))
    ));
}

#[tokio::test]
async fn only_the_user_renames_the_hub_s_machines() {
    let (_temp, manager) = manager().await;
    let space = chat(&manager, "renamer", "chat", None, None).await;
    let rename = HubMethod::RenameHubMember {
        member: "laptop".into(),
        name: "desk".into(),
    };
    let Err(refused) = handle(&manager, rename, &caller(&space.id)).await else {
        panic!("a scoped caller renamed a machine");
    };
    assert!(
        format!("{refused:#}").contains("own terminal"),
        "{refused:#}"
    );
}
