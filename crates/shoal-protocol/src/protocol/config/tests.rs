use std::path::Path;

use super::*;
use crate::test_support::chat;
use shoal_ids::space_ids::SpaceId;

fn sent(target: ConfigTarget) -> serde_json::Value {
    serde_json::to_value(target).unwrap()
}

#[test]
fn a_space_has_its_own_config_and_the_user_that_of_the_repository_they_act_in() {
    let mut space = chat("talk", Some("repo"), "chat", Path::new("/repo"));
    let repository = sent(ConfigTarget::Repository(crate::repository::Selector::from(
        space.repository_id().unwrap().clone(),
    )));
    let own = ConfigTarget::Space(crate::space_names::SpaceSelector::id(&space.id));
    assert_eq!(sent(ConfigTarget::space(&space)), sent(own));
    assert_eq!(sent(ConfigTarget::repository_of(&space)), repository);

    space.id = SpaceId::root();
    assert_eq!(sent(ConfigTarget::space(&space)), repository);

    space.repository = None;
    assert_eq!(
        sent(ConfigTarget::space(&space)),
        sent(ConfigTarget::Global)
    );
}
