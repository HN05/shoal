use super::*;

pub(super) fn registrations() -> Vec<StoredRegistration> {
    vec![
        StoredRegistration {
            repository_id: RepositoryId::from("repo".to_owned()),
            forge_repository: "https://forge.example/team/repo".to_owned(),
            runner: Some(StoredRunner {
                id: RunnerId::new(5),
                uuid: "runner-uuid".to_owned(),
                token: "runner-token".to_owned(),
            }),
        },
        StoredRegistration {
            repository_id: RepositoryId::from("other".to_owned()),
            forge_repository: "https://github.example/team/repo".to_owned(),
            runner: None,
        },
    ]
}
