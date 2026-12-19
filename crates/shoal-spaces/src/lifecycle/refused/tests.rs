use super::*;
use anyhow::Context as _;

#[test]
fn a_refusal_below_another_error_still_counts() {
    let below: anyhow::Result<()> = Err(Refused("changed".into()).into());
    let error = below.context("the space below was retained").unwrap_err();
    assert!(is_refusal(&error));
}

#[test]
fn a_failure_to_carry_the_removal_out_is_no_refusal() {
    assert!(!is_refusal(&anyhow::anyhow!("fatal: not a git repository")));
}
