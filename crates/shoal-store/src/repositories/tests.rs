use std::path::PathBuf;

use anyhow::Result;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::repository_ids::RepositoryNumber;
use shoal_protocol::test_support;

use super::*;
use crate::test_support::{seeds, write};

/// Repositories that take every part of the record's shape, as the
/// migration sample's rows become: numbered in the order they were
/// registered, each standing where its operation left it.
pub(super) fn repositories() -> Vec<StoredRepository> {
    let mut app = test_support::repository("app", "/checkouts/app".as_ref());
    app.source = "https://forge.example/team/app".into();
    app.last_used = 3;
    app.name = Some("app".into());
    app.workspaces_dir = "/root/app".into();
    app.shared_url = Some("https://forge.example/team/app".into());
    let mut tool = test_support::repository("tool", "/checkouts/tool".as_ref());
    tool.number = RepositoryNumber::new(2);
    tool.last_used = 1;
    tool.workspaces_dir = "/root/tool".into();
    tool.contribution = true;
    let mut gone = test_support::repository("gone", "/checkouts/gone".as_ref());
    gone.number = RepositoryNumber::new(3);
    vec![
        StoredRepository::registered(&app),
        StoredRepository::registered(&tool).standing(RepositoryState::Moving),
        StoredRepository::registered(&gone).standing(RepositoryState::Removing),
    ]
}

crate::stored_record! {
    /// What the repositories table, which no build reads since its rows
    /// moved into records, keeps beside its columns.
    TableRecord(TableRow) in repositories.record;
    samples = table_rows();
}

/// What a repository's row kept beside the columns a constraint names.
#[derive(Serialize, Deserialize, JsonSchema)]
struct TableRow {
    source: String,
    last_used: i64,
    workspaces_dir: PathBuf,
    shared_url: Option<String>,
}

fn table_rows() -> Vec<TableRow> {
    vec![
        TableRow {
            source: "https://forge.example/team/app".into(),
            last_used: 3,
            workspaces_dir: "/root/app".into(),
            shared_url: Some("https://forge.example/team/app".into()),
        },
        TableRow {
            source: "/checkouts/tool".into(),
            last_used: 1,
            workspaces_dir: "/root/tool".into(),
            shared_url: None,
        },
    ]
}

/// The repository `r<number>`, whose checkout is `path`, used `last_used`
/// times.
fn numbered(number: u32, path: &str, last_used: i64) -> Repository {
    let mut repository = test_support::repository(&format!("r{number}"), path.as_ref());
    repository.last_used = last_used;
    repository
}

#[test]
fn repositories_list_the_most_recently_used_first() -> Result<()> {
    let mut db = crate::test_support::migrated()?;
    let tx = write(&mut db)?;
    for (number, last_used) in [(1, 2), (2, 9), (3, 5)] {
        let path = format!("/checkouts/r{number}");
        seeds::repository(&tx, &numbered(number, &path, last_used))?;
    }
    let listed: Vec<_> = (super::repositories(&tx.state()).into_iter())
        .map(|repository| repository.id.to_string())
        .collect();
    assert_eq!(listed, ["r2", "r3", "r1"]);
    Ok(())
}

#[test]
fn two_repositories_of_one_checkout_are_refused() -> Result<()> {
    let mut db = crate::test_support::migrated()?;
    let tx = write(&mut db)?;
    for number in [1, 2] {
        seeds::repository(&tx, &numbered(number, "/checkouts/same", 0))?;
    }
    let refused = format!("{:#}", tx.commit().unwrap_err());
    assert!(refused.contains("by_path"), "{refused}");
    Ok(())
}

#[test]
fn only_pre_split_shared_registrations_need_their_settings_moved() -> Result<()> {
    let current = repositories();
    assert!(!current[0].needs_config_split());
    assert!(!current[1].needs_config_split());
    let mut old = serde_json::to_value(&current[0])?;
    old.as_object_mut().unwrap().remove("separate_settings");
    let old: StoredRepository = serde_json::from_value(old)?;
    assert!(old.needs_config_split());
    let updated = old.updated(&Repository::from(&old));
    assert!(updated.needs_config_split());
    assert!(!updated.with_separate_settings().needs_config_split());
    Ok(())
}
