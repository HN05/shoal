use super::*;

#[test]
fn an_armed_link_leaves_a_failed_write_to_its_reader() {
    let failed = || Err(anyhow!("broken pipe"));
    assert!(surfaced(failed(), true).is_ok());
    assert!(surfaced(failed(), false).is_err());
}

#[test]
fn a_frame_too_large_reaches_its_caller_whatever_the_link() {
    let too_large = || Err(protocol::FrameTooLarge { bytes: 1 << 17 }.into());
    assert!(surfaced(too_large(), true).is_err());
    assert!(surfaced(too_large(), false).is_err());
}
