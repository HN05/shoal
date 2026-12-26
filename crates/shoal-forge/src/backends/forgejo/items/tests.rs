use super::*;
use shoal_forge_types::items::list::{Matching, StateFilter};

#[test]
fn added_exclusive_labels_replace_those_of_their_scope() {
    let edit = Edit {
        add_labels: vec![
            "complexity/medium".into(),
            "area/cli".into(),
            "type/bug".into(),
        ],
        ..Edit::default()
    };
    let labels: Vec<String> = ["complexity/small", "area/daemon", "type/bug", "bug"]
        .map(str::to_owned)
        .into();
    let complexity = |name: &str| name.starts_with("complexity/");
    assert_eq!(
        replaced_labels(&edit, &labels, complexity),
        ["complexity/small"]
    );
    let small = |name: &str| name == "complexity/small";
    assert!(replaced_labels(&edit, &labels, small).is_empty());
    assert_eq!(
        replaced_labels(&edit, &labels, |_| true),
        ["complexity/small", "area/daemon"]
    );
    assert_eq!(exclusive_scope("a/b/c"), Some("a/b"));
    assert_eq!(exclusive_scope("/b"), None);
    assert_eq!(exclusive_scope("a/"), None);
    assert_eq!(exclusive_scope("bug"), None);
}

#[test]
fn searches_go_through_the_issue_list_for_either_kind() {
    let mut search = Search {
        state: StateFilter::All,
        labels: Vec::new(),
        author: None,
        text: None,
        matching: Matching::Both,
        limit: 30,
    };
    assert_eq!(
        search_endpoint(ItemKind::Issue, &search),
        "issues?type=issues&state=all"
    );
    search.labels = vec!["area/cli".into(), "bug".into()];
    search.author = Some("claude-dev".into());
    search.text = Some("watch timeout".into());
    assert_eq!(
        search_endpoint(ItemKind::Pr, &search),
        "issues?type=pulls&state=all&labels=area%2Fcli%2Cbug&created_by=claude-dev&q=watch%20timeout&sort=relevance"
    );
}

#[tokio::test]
async fn listed_pr_numbers_need_no_read_of_each_pr() {
    use crate::{
        items::list::ListRequests as _,
        test_support::{Server, agent_on, repo_on},
    };
    use shoal_forge_types::backends::ForgeKind;

    let server = Server::start(|request| {
        let listed = serde_json::json!([
            {"number": 4, "state": "open", "pull_request": {"merged": false}},
            {"number": 7, "state": "open", "pull_request": {"merged": false}},
        ]);
        match request.line.contains("/issues?") && request.line.contains("page=1") {
            true => (200, Vec::new(), listed.to_string().into_bytes()),
            false if request.line.contains("/issues?") => (200, Vec::new(), b"[]".to_vec()),
            false => (404, Vec::new(), br#"{"message": "Not Found"}"#.to_vec()),
        }
    });
    let repo = repo_on(&server, ForgeKind::Forgejo, "team/repo");
    let account = agent_on(&server, "token");

    let search = Search::labelled("merge");
    let numbers = repo.list_numbers(&account, ItemKind::Pr, &search).await;

    assert_eq!(numbers.unwrap(), [4, 7]);
    let asked: Vec<String> = (server.received().into_iter())
        .map(|request| request.line)
        .collect();
    assert!(
        asked.iter().all(|line| line.contains("/issues?")),
        "{asked:?}"
    );
}
