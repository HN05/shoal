use crate::daemon::scope::Caller;
use std::sync::Arc;

use shoal_protocol::space_names::SpaceSelector;

use crate::{
    daemon::{
        Manager,
        test_support::{configure, git, manager, repository},
    },
    model::Workspace,
};

/// A workspace on `topic` whose repository's forge serves PR 1 in `state`,
/// linked to it as assigned.
struct Fixture {
    _root: tempfile::TempDir,
    _server: shoal_forge::test_support::Server,
    manager: Arc<Manager>,
    workspace: Workspace,
}

impl Fixture {
    async fn new(state: &'static str) -> Self {
        let (root, manager) = manager().await;
        let repo = repository(root.path(), "repo");
        let repo_id = (manager
            .repositories
            .register(repo.to_str().unwrap().into(), None, None))
        .await
        .unwrap()
        .id;
        let workspace = (manager.create_workspace(&repo_id, "topic".into(), None, None, None))
            .await
            .unwrap();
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
        configure(
            &manager,
            &format!(
                "[machine.forges.\"{host}\"]\ntype = \"forgejo\"\n\
                 user_token = \"user\"\nagent_token = \"agent\"\n"
            ),
        )
        .await;
        let origin = format!("http://{host}/team/repo");
        git(&repo, &["remote", "add", "origin", &origin]);
        let f = Self {
            _root: root,
            _server: server,
            manager,
            workspace,
        };
        f.link(&format!("{origin}/pulls/1")).await;
        f
    }

    /// Link the PR at `url` to the workspace as assigned.
    async fn link(&self, url: &str) {
        let (id, record) = (
            self.workspace.id.clone(),
            format!(r#"{{"urls":["{url}"]}}"#),
        );
        let link = move |tx: &shoal_store::Write<'_>| {
            shoal_links::pr::record::put_json(tx, &id, serde_json::from_str(&record)?)
        };
        self.manager.store.write(link).await.unwrap();
    }
}

#[tokio::test]
async fn an_open_linked_pr_refuses_a_local_merge() {
    let f = Fixture::new("open").await;
    let selector = SpaceSelector::id(&f.workspace.id);
    let refused = f
        .manager
        .spaces
        .preview_merge(
            &*f.manager,
            &selector,
            &crate::model::MergeOptions {
                push: Some(false),
                ..Default::default()
            },
            Caller::root(),
        )
        .await;
    let refused = refused.unwrap_err().to_string();
    assert!(refused.contains("is open"), "{refused}");
}
