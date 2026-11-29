//! What `shoal repo` prints: registered repositories, here and on other
//! machines, a local config, and what a sync, move or removal did.
use anyhow::Result;
use serde_json::json;

use crate::cli::leaf::tests::decoded;
use crate::client::output::repositories::{ListedRepository, LocalConfig, RemovedRepository};
use shoal_protocol::model::{MovedRepository, Repository, SyncedRepository};

pub(in crate::cli::leaf::tests) fn repositories() -> Result<Vec<Repository>> {
    decoded(vec![
        json!({
            "contribution": true,
            "id": "8399cf16-eaf4-4b70-8fa5-d29d48557f96",
            "last_used": 3,
            "name": "fix-login",
            "path": "/home/user/src/repo-0/path",
            "shared_url": "https://git.example.com/owner/repo/pulls/14",
            "source": "source 0",
            "workspaces_dir": "/home/user/src/repo-0/workspaces_dir",
        }),
        json!({
            "id": "8399cf16-eaf4-4b70-8fa5-d29d48557f97",
            "last_used": 4,
            "name": "laptop",
            "path": "/home/user/src/repo-1/path",
            "source": "source 1",
            "workspaces_dir": "/home/user/src/repo-1/workspaces_dir",
        }),
    ])
}

pub(in crate::cli::leaf::tests) fn local_configs() -> Result<Vec<LocalConfig>> {
    decoded(vec![
        json!({"path": "/home/user/src/repo-0/path", "toml": "toml 0"}),
    ])
}

pub(in crate::cli::leaf::tests) fn listed() -> Result<Vec<Vec<ListedRepository>>> {
    decoded(vec![json!([
        {
            "contribution": true,
            "id": "8399cf16-eaf4-4b70-8fa5-d29d48557f96",
            "last_used": 3,
            "name": "fix-login",
            "path": "/home/user/src/repo-0/path",
            "shared_url": "https://git.example.com/owner/repo/pulls/14",
            "source": "source 0",
            "workspaces_dir": "/home/user/src/repo-0/workspaces_dir",
        },
        {
            "id": "8399cf16-eaf4-4b70-8fa5-d29d48557f97",
            "machine": "laptop",
            "machine_id": "8399cf16-eaf4-4b70-8fa5-d29d48557f97",
            "name": "laptop",
        },
        {
            "id": "8399cf16-eaf4-4b70-8fa5-d29d48557f98",
            "last_used": 5,
            "name": "Plan",
            "path": "/home/user/src/repo-2/path",
            "source": "source 2",
            "workspaces_dir": "/home/user/src/repo-2/workspaces_dir",
        },
        {
            "id": "8399cf16-eaf4-4b70-8fa5-d29d48557f99",
            "machine": "fix-login",
            "machine_id": "8399cf16-eaf4-4b70-8fa5-d29d48557f99",
            "name": "fix-login",
            "origin": "git.example.com/owner/repo",
            "shared": true,
            "url": "https://git.example.com/owner/repo/pulls/17",
        },
    ])])
}

pub(in crate::cli::leaf::tests) fn moved() -> Result<Vec<Vec<MovedRepository>>> {
    decoded(vec![json!([
        {
            "from": "from 0",
            "repository": {
                "contribution": true,
                "id": "8399cf16-eaf4-4b70-8fa5-d29d48557f96",
                "last_used": 3,
                "name": "fix-login",
                "path": "/home/user/src/repo-0/path",
                "shared_url": "https://git.example.com/owner/repo/pulls/14",
                "source": "source 0",
                "workspaces_dir": "/home/user/src/repo-0/workspaces_dir",
            },
            "workspace_paths": ["workspace_paths 0"],
        },
        {
            "from": "from 1",
            "repository": {
                "id": "8399cf16-eaf4-4b70-8fa5-d29d48557f97",
                "last_used": 4,
                "name": "laptop",
                "path": "/home/user/src/repo-1/path",
                "source": "source 1",
                "workspaces_dir": "/home/user/src/repo-1/workspaces_dir",
            },
        },
    ])])
}

pub(in crate::cli::leaf::tests) fn removed() -> Result<Vec<Vec<RemovedRepository>>> {
    decoded(vec![json!([
        {
            "machine": "fix-login",
            "path": "/home/user/src/repo-0/path",
            "removed": true,
            "repository_id": "8399cf16-eaf4-4b70-8fa5-d29d48557f96",
            "workspace_paths": ["workspace_paths 0"],
            "workspaces_removed": 3,
        },
        {
            "path": "/home/user/src/repo-1/path",
            "removed": false,
            "repository_id": "8399cf16-eaf4-4b70-8fa5-d29d48557f97",
            "workspaces_removed": 4,
        },
    ])])
}

pub(in crate::cli::leaf::tests) fn synced() -> Result<Vec<SyncedRepository>> {
    decoded(vec![
        json!({
            "default_branch": {
                "branch": "fix-login",
                "commit": "4083579493ce993013b9bfcee66789b25d020efb",
                "previous_commit": "previous_commit 0",
                "repository_id": "8399cf16-eaf4-4b70-8fa5-d29d48557f96",
                "skipped": "skipped 0",
                "updated": true,
            },
            "remote": "remote 0",
            "repository_id": "8399cf16-eaf4-4b70-8fa5-d29d48557f96",
        }),
        json!({
            "default_branch": {
                "branch": "main",
                "commit": "d023b987c29aee113b7b41b57045b1afe248c43f",
                "previous_commit": "previous_commit 1",
                "repository_id": "8399cf16-eaf4-4b70-8fa5-d29d48557f97",
                "updated": false,
            },
            "remote": "remote 1",
            "repository_id": "8399cf16-eaf4-4b70-8fa5-d29d48557f97",
        }),
    ])
}
