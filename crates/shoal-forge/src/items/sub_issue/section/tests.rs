use super::*;
use shoal_forge_types::backends::ForgeKind;

fn repo() -> ForgeRepo {
    ForgeRepo::on(
        ForgeKind::Forgejo,
        "forge.example".into(),
        "team/app",
        "https",
    )
    .unwrap()
}

fn urls(issues: &[ItemRef]) -> Vec<&str> {
    issues.iter().map(ItemRef::url).collect()
}

#[test]
fn the_section_lists_each_named_issue_once_until_the_next_heading() {
    let body = "Intro mentions #1.\n\n## Sub-issues\n\n- #12 Parser\n- [ ] other/lib#3\n\
        * [x] https://forge.example/team/app/issues/14\n- #12 again\n- a note\n- #15:\n\n\
        ### Detail\n\n- #16\n\n## Done\n\n- #17\n";
    assert_eq!(
        urls(&listed(&repo(), body)),
        [
            "https://forge.example/team/app/issues/12",
            "https://forge.example/other/lib/issues/3",
            "https://forge.example/team/app/issues/14",
            "https://forge.example/team/app/issues/15",
            "https://forge.example/team/app/issues/16",
        ]
    );
}

#[test]
fn the_section_reads_plus_and_numbered_list_items() {
    let body = "## Sub-issues\n\n+ #12\n1. #13\n2) #14\n1234567890. #15\n3.#16\n";
    assert_eq!(
        urls(&listed(&repo(), body)),
        [
            "https://forge.example/team/app/issues/12",
            "https://forge.example/team/app/issues/13",
            "https://forge.example/team/app/issues/14",
        ]
    );
}

#[test]
fn a_body_without_the_section_lists_nothing() {
    assert!(listed(&repo(), "Sub-issues: #12\n\n## Plan\n- #13").is_empty());
    assert!(listed(&repo(), "##Sub-issues\n- #13").is_empty());
}

#[test]
fn a_gitlab_issue_names_a_project_in_a_group() {
    let repo = ForgeRepo::on(
        ForgeKind::GitLab,
        "gitlab.example".into(),
        "group/app",
        "https",
    );
    let listed = listed(&repo.unwrap(), "# Sub-issues\n- group/sub/lib#4");
    assert_eq!(listed[0].repository().path, "group/sub/lib");
}
