use super::Output;

#[test]
fn position_queries_are_counted_across_reads_but_not_inside_strings() {
    let mut output = Output::default();
    assert_eq!(output.scan(b"a\x1b[6n\x1b["), 1);
    assert_eq!(
        output.scan(b"6nb\x1b]2;\x1b[6n"),
        2,
        "an escape ends the title"
    );
    assert_eq!(output.scan(b"\x1b]2;[6n\x07\x1b[?6n\x1b[5n"), 0);
}

#[test]
fn leaving_ends_the_alternate_screen_only_while_it_shows() {
    let mut output = Output::default();
    output.scan(b"\x1b[?2004;1049h");
    let left = output.leave();
    assert!(left.starts_with("\x1b[?1049l\x1b[!p"), "{left:?}");
    output.scan(b"\x1b[?1049h\x1b[?1049l");
    assert!(output.leave().starts_with("\x1b[!p"));
}

#[test]
fn a_repaint_leaves_the_screen_it_replaces_and_follows_the_new_one() {
    let mut output = Output::default();
    output.scan(b"\x1b[?47h");
    let painted = output.repaint("\x1b[?1049hscreen");
    assert!(
        painted.starts_with("\x1b[?1049l") && painted.ends_with("\x1b[H\x1b[2J\x1b[?1049hscreen"),
        "{painted:?}"
    );
    assert!(output.leave().starts_with("\x1b[?1049l"));
}
