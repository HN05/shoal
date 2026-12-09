use super::*;

fn forgejo() -> ForgeRepo {
    ForgeRepo::on(
        ForgeKind::Forgejo,
        "forge.example".into(),
        "team/repo",
        "https",
    )
    .unwrap()
}

fn issue(url: &str) -> ItemRef {
    ItemRef::parse_kind(LinkKind::Issue, url).unwrap()
}

const BOTH: &[LinkKind] = &[LinkKind::Issue, LinkKind::Pr];

#[test]
fn a_blocker_is_refused_by_why_the_forge_cannot_record_it() {
    let repo = forgejo();
    let refusal = |kinds, blocker: &ItemRef| recordable(&repo, kinds, blocker).unwrap().err();
    let local = issue("https://forge.example/other/repo/issues/3");
    assert_eq!(refusal(&[], &local), Some(Unrecordable::Forge));
    let elsewhere = issue("https://codeberg.org/team/repo/issues/3");
    assert_eq!(refusal(BOTH, &elsewhere), Some(Unrecordable::OtherForge));
    let pull = ItemRef::parse_kind(LinkKind::Pr, "https://forge.example/team/repo/pulls/5");
    assert_eq!(
        refusal(&[LinkKind::Issue], &pull.unwrap()),
        Some(Unrecordable::Kind(LinkKind::Pr))
    );
    let run = "https://forge.example/team/repo/actions/runs/9";
    let run = ItemRef::parse_kind(LinkKind::Ci, run).unwrap();
    assert_eq!(refusal(BOTH, &run), Some(Unrecordable::Kind(LinkKind::Ci)));
}

#[test]
fn a_recordable_blocker_takes_the_forge_of_the_issues_repository() {
    let repo = forgejo();
    let blocker = issue("https://FORGE.example/other/repo/issues/3");
    let named = recordable(&repo, BOTH, &blocker).unwrap().unwrap();
    assert_eq!(named.repository().kind(), ForgeKind::Forgejo);
    assert_eq!(named.repository().path, "other/repo");
    assert_eq!(named.issue().unwrap().get(), 3);
}

#[test]
fn a_listed_dependency_names_its_blocker_on_the_issues_host() {
    let listed = Listed {
        path: "Other/repo".into(),
        kind: LinkKind::Pr,
        number: 5,
        title: "Release".into(),
        open: false,
        id: Some(40),
    };
    let dependency = listed.dependency(&forgejo()).unwrap();
    assert_eq!(dependency.blocker.kind(), LinkKind::Pr);
    assert_eq!(dependency.blocker.repository().host, "forge.example");
    assert_eq!(dependency.blocker.repository().kind(), ForgeKind::Forgejo);
    assert_eq!((dependency.open, dependency.id), (false, Some(40)));
    // Forges match repository paths in any letter case.
    let typed = ItemRef::parse_kind(LinkKind::Pr, "https://forge.example/other/repo/pulls/5");
    assert!(same_item(&dependency.blocker, &typed.unwrap()));
    let other = ItemRef::parse_kind(LinkKind::Pr, "https://forge.example/other/repo/pulls/6");
    assert!(!same_item(&dependency.blocker, &other.unwrap()));
}
