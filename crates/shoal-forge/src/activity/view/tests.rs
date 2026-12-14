use super::*;
use shoal_forge_types::activity::view::ItemView;

#[test]
fn failed_views_omit_details_and_round_trip() {
    let view = ItemView {
        url: "https://forge.example/o/r/issues/1".parse().unwrap(),
        kind: ItemKind::Issue,
        details: None,
        check_logs: Vec::new(),
        errors: vec!["lookup failed".into()],
    };
    let json = serde_json::to_value(&view).unwrap();
    assert_eq!(json.as_object().unwrap().len(), 3);
    assert_eq!(serde_json::from_value::<ItemView>(json).unwrap(), view);
}

async fn github_view(count: usize) -> Result<ItemView> {
    use crate::test_support::{Server, agent_on, repo_on};
    use serde_json::json;
    use shoal_forge_types::items::{link::LinkKind, reference::ItemInput};

    let server = Server::start(move |request| {
        let body = if let Some((_, page)) = request.line.split_once("/commits?per_page=100&page=") {
            let start = (page.parse::<usize>().unwrap() - 1) * 100;
            let entries: Vec<_> = (start..count)
                .take(100)
                .map(|index| {
                    json!({"sha": format!("{index:040x}"), "commit": {
                        "message": format!("Commit {index}"), "author": {"name": "Jane Doe"}
                    }})
                })
                .collect();
            json!(entries)
        } else if request.line.ends_with("/pulls/7") {
            json!({"number": 7, "title": "Fix login", "state": "closed", "merged": true,
                "base": {"ref": "main"}, "head": {"ref": "fix"}})
        } else {
            json!([])
        };
        (200, Vec::new(), body.to_string().into())
    });
    let repo = repo_on(&server, ForgeKind::GitHub, "team/repo");
    let pull = ItemRef::in_repository(&repo, LinkKind::Pr, &ItemInput::Number(7))?;
    Ok(repo
        .view(&agent_on(&server, "token"), ItemKind::Pr, &pull, false)
        .await)
}

#[tokio::test]
async fn a_merged_pr_lists_every_page_in_order_and_notes_only_a_reached_limit() -> Result<()> {
    for (count, limit) in [(249, None), (250, Some(250))] {
        let view = github_view(count).await?;
        assert!(view.errors.is_empty(), "{:?}", view.errors);
        let pr = view.details.unwrap().pr.unwrap();
        assert_eq!(pr.commit_limit, limit);
        let commits = pr.commits.unwrap();
        assert_eq!(commits.len(), count);
        for (index, commit) in commits.iter().enumerate() {
            assert_eq!(commit.subject, format!("Commit {index}"));
        }
    }
    Ok(())
}

#[test]
fn failed_commit_lookup_keeps_the_other_pr_details() {
    let pull = "https://forge.example/o/r/pulls/7".parse().unwrap();
    let read = PrRead {
        status: PrStatus::new(pull, None),
        behind: Ok(Some(3)),
        commits: Err(anyhow::anyhow!("unavailable")),
    };
    let mut pr = PrDetails::new("fix".into(), "main".into(), false);
    let mut errors = Vec::new();
    read.record(ForgeKind::Forgejo, &mut pr, &mut errors);
    assert_eq!(pr.behind, Some(3));
    assert_eq!(pr.commits, None);
    assert_eq!(errors, ["commits lookup failed: unavailable"]);
}

#[test]
fn newest_first_forges_show_the_parent_before_its_child() {
    let commit = |id: &str| PrCommit {
        id: id.into(),
        subject: String::new(),
        author: String::new(),
    };
    let parent = commit("9d0d81ee714d44171bbcf9d1c842eec2a26755a0");
    let child = commit("bdf462d73fdd5f4a936971841072b5e74b9e46a2");
    for forge in [ForgeKind::Forgejo, ForgeKind::GitLab, ForgeKind::Bitbucket] {
        let pull = "https://forge.example/o/r/pulls/7".parse().unwrap();
        let read = PrRead {
            status: PrStatus::new(pull, None),
            behind: Ok(None),
            commits: Ok(vec![child.clone(), parent.clone()]),
        };
        let mut pr = PrDetails::new("fix".into(), "main".into(), false);
        read.record(forge, &mut pr, &mut Vec::new());
        assert_eq!(
            pr.commits.unwrap(),
            [parent.clone(), child.clone()],
            "{forge}"
        );
    }
}
