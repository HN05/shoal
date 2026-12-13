use super::*;
use serde_json::json;

#[test]
fn a_separate_pr_list_checks_its_own_comment_count() -> Result<()> {
    let repo = ForgeRepo::parse("https://bitbucket.org/team/repo")?;
    let [issue, pull] = shared_numbers(7);
    let mut row = json!({"id":7,"title":"Fix","state":"MERGED","comment_count":0,
        "source":{"branch":{"name":"topic"}},"destination":{"branch":{"name":"main"}}});
    let merged = Snapshot::pull(&repo, &repo.kind().current(&repo, ItemKind::Pr, 7, &row)?);
    let items = [(issue, None), (pull, merged.state())];
    let mut followed = Followed::new(&repo, items.into_iter());
    let path = repo.kind().scan_list(ItemKind::Pr);
    let mut scan = Scan {
        unseen: followed.lists.remove(path).unwrap(),
        ..Default::default()
    };
    row["comment_count"] = json!(1);
    scan.record(&repo, &[row], 1, false)?;
    assert!(scan.differs(pull, &merged));
    assert!(!scan.differs(issue, &Snapshot::default()));
    Ok(())
}

#[test]
fn a_label_rename_on_a_merged_pr_invalidates_its_snapshot() -> Result<()> {
    let repo = ForgeRepo::parse("https://forge.example/team/repo")?;
    let [_, pull] = shared_numbers(7);
    let mut row = json!({"number":7,"title":"Fix","state":"closed","merged":true,
        "labels":[{"name":"bug"},{"name":"review"}], "milestone":{"title":"Next"},
        "head":{"ref":"topic","sha":"abc"},"base":{"ref":"main","sha":"base"}});
    let seen = Snapshot::pull(&repo, &repo.kind().current(&repo, ItemKind::Pr, 7, &row)?);
    let differs = |row| -> Result<bool> {
        let mut scan = Scan {
            unseen: HashSet::from([pull]),
            ..Default::default()
        };
        scan.record(&repo, &[row], 1, false)?;
        Ok(scan.differs(pull, &seen))
    };
    row["head"] = Value::Null;
    row["base"] = Value::Null;
    row["pull_request"] = json!({"merged":true});
    row["labels"] = json!([{"name":"review"},{"name":"bug"}]);
    assert!(!differs(row.clone())?, "{row}");
    row["labels"][0]["name"] = json!("ready");
    assert!(differs(row.clone())?, "{row}");
    Ok(())
}
