use serde_json::json;

use super::*;

/// Shoal reaches Bitbucket Cloud only at its own host, so its search is
/// checked as built.
#[test]
fn bitbucket_searches_the_issues_whose_content_names_the_child() -> Result<()> {
    let repo = ForgeRepo::parse("https://bitbucket.org/team/app")?;
    assert_eq!(
        naming(&repo, IssueNumber::new(12)),
        "repositories/team/app/issues?q=content.raw%20~%20%22%2312%22"
    );
    let found = numbered(&repo, &json!({"id": 3, "title": "Epic"}));
    assert_eq!(
        found.as_ref().map(ItemRef::url),
        Some("https://bitbucket.org/team/app/issues/3")
    );
    Ok(())
}
