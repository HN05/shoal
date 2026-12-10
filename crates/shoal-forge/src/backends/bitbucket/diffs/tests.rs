use super::*;
use crate::transport::api::Accepts;

/// Shoal reaches Bitbucket Cloud only at its own host, so its request is
/// checked as built: the diff's text, through the redirect to the diff of
/// the pull request's commits.
#[test]
fn the_pull_request_s_diff_follows_its_redirect_as_text() -> anyhow::Result<()> {
    let repo = ForgeRepo::parse("https://bitbucket.org/team/repo")?;
    let request = diff_request(&repo, PullNumber::new(12));
    assert_eq!(
        request.endpoint,
        "repositories/team/repo/pullrequests/12/diff"
    );
    assert!(request.redirects);
    assert_eq!(request.accepts, Accepts::Text);
    Ok(())
}
