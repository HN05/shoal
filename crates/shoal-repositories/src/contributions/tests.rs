use shoal_core::test_support::{git, repository};
use shoal_protocol::{alerts::AlertKind, model::Repository};

use super::Grace;
use crate::stand_in::{self, Fixture};

/// A grace period a pass claimed, and one it has yet to.
pub(super) fn graces() -> Vec<Grace> {
    let cleanup_at = shoal_protocol::time::UnixTime::from_seconds(60);
    vec![
        Grace {
            repository: "repo".into(),
            cleanup_at,
            claimed: true,
        },
        Grace {
            repository: "other".into(),
            cleanup_at,
            claimed: false,
        },
    ]
}

/// A fixture whose contributions go as soon as nothing keeps them.
async fn fixture() -> Fixture {
    let fixture = Fixture::supplying(stand_in::unused).await;
    fixture.configure("[cleanup]\ngrace_minutes = 0\n");
    fixture
}

/// A clone registered in place and then marked as a contribution. Its
/// path is canonical, as a clone's under `root_dir` is.
async fn contribution(fixture: &Fixture) -> Repository {
    let root = fixture.root.path();
    let upstream = repository(root, "upstream");
    let clone = root.join("repo");
    let (upstream, clone) = (upstream.to_str().unwrap(), clone.to_str().unwrap());
    git(root, &["clone", "-q", upstream, clone]);
    let repo = fixture
        .register(std::fs::canonicalize(clone).unwrap().display())
        .await;
    let id = repo.id.clone();
    let marked = fixture.repositories.store.write(move |db| {
        let mut repository = crate::records::one(&db.state(), &id)?;
        repository.contribution = true;
        crate::records::write(db, &repository)
    });
    marked.await.unwrap();
    fixture.repositories.repository(&repo.id).await.unwrap()
}

async fn registered(fixture: &Fixture, repo: &Repository) -> bool {
    let repos = fixture.repositories.list();
    repos.iter().any(|other| other.id == repo.id)
}

async fn sweep(fixture: &Fixture) {
    let repositories = &fixture.repositories;
    repositories
        .sweep_contributions(&*fixture.daemon)
        .await
        .unwrap();
}

#[tokio::test]
async fn a_contribution_waits_out_the_grace_period() {
    let fixture = fixture().await;
    let repo = contribution(&fixture).await;
    let local = "[cleanup]\ngrace_minutes = 10\n";
    fixture.write_local_config(&repo.id, local).await;
    sweep(&fixture).await;
    assert!(registered(&fixture, &repo).await);
    let id = repo.id.clone();
    let over = fixture.repositories.store.write(move |tx| {
        let key = shoal_store::Key::new(id.as_str());
        let grace = tx.state().get::<super::GraceKind>(&key).cloned();
        let ended = super::Grace {
            cleanup_at: shoal_protocol::time::UnixTime::from_seconds(0),
            ..grace.expect("the sweep started the grace period")
        };
        tx.put(&super::GraceWriter::new(), ended);
        Ok(())
    });
    over.await.unwrap();
    sweep(&fixture).await;
    assert!(!registered(&fixture, &repo).await);
}

#[tokio::test]
async fn a_removed_contribution_names_the_fork_it_leaves() {
    let fixture = fixture().await;
    let repo = contribution(&fixture).await;
    let fork = repository(fixture.root.path(), "fork");
    let fork = fork.to_str().unwrap();
    git(&repo.path, &["remote", "add", "fork", fork]);
    sweep(&fixture).await;
    assert!(!registered(&fixture, &repo).await);
    let notifications = fixture.repositories.notifications.list(false, 10).await;
    let notifications = notifications.unwrap();
    let removed = (notifications.iter())
        .find(|notification| notification.kind == AlertKind::RepositoryRemoved)
        .unwrap();
    assert!(removed.message.contains(fork), "{}", removed.message);
}

#[tokio::test]
async fn a_restarted_daemon_keeps_contributions_while_their_holds_resume() {
    let fixture = fixture().await;
    let repo = contribution(&fixture).await;
    let started = tokio::time::Instant::now();
    let holds = fixture.repositories.contribution_holds();
    holds.await_resumes(started + std::time::Duration::from_secs(3600));
    sweep(&fixture).await;
    assert!(registered(&fixture, &repo).await);
    holds.await_resumes(started);
    sweep(&fixture).await;
    assert!(!registered(&fixture, &repo).await);
}

/// Cleanup's removal of `repo` recorded, as a daemon that stopped right
/// after cleanup began it leaves it.
async fn removal_begun(fixture: &Fixture, repo: &Repository) {
    let repositories = &fixture.repositories;
    let registry = repositories.claims.registry().await.unwrap();
    let begun = repositories.begin_contribution_removal(repo, &registry);
    assert!(begun.await.unwrap());
}

#[tokio::test]
async fn work_added_while_cleanup_s_removal_waits_keeps_the_contribution() {
    let fixture = fixture().await;
    let repo = contribution(&fixture).await;
    removal_begun(&fixture, &repo).await;
    std::fs::write(repo.path.join("draft.txt"), "unsaved work\n").unwrap();

    fixture.repositories.resume_removals(&*fixture.daemon).await;
    assert!(registered(&fixture, &repo).await);
    assert!(repo.path.join("draft.txt").exists());
    // The removal is withdrawn, so the contribution takes new work again.
    fixture
        .repositories
        .ensure_available(&repo.id)
        .await
        .unwrap();
}

#[tokio::test]
async fn cleanup_s_removal_finishes_when_the_daemon_resumes_it() {
    let fixture = fixture().await;
    let repo = contribution(&fixture).await;
    removal_begun(&fixture, &repo).await;

    fixture.repositories.resume_removals(&*fixture.daemon).await;
    assert!(!registered(&fixture, &repo).await);
}
