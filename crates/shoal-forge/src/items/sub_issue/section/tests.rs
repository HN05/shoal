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

fn issue(number: u64) -> ItemRef {
    ItemRef::numbered(&repo(), LinkKind::Issue, number).unwrap()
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

#[test]
fn adding_an_issue_appends_its_line_after_the_last_item() {
    let body = "## Sub-issues\n\n- #12\n\n## Done\n";
    assert_eq!(
        with_issue(&repo(), body, &issue(13)).as_deref(),
        Some("## Sub-issues\n\n- #12\n- #13\n\n## Done\n")
    );
    assert_eq!(with_issue(&repo(), body, &issue(12)), None);
    assert_eq!(
        with_issue(&repo(), "## Sub-issues\n## Done", &issue(13)).as_deref(),
        Some("## Sub-issues\n\n- #13\n## Done")
    );
}

#[test]
fn a_first_item_follows_the_sections_text() {
    assert_eq!(
        with_issue(
            &repo(),
            "## Sub-issues\nTracked in order.\n\n## Done\n",
            &issue(13)
        )
        .as_deref(),
        Some("## Sub-issues\nTracked in order.\n\n- #13\n\n## Done\n")
    );
}

#[test]
fn adding_to_a_body_without_the_section_starts_one_at_its_end() {
    let mut other = repo();
    other.path = "other/lib".into();
    let issue = ItemRef::numbered(&other, LinkKind::Issue, 3).unwrap();
    assert_eq!(
        with_issue(&repo(), "Goal.\n\n", &issue).as_deref(),
        Some("Goal.\n\n## Sub-issues\n\n- https://forge.example/other/lib/issues/3\n")
    );
}

#[test]
fn removing_an_issue_drops_each_line_that_names_it() {
    let body = "Fixes #12.\n\n## Sub-issues\n\n- #12\n- #13\n- [ ] #12 twice\n";
    assert_eq!(
        without_issue(&repo(), body, &issue(12)).as_deref(),
        Some("Fixes #12.\n\n## Sub-issues\n\n- #13\n")
    );
    assert_eq!(without_issue(&repo(), "Fixes #12.", &issue(12)), None);
}

#[test]
fn an_edit_keeps_the_body_s_crlf_line_endings() {
    let body = "Goal.\r\n\r\n## Sub-issues\r\n\r\n- #12\r\n";
    assert_eq!(
        with_issue(&repo(), body, &issue(13)).as_deref(),
        Some("Goal.\r\n\r\n## Sub-issues\r\n\r\n- #12\r\n- #13\r\n")
    );
    assert_eq!(
        without_issue(&repo(), body, &issue(12)).as_deref(),
        Some("Goal.\r\n\r\n## Sub-issues\r\n\r\n")
    );
    assert_eq!(
        with_issue(&repo(), "Goal.\r\n", &issue(13)).as_deref(),
        Some("Goal.\r\n\r\n## Sub-issues\r\n\r\n- #13\r\n")
    );
}
