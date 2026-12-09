use super::*;

pub(super) fn passed() -> Vec<PassedJob> {
    vec![PassedJob {
        repository_id: RepositoryId::from("repo".to_owned()),
        handle: "https://forge.example/team/repo/actions/runs/7/jobs/12".to_owned(),
    }]
}
