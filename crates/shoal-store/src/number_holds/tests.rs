use super::*;

pub(super) fn holds() -> Vec<NumberHold> {
    vec![NumberHold {
        request_id: "request-1".into(),
        repository_id: RepositoryId::from("repo"),
        number: SpaceNumber::new(7),
    }]
}
