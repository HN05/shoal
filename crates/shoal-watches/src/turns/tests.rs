use super::*;
use crate::stand_in::path;

#[test]
fn a_path_follows_turns_where_they_decide_what_it_reaches_or_shows() {
    for text in [
        "s:idle",
        "s:-working",
        "s3/s:done,ready",
        "s[!waiting]",
        "s[state=\"working\"]/name",
        "s/state",
        "s3/state",
        "s3/sessions",
        "s:done/diff",
    ] {
        assert!(follows(&path(text)), "{text}");
    }
    for text in [
        "s",
        "s3",
        "s:done",
        "s[blocked]",
        "s3/progress",
        "s3/blockers",
        "s3/pr",
        "s3/t:waiting",
        "m:offline",
        "m/state",
        "pr/state",
        "pr3/diff",
    ] {
        assert!(!follows(&path(text)), "{text}");
    }
}

#[test]
fn a_space_saves_no_watch_that_its_own_alerts_would_wake() {
    for text in [
        "m1/memory/free",
        "m/agents",
        "m[agents>3]",
        "m1/usage",
        "m1/queue",
        "s/usage",
        "s:idle/pr",
        "s3/s:working/t",
    ] {
        assert!(refusal(&path(text), false).is_some(), "{text}");
    }
    for text in [
        "s:idle",
        "s/state",
        "m[memory/free<10GiB]",
        "m1/paused",
        "s:-done/pr",
        "s3",
        "s3/progress",
        "ci12/usage",
        "s3/ports/web/number",
        "m/leases",
    ] {
        assert_eq!(refusal(&path(text), false), None, "{text}");
    }
}

#[test]
fn a_space_watches_what_it_reaches_but_not_itself() {
    for text in [
        "s3",
        "s3/progress",
        "s3/log",
        "s3/ports/web",
        "s3:working",
        "s3[done]",
    ] {
        assert!(refusal(&path(text), true).is_some(), "{text}");
    }
    for text in ["s3/pr", "s3/s", "s3/t2", "s3:-done/pr"] {
        assert_eq!(refusal(&path(text), true), None, "{text}");
    }
}
