use super::*;
use shoal_forge_types::backends::ForgeKind;

#[test]
fn a_system_note_names_the_issue_that_mentions_this_one() {
    let repo = ForgeRepo::on(
        ForgeKind::GitLab,
        "gitlab.example".into(),
        "group/app",
        "https",
    );
    let repo = repo.unwrap();
    let named = |body| mentioning_issue(&repo, body).map(|issue| issue.url().to_owned());
    assert_eq!(
        named("mentioned in issue #12").as_deref(),
        Some("https://gitlab.example/group/app/-/issues/12")
    );
    assert_eq!(
        named("mentioned in group/sub/lib#3").as_deref(),
        Some("https://gitlab.example/group/sub/lib/-/issues/3")
    );
    assert_eq!(
        named("mentioned in issue lib#4").as_deref(),
        Some("https://gitlab.example/group/lib/-/issues/4")
    );
    assert_eq!(named("mentioned in merge request !5"), None);
    assert_eq!(named("changed the description"), None);
}
