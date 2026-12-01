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

#[test]
fn a_listed_dependency_names_its_blocker_on_the_issues_host() {
    let listed = Listed {
        path: "Other/repo".into(),
        kind: LinkKind::Pr,
        number: 5,
        open: false,
        id: Some(40),
    };
    let dependency = listed.dependency(&forgejo()).unwrap();
    assert_eq!(dependency.blocker.kind(), LinkKind::Pr);
    assert_eq!(dependency.blocker.repository().host, "forge.example");
    assert_eq!(dependency.blocker.repository().kind(), ForgeKind::Forgejo);
    assert_eq!((dependency.open, dependency.id), (false, Some(40)));
}
