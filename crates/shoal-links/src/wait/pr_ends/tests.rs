use super::*;

const PR: &str = "https://forge.example/team/repo/pulls/1";

fn ended(end: PrEnd) -> PrEnded {
    PrEnded {
        id: SpaceId::from("fix"),
        name: SpaceName::from("Fix".to_owned()),
        url: PR.to_owned(),
        end,
    }
}

#[test]
fn a_prs_merge_and_close_end_it() {
    assert_eq!(
        PrEnd::of(LinkKind::Pr, UpdateKind::Merged),
        Some(PrEnd::Merged)
    );
    assert_eq!(
        PrEnd::of(LinkKind::Pr, UpdateKind::Closed),
        Some(PrEnd::Closed)
    );
}

#[test]
fn an_issues_close_and_other_pr_activity_end_no_pr() {
    assert_eq!(PrEnd::of(LinkKind::Issue, UpdateKind::Closed), None);
    assert_eq!(PrEnd::of(LinkKind::Pr, UpdateKind::Reopened), None);
}

#[test]
fn the_notice_names_the_pr_and_how_it_ended() {
    let merged = ended(PrEnd::Merged).notice();
    assert!(merged.contains("merged") && merged.contains(PR), "{merged}");
    let closed = ended(PrEnd::Closed).notice();
    assert!(
        closed.contains("unmerged") && closed.contains(PR),
        "{closed}"
    );
}
