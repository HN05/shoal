use std::sync::Arc;

use futures_util::future::BoxFuture;
use shoal_protocol::config::permissions::{Permissions, PermissionsConfig};
use shoal_protocol::hub::directory::HubView;
use shoal_protocol::scope_tokens::ScopeToken;

use super::*;
use crate::daemon::{Hub, Reported};
use crate::stand_in::{Fixture, gate::Ungated, hub::Alone};
use shoal_daemon_base::permitted_actions::Action;

/// A hub whose only space elsewhere is `far`, which its machine reports
/// with `permissions`.
struct Far {
    far: SpaceId,
    permissions: Permissions,
}

impl Hub for Far {
    fn vouched_caller(&self, token: &ScopeToken) -> Option<Caller> {
        Alone.vouched_caller(token)
    }

    fn runs_elsewhere<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, bool> {
        Box::pin(async move { *id == self.far })
    }

    fn ancestors_elsewhere<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Vec<SpaceId>> {
        Alone.ancestors_elsewhere(id)
    }

    fn reached_through_elsewhere<'a>(&'a self, root: &'a SpaceId) -> BoxFuture<'a, Vec<SpaceId>> {
        Alone.reached_through_elsewhere(root)
    }

    fn reaches_elsewhere<'a>(
        &'a self,
        caller: &'a Caller,
        id: &'a SpaceId,
    ) -> BoxFuture<'a, Result<bool>> {
        Alone.reaches_elsewhere(caller, id)
    }

    fn deciders_elsewhere<'a>(
        &'a self,
        id: &'a SpaceId,
        online: bool,
    ) -> BoxFuture<'a, Vec<SpaceId>> {
        Alone.deciders_elsewhere(id, online)
    }

    fn permissions_elsewhere<'a>(
        &'a self,
        id: &'a SpaceId,
        repository: Option<&'a RepositoryId>,
    ) -> BoxFuture<'a, Result<Option<Permissions>>> {
        Alone.permissions_elsewhere(id, repository)
    }

    fn space_permissions_elsewhere<'a>(
        &'a self,
        id: &'a SpaceId,
        _: Option<&'a RepositoryId>,
    ) -> BoxFuture<'a, Result<Option<Permissions>>> {
        let reported = (*id == self.far).then_some(self.permissions);
        Box::pin(async move { Ok(reported) })
    }

    fn reported_above<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Option<Reported>>> {
        Alone.reported_above(id)
    }

    fn repositories_view(&self) -> BoxFuture<'_, Result<Option<HubView>>> {
        Alone.repositories_view()
    }
}

/// The party of `far` and space 0 that decides a request to restart the
/// daemon from a chat, where `far`'s machine reports `permissions`.
async fn decider_of_restart(permissions: PermissionsConfig) -> SpaceId {
    let far = SpaceId::from("far");
    let permissions = Permissions::of_mode(permissions);
    let hub = Far {
        far: far.clone(),
        permissions,
    };
    let fixture = Arc::new(
        Fixture::in_no_hub(|daemon| {
            daemon.gate = Box::new(Ungated);
            daemon.hub = Box::new(hub);
        })
        .await,
    );
    fixture.configure("[permissions]\ndaemon = 'propose'\n");
    let chat = fixture.chat("chat", "chat", None, None).await;
    fixture.run_agent(&chat.id);
    let restart = Action::new(PermissionKey::Daemon, "shoal daemon restart");
    let asked = (fixture.coordination)
        .authorize_action(&**fixture, &Caller::of_space(chat.id.clone()), restart)
        .await;
    let Err(error) = asked else {
        panic!("the chat restarts the daemon without asking");
    };
    let request = error.downcast::<crate::approvals::Undecided>().unwrap().0;
    let parties = vec![far, SpaceId::root()];
    let decider = (fixture.coordination).nearest_holder(&**fixture, &request, parties);
    decider.await.unwrap()
}

#[tokio::test]
async fn a_party_elsewhere_decides_by_the_permissions_its_machine_reports() {
    let decider = decider_of_restart(PermissionsConfig::ROOT).await;
    assert_eq!(decider, SpaceId::from("far"));
    let decider = decider_of_restart(PermissionsConfig::KEY_DEFAULTS).await;
    assert_eq!(decider, SpaceId::root());
}

#[test]
fn the_first_party_that_holds_every_key_at_direct_decides() {
    let (near, far) = (SpaceId::from("near"), SpaceId::from("far"));
    let all = Permissions::of_mode(PermissionsConfig::ROOT);
    let defaults = Permissions::of_mode(PermissionsConfig::KEY_DEFAULTS);
    let parties = |near_holds: Option<Permissions>| {
        vec![
            (near.clone(), near_holds),
            (far.clone(), Some(all)),
            (SpaceId::root(), Some(all)),
        ]
    };
    let keys = [PermissionKey::Merge, PermissionKey::Push];
    assert_eq!(first_holder(parties(Some(all)), &keys), Some(near.clone()));
    // Defaults propose merges, and a machine that reports nothing holds
    // nothing.
    assert_eq!(
        first_holder(parties(Some(defaults)), &keys),
        Some(far.clone())
    );
    assert_eq!(first_holder(parties(None), &keys), Some(far.clone()));
    // A request no key governs goes to the nearest party.
    assert_eq!(first_holder(parties(None), &[]), Some(near));
    assert_eq!(first_holder(Vec::new(), &keys), None);
}
