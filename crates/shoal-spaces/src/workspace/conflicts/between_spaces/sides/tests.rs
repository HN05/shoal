use shoal_core::test_support::{commit, git};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{hub::directory::UnfinishedBranch, repository::OriginKey};

use super::{Listed, Unfinished, with_heads};
use crate::stand_in::Fixture;

const RECORDED: &str = "https://forge.example/team/repo.git";
const RENAMED: &str = "https://forge.example/team/renamed.git";

fn listed(origin: &str, branch: &str) -> Listed {
    let branch = branch.parse().unwrap();
    Listed {
        origin: OriginKey::of(origin),
        workspace: Unfinished {
            id: SpaceId::generate(),
            number: 7.into(),
            name: "elsewhere".parse().unwrap(),
            branch: UnfinishedBranch {
                branch,
                stack: Vec::new(),
                pr: None,
                started_at: crate::time::UnixTime::from_seconds(1),
            },
        },
    }
}

#[tokio::test]
async fn another_machine_s_branch_pairs_by_the_origin_the_clone_s_record_holds() {
    let fixture = Fixture::new().await;
    let repository = fixture.repository("repo").await;
    let path = &repository.path;
    git(path, &["remote", "add", "origin", RECORDED]);
    fixture.read_origins().await.unwrap();
    git(path, &["remote", "set-url", "origin", RENAMED]);
    let default = git(path, &["branch", "--show-current"]);
    let default = format!("refs/remotes/origin/{}", default.trim());
    git(path, &["update-ref", &default, "HEAD"]);
    git(
        path,
        &["symbolic-ref", "refs/remotes/origin/HEAD", &default],
    );
    git(path, &["checkout", "-q", "-b", "feature"]);
    std::fs::write(path.join("feature"), "feature\n").unwrap();
    commit(path, "feature");
    git(path, &["update-ref", "refs/remotes/origin/feature", "HEAD"]);
    git(path, &["checkout", "-q", "-"]);
    let repository = fixture.find_repository(&repository.id).await.unwrap();
    let elsewhere = [listed(RECORDED, "feature"), listed(RENAMED, "feature")];
    let sides = with_heads(&repository, path, Vec::new(), &elsewhere)
        .await
        .unwrap();
    let paired: Vec<_> = sides.iter().map(|side| &side.workspace.id).collect();
    assert_eq!(paired, [&elsewhere[0].workspace.id]);
}
