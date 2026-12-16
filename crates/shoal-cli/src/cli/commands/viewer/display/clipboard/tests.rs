use proptest::prelude::*;
use shoal_core::test_support::properties;

use super::*;

const ENABLE: &[u8] = b"\x1b[?1004h";
const COPY: &[u8] = b"\x1b]52;c;YWJj\x07";

fn background() -> Clipboard {
    let mut viewer = Clipboard::default();
    assert_eq!(viewer.screen(ENABLE.to_vec()), ENABLE);
    viewer.input(b"\x1b[O");
    viewer
}

#[test]
fn focus_reports_only_apply_while_enabled_and_outside_pastes() {
    let mut viewer = Clipboard::default();
    viewer.input(b"\x1b[O");
    assert_eq!(viewer.screen(COPY.to_vec()), COPY);
    for byte in ENABLE {
        assert_eq!(viewer.screen(vec![*byte]), [*byte]);
    }
    for byte in b"\x1b[200~\x1b[O\x1b[201~" {
        viewer.input(&[*byte]);
    }
    assert_eq!(viewer.screen(COPY.to_vec()), COPY);
    viewer.input(b"key\x1b[");
    viewer.input(b"O\x1b[200~\x1b[I\x1b[201~");
    assert_eq!(viewer.screen(COPY.to_vec()), b"");
    for reset in [b"\x1b[?1004l".as_slice(), b"\x1bc"] {
        let mut viewer = background();
        assert_eq!(
            viewer.screen([reset, COPY].concat()),
            [reset, COPY].concat()
        );
    }
}

#[test]
fn combined_mode_changes_start_and_stop_filtering_across_reads() {
    let mut viewer = Clipboard::default();
    for byte in b"\x1b[?1000;1004;1006h" {
        assert_eq!(viewer.screen(vec![*byte]), [*byte]);
    }
    viewer.input(b"\x1b[O");
    let unchanged = b"\x1b[?10040;1000l\x1b[?1004;1006h\x1b[1004l";
    assert_eq!(
        viewer.screen([unchanged.as_slice(), COPY].concat()),
        unchanged
    );
    let reset = b"\x1b[?1000;1004l";
    let mut shown = Vec::new();
    for byte in reset {
        shown.extend(viewer.screen(vec![*byte]));
    }
    assert_eq!(shown, reset);
    assert_eq!(viewer.screen(COPY.to_vec()), COPY);
}

#[test]
fn focus_changes_apply_to_the_next_request() {
    for split in 1..COPY.len() {
        let mut viewer = background();
        assert_eq!(viewer.screen(COPY[..split].to_vec()), b"");
        viewer.input(b"\x1b[I");
        assert_eq!(viewer.screen([&COPY[split..], COPY].concat()), COPY);
        assert_eq!(viewer.screen(COPY[..split].to_vec()), COPY[..split]);
        viewer.input(b"\x1b[O");
        assert_eq!(
            viewer.screen([&COPY[split..], COPY].concat()),
            COPY[split..]
        );
    }
}

#[test]
fn background_preserves_queries_other_selections_and_screen_controls() {
    let mut viewer = background();
    let rest = b"\x1b]52;c;?\x07\x1b]52;p;YWJj\x07\x1b]0;title\x1b\\";
    let bytes = [COPY, rest, b"\x1b]52;;YWJj\x1b\\", COPY].concat();
    let shown: Vec<_> = bytes
        .into_iter()
        .flat_map(|byte| viewer.screen(vec![byte]))
        .collect();
    assert_eq!(shown, rest);
}

#[test]
fn interrupted_write_does_not_hide_subsequent_output() {
    let mut viewer = background();
    let bytes = b"\x1b]52;c;YQ==\x1b[2Jhello\x1b]52;;YQ==\r\ntext";
    assert_eq!(viewer.screen(bytes.to_vec()), b"\x1b[2Jhello\r\ntext");
}

proptest! {
    #![proptest_config(properties::config())]

    #[test]
    fn screen_chunking_preserves_everything_except_background_writes(
        before in "[a-zA-Z0-9 ]{0,40}",
        payload in "[a-zA-Z0-9+/]{0,2048}",
        after in "[a-zA-Z0-9 ]{0,40}",
        width in 1usize..64,
    ) {
        let screen = format!("{before}\x1b]52;c;{payload}\x07{after}");
        let mut viewer = background();
        let shown: Vec<_> = screen.as_bytes().chunks(width)
            .flat_map(|chunk| viewer.screen(chunk.to_vec())).collect();
        prop_assert_eq!(shown, format!("{before}{after}").into_bytes());
    }
}
