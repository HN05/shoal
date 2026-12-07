use super::*;

pub(super) fn titles() -> Vec<StoredTitle> {
    vec![StoredTitle {
        space_id: SpaceId::from("work"),
        url: "https://forge.example/team/repo/pulls/12".to_owned(),
        title: "Fix the login".to_owned(),
    }]
}
