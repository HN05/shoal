use super::*;

fn repository(id: &str) -> Repository {
    Repository {
        id: id.into(),
        number: 1.into(),
        path: format!("/work/{id}/.checkout").into(),
        source: format!("https://forge.example/{id}"),
        last_used: 0,
        name: None,
        workspaces_dir: format!("/work/{id}").into(),
        contribution: false,
        shared_url: None,
        origin: None,
    }
}

fn ids(found: &WorktreeRepository) -> Vec<&str> {
    match found {
        WorktreeRepository::Owner(id) => vec![id.as_str()],
        WorktreeRepository::Candidates(candidates) => candidates
            .iter()
            .map(|repository| repository.id.as_str())
            .collect(),
    }
}

#[test]
fn the_checkout_sharing_the_git_directory_owns_the_worktree() {
    let repositories = [repository("a"), repository("b")];
    let checkouts = [None, Some(PathBuf::from("/work/b/.checkout/.git"))];
    let common = Path::new("/work/b/.checkout/.git");
    let found = owner(common, &repositories, &checkouts);
    assert_eq!(found.as_ref().map(RepositoryId::as_str), Some("b"));
    assert_eq!(
        owner(Path::new("/elsewhere/.git"), &repositories, &checkouts),
        None
    );
}

#[test]
fn the_only_repository_sharing_the_origin_owns_the_worktree() {
    let repositories = vec![repository("a"), repository("b")];
    let origins = [Some("forge/a".into()), Some("forge/b".into())];
    let found = sharing_origin(Some("forge/b"), repositories, &origins);
    assert!(matches!(found, WorktreeRepository::Owner(_)));
    assert_eq!(ids(&found), ["b"]);
}

#[test]
fn several_repositories_sharing_the_origin_are_the_candidates() {
    let repositories = vec![repository("a"), repository("b"), repository("c")];
    let origins = [Some("forge/x".into()), None, Some("forge/x".into())];
    let found = sharing_origin(Some("forge/x"), repositories, &origins);
    assert!(matches!(found, WorktreeRepository::Candidates(_)));
    assert_eq!(ids(&found), ["a", "c"]);
}

#[test]
fn without_a_shared_origin_every_repository_is_a_candidate() {
    let repositories = vec![repository("a"), repository("b")];
    let origins = [Some("forge/a".into()), Some("forge/b".into())];
    let unshared = sharing_origin(Some("forge/z"), repositories.clone(), &origins);
    assert_eq!(ids(&unshared), ["a", "b"]);
    let without_remote = sharing_origin(None, repositories, &[]);
    assert_eq!(ids(&without_remote), ["a", "b"]);
}
