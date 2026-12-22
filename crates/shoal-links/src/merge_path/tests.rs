use shoal_forge_types::items::reference::ItemRef;
use shoal_protocol::model::MergePath;

use super::*;

fn pull(number: u64) -> ItemRef {
    format!("https://forge.example/team/app/pulls/{number}")
        .parse()
        .unwrap()
}

#[test]
fn one_open_pr_merges_on_the_forge() {
    let path = choose(true, "fix", vec![pull(12)]).unwrap();
    assert_eq!(path, MergePath::Pr { pr: pull(12) });
    let path = choose(false, "talk", vec![pull(12)]).unwrap();
    assert_eq!(path, MergePath::Pr { pr: pull(12) });
}

#[test]
fn a_workspace_without_an_open_pr_merges_locally() {
    assert_eq!(choose(true, "fix", Vec::new()).unwrap(), MergePath::Local);
}

#[test]
fn a_chat_without_an_open_pr_is_refused() {
    let refused = choose(false, "talk", Vec::new()).unwrap_err().to_string();
    assert!(refused.contains("no open PR"), "{refused}");
}

#[test]
fn several_open_prs_are_refused_naming_each() {
    let refused = choose(true, "fix", vec![pull(12), pull(14)])
        .unwrap_err()
        .to_string();
    assert!(refused.contains("/pulls/12"), "{refused}");
    assert!(refused.contains("/pulls/14"), "{refused}");
}

struct Fixture {
    fixture: crate::stand_in::fixture::Fixture,
    _server: shoal_forge::test_support::Server,
    selector: SpaceSelector,
    host: String,
}

impl Fixture {
    async fn new(state: &'static str) -> Self {
        let server = shoal_forge::test_support::Server::start(move |_| {
            let pull = serde_json::json!({
                "number": 1, "title": "Fix", "state": state, "merged": false,
                "draft": false,
                "head": {"ref": "topic", "sha": "c0ffee", "repo": {"full_name": "team/repo"}},
                "base": {"ref": "main"}, "labels": [],
            });
            (200, Vec::new(), pull.to_string().into())
        });
        let host = server.host.clone();
        let config = format!(
            "[machine.forges.\"{host}\"]\ntype = \"forgejo\"\n\
             user_token = \"user\"\nagent_token = \"agent\"\n"
        );
        let mut fixture = crate::stand_in::fixture::Fixture::new(&config).await;
        let origin = format!("http://{host}/team/repo");
        fixture.origin(&origin);
        fixture.fetched_default("HEAD");
        let id = fixture.workspace("workspace", "topic").await.id;
        let (recorded, url) = (id.clone(), format!("{origin}/pulls/1"));
        let link = move |tx: &shoal_store::Write<'_>| {
            crate::pr::record::put_json(tx, &recorded, serde_json::json!({"urls": [url]}))
        };
        fixture.store.write(link).await.unwrap();
        Self {
            fixture,
            _server: server,
            selector: SpaceSelector::id(&id),
            host,
        }
    }

    async fn path(&self) -> Result<MergePath> {
        (self.fixture.links)
            .merge_path(&self.fixture.daemon, &self.selector)
            .await
    }
}

#[tokio::test]
async fn an_open_linked_pr_takes_the_merge() {
    let f = Fixture::new("open").await;
    let Ok(MergePath::Pr { pr }) = f.path().await else {
        panic!("the open PR does not take the merge");
    };
    let linked = format!("http://{}/team/repo/pulls/1", f.host);
    assert_eq!(pr.to_string(), linked);
}

#[tokio::test]
async fn a_closed_linked_pr_leaves_the_workspace_to_merge_locally() {
    let f = Fixture::new("closed").await;
    assert_eq!(f.path().await.unwrap(), MergePath::Local);
}

#[tokio::test]
async fn a_queue_repository_refuses_a_local_merge() {
    let f = Fixture::new("closed").await;
    let checkout = &f.fixture.checkout;
    let queue = "[merge]\nmethod = 'squash'\n[merge.queue]\nenabled = true\nchecks = ['ci']\n";
    std::fs::write(checkout.join(".shoal.toml"), queue).unwrap();
    shoal_core::test_support::commit(checkout, ".shoal.toml");
    f.fixture.fetched_default("HEAD");
    let refused = f.path().await.unwrap_err().to_string();
    assert!(refused.contains("merge queue"), "{refused}");
}

#[tokio::test]
async fn a_linked_pr_of_another_repository_than_origin_is_refused() {
    let f = Fixture::new("closed").await;
    let other = format!("http://{}/team/other", f.host);
    let checkout = &f.fixture.checkout;
    shoal_core::test_support::git(checkout, &["remote", "set-url", "origin", &other]);
    let refused = f.path().await.unwrap_err().to_string();
    assert!(refused.contains("different repository"), "{refused}");
}
