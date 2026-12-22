use crate::config::repo::parse;

const SQUASH: &str = "[merge]\nmethod = 'squash'\n";

#[test]
fn turning_the_queue_on_needs_the_checks_a_batch_waits_for() {
    let error = parse(&format!("{SQUASH}[merge.queue]\nenabled = true")).unwrap_err();
    assert!(
        format!("{error:#}").contains("needs merge.queue.checks"),
        "{error:#}"
    );
    assert!(
        parse(&format!(
            "{SQUASH}[merge.queue]\nenabled = true\nchecks = []"
        ))
        .is_err()
    );
    let config = parse(&format!(
        "{SQUASH}[merge.queue]\nenabled = true\nchecks = ['ci / test (push)']"
    ))
    .unwrap();
    assert_eq!(
        config.merge.queue.checks.as_deref(),
        Some(&["ci / test (push)".to_owned()][..])
    );
    assert!(parse("[merge.queue]\nchecks = ['ci / test (push)']").is_ok());
}

#[test]
fn queue_options_reject_empty_names_and_batch_sizes_out_of_range() {
    for text in [
        "[merge.queue]\nlabel = ' '",
        "[merge.queue]\nbatch_size = 0",
        "[merge.queue]\nbatch_size = 101",
        "[merge.queue]\nchecks = ['']",
    ] {
        assert!(parse(text).is_err(), "{text}");
    }
    assert!(parse("[merge.queue]\nlabel = 'queue'\nbatch_size = 1").is_ok());
}

#[test]
fn turning_the_queue_on_needs_a_method_that_replays_each_pr() {
    let queue = "[merge.queue]\nenabled = true\nchecks = ['ci / test (push)']";
    for method in ["", "[merge]\nmethod = 'merge'\n"] {
        let error = parse(&format!("{method}{queue}")).unwrap_err();
        assert!(
            format!("{error:#}").contains("needs merge.method"),
            "{error:#}"
        );
    }
    assert!(parse(&format!("[merge]\nmethod = 'rebase'\n{queue}")).is_ok());
}
