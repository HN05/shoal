use std::path::Path;

use shoal_protocol::repository::url_key;

use crate::stand_in::{Registered, StandIn};

#[tokio::test]
async fn a_clone_whose_remote_changed_matches_by_the_origin_its_record_holds() {
    let mut repository = shoal_protocol::test_support::repository("app", Path::new("/tmp/app"));
    repository.source = "https://forge.example/team/old.git".into();
    repository.origin = Some("https://forge.example/team/new.git".into());
    let daemon = StandIn::registering(vec![Registered {
        repository: repository.clone(),
        local_config: None,
    }]);
    let new = url_key("https://forge.example/team/new");
    let origin = super::repository_origin(&daemon, &repository.id).await;
    assert_eq!(origin.unwrap(), Some(new.clone()));
    let found = super::registered_by_origin(&daemon, &new).await;
    assert_eq!(found.unwrap(), Some(repository.id));
    let old = url_key("https://forge.example/team/old");
    let found = super::registered_by_origin(&daemon, &old).await;
    assert_eq!(found.unwrap(), None);
}
