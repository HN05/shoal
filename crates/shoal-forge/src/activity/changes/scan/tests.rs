use super::*;
use serde_json::json;

#[test]
fn a_separate_pr_list_checks_its_own_comment_count() -> Result<()> {
    let repo = ForgeRepo::parse("https://bitbucket.org/team/repo")?;
    let [issue, pull] = shared_numbers(7);
    let merged = Snapshot::default().with_state(Some(SnapshotState::Merged));
    let items = [(issue, None), (pull, merged.state())];
    let mut followed = Followed::new(&repo, items.into_iter());
    let path = repo.kind().scan_list(ItemKind::Pr);
    let mut scan = Scan {
        unseen: followed.lists.remove(path).unwrap(),
        ..Default::default()
    };
    scan.record(&repo, &[json!({"id":7, "comment_count":1})], 1, false)?;
    assert!(scan.differs(pull, &merged));
    assert!(!scan.differs(issue, &Snapshot::default()));
    Ok(())
}
