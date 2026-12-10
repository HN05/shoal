use anyhow::Result;

use super::*;

#[test]
fn a_finished_diff_is_its_bytes_in_frames_that_fit_then_exit_code_zero() -> Result<()> {
    let bytes: Vec<u8> = (0..crate::protocol::MAX_FRAME)
        .map(|i| (i % 251) as u8)
        .collect();
    let frames = DiffOutput::finished(&bytes);
    let (last, output) = frames.split_last().expect("a finished diff has frames");
    assert_eq!(*last, DiffOutput::Exited(0));
    assert!(output.len() > 1, "{} frames", output.len());
    let mut joined = Vec::new();
    for frame in output {
        let DiffOutput::Stdout(data) = frame else {
            panic!("{frame:?} is not output");
        };
        assert!(
            data.as_str().len() < crate::protocol::MAX_FRAME,
            "{} bytes",
            data.as_str().len()
        );
        joined.extend(data.decode()?);
    }
    assert_eq!(joined, bytes);
    Ok(())
}

#[test]
fn an_empty_diff_is_only_its_exit_code() {
    assert_eq!(DiffOutput::finished(b""), [DiffOutput::Exited(0)]);
}
