use super::*;

fn clash(sources: &[&str]) -> SkillOrigin {
    SkillOrigin::Clash {
        sources: sources.iter().map(|source| (*source).to_owned()).collect(),
        built_in: false,
    }
}

#[test]
fn an_error_alerts_once_until_it_clears() {
    let mut problem = Problem::default();
    assert!(problem.record(Some("offline".into())));
    assert!(!problem.record(Some("offline".into())));
    assert!(problem.record(Some("denied".into())));
    assert!(!problem.record(None));
    assert!(problem.record(Some("denied".into())));
}

#[test]
fn a_clash_alerts_once_while_it_lasts() {
    let mut statuses = Statuses::default();
    let first = BTreeMap::from([("pdf".to_owned(), clash(&["a", "b"]))]);
    assert_eq!(statuses.new_clashes(&first).len(), 1);
    assert!(statuses.new_clashes(&first).is_empty());
    let grown = BTreeMap::from([("pdf".to_owned(), clash(&["a", "b", "c"]))]);
    assert_eq!(statuses.new_clashes(&grown).len(), 1);
    assert!(statuses.new_clashes(&BTreeMap::new()).is_empty());
    assert_eq!(statuses.new_clashes(&grown).len(), 1);
}

#[test]
fn the_next_fetch_is_the_earliest_due_source() {
    let mut statuses = Statuses::default();
    let now = Instant::now();
    statuses.source("dir");
    statuses.source("late").next_fetch = Some(now + std::time::Duration::from_secs(60));
    statuses.source("soon").next_fetch = Some(now);
    assert_eq!(statuses.next_fetch(), Some(now));
    assert!(statuses.sources["soon"].due(now));
    assert!(!statuses.sources["late"].due(now));
}

#[test]
fn a_source_that_stops_being_fetched_leaves_no_deadline() {
    let mut statuses = Statuses::default();
    let status = statuses.source("team");
    status.next_fetch = Some(Instant::now());
    status.fetch.record(Some("offline".into()));
    statuses.source("team").forget_fetch();
    assert_eq!(statuses.next_fetch(), None);
    assert_eq!(statuses.sources["team"].error(), None);
}
