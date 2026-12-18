use proptest::{collection::vec, prelude::*};
use shoal_core::test_support::properties::config;

use super::{Input, Typed};

fn sorted(reads: &[&[u8]]) -> Vec<Typed> {
    let mut input = Input::default();
    let mut typed = Vec::new();
    for read in reads {
        input.feed(read, &mut typed);
    }
    input.flush(&mut typed);
    typed
}

fn keys(text: &str) -> Typed {
    Typed::Keys(text.into())
}

#[test]
fn keys_pass_through_unchanged_in_one_piece() {
    let typed = "x\x1b[A\x1bOP\x18é\x1b[1;5C\x1b[97;5u\x1bb\r";
    assert_eq!(sorted(&[typed.as_bytes()]), [keys(typed)]);
}

#[test]
fn terminal_answers_are_dropped() {
    let answers: &[&[u8]] = &[
        b"\x1b[?62;22c",
        b"\x1b[>1;10;0c",
        b"\x1b[?0u",
        b"\x1bP>|ghostty 1.2\x1b\\",
        b"\x1b]11;rgb:0000/0000/0000\x07",
        b"\x1b]10;rgb:ffff/ffff/ffff\x1b\\",
        b"\x1b[?2004;1$y",
        b"\x1b[0n",
        b"\x1b[8;24;80t",
        b"\x1b_Gi=31;OK\x1b\\",
    ];
    for answer in answers {
        assert_eq!(sorted(&[answer, b"a"]), [keys("a")], "{answer:?}");
    }
}

#[test]
fn only_an_expected_cursor_position_report_is_dropped() {
    let mut input = Input::default();
    let mut typed = Vec::new();
    input.expect_position_reports(1);
    input.feed(b"\x1b[1;2R\x1b[1;2R", &mut typed);
    assert_eq!(typed, [keys("\x1b[1;2R")], "the second is Shift-F3");
}

#[test]
fn focus_motion_and_releases_are_reports_and_clicks_are_keys() {
    assert_eq!(
        sorted(&[b"\x1b[I\x1b[O"]),
        [Typed::Reports("\x1b[I\x1b[O".into())]
    );
    let motion = "\x1b[<35;10;5M";
    let press = "\x1b[<0;10;5M";
    let release = "\x1b[<0;10;5m";
    let wheel = "\x1b[<64;10;5M";
    let read = format!("{motion}{press}{release}{wheel}");
    assert_eq!(
        sorted(&[read.as_bytes()]),
        [
            Typed::Reports(motion.into()),
            keys(press),
            Typed::Reports(release.into()),
            keys(wheel),
        ]
    );
    assert_eq!(sorted(&[b"\x1b[M #!"]), [keys("\x1b[M #!")]);
    assert_eq!(
        sorted(&[b"\x1b[M##!"]),
        [Typed::Reports("\x1b[M##!".into())]
    );
}

#[test]
fn ctrl_backslash_detaches_in_every_keyboard_mode_but_not_inside_a_paste() {
    for detach in [
        &b"\x1c"[..],
        b"\x1b[92;5u",
        b"\x1b[92;69:1u",
        b"\x1b[27;5;92~",
    ] {
        let read = [b"ab", detach, b"cd"].concat();
        assert_eq!(sorted(&[&read]), [keys("ab"), Typed::Detach], "{detach:?}");
    }
    assert_eq!(sorted(&[b"\x1b[92;5:3u"]), [keys("\x1b[92;5:3u")]);
    let paste = "\x1b[200~a\x1cb\x1b[I\x1b[201~";
    assert_eq!(
        sorted(&[paste.as_bytes(), b"\x1b[I"]),
        [keys(paste), Typed::Reports("\x1b[I".into())]
    );
}

#[test]
fn an_unfinished_character_waits_for_the_rest_through_a_flush() {
    let mut input = Input::default();
    let mut typed = Vec::new();
    input.feed(&"界".as_bytes()[..2], &mut typed);
    input.flush(&mut typed);
    input.feed(&"界".as_bytes()[2..], &mut typed);
    assert_eq!(typed, [keys("界")]);
}

#[test]
fn a_lone_escape_waits_for_the_next_read_or_a_flush() {
    let mut input = Input::default();
    let mut typed = Vec::new();
    input.feed(b"\x1b", &mut typed);
    assert!(typed.is_empty() && input.holds());
    input.flush(&mut typed);
    assert_eq!(typed, [keys("\x1b")]);
}

fn pieces() -> impl Strategy<Value = Vec<u8>> {
    let piece = prop_oneof![
        "[a-z é界\r]{1,4}".prop_map(String::into_bytes),
        Just(b"\x1b[A".to_vec()),
        Just(b"\x1bOQ".to_vec()),
        Just(b"\x1b[1;5D".to_vec()),
        Just(b"\x1b[<0;3;4M".to_vec()),
        Just(b"\x1b[<35;3;4M".to_vec()),
        Just(b"\x1b[I".to_vec()),
        Just(b"\x1b[?62;22c".to_vec()),
        Just(b"\x1b]11;rgb:0/0/0\x1b\\".to_vec()),
        Just(b"\x1b[200~p\x1b[Aq\x1b[201~".to_vec()),
    ];
    vec(piece, 0..12).prop_map(|pieces| pieces.concat())
}

/// `paste` in reads cut at `cuts` after its start marker, with a flush after each read as a
/// slow link causes, then a focus report.
fn pasted_slowly(paste: &[u8], cuts: &[prop::sample::Index]) -> Vec<Typed> {
    let started = b"\x1b[200~".len();
    let mut at: Vec<usize> = (cuts.iter())
        .map(|cut| started + cut.index(paste.len() - started + 1))
        .collect();
    at.sort_unstable();
    at.push(paste.len());
    let mut input = Input::default();
    let mut typed = Vec::new();
    let mut start = 0;
    for end in at {
        input.feed(&paste[start..end], &mut typed);
        input.flush(&mut typed);
        start = end;
    }
    input.feed(b"\x1b[I", &mut typed);
    typed
}

proptest! {
    #![proptest_config(config())]

    #[test]
    fn a_paste_ends_however_slowly_it_arrives(text in r"[a-zé界\x1b\[~]{0,12}", cuts in vec(any::<prop::sample::Index>(), 0..6)) {
        let paste = format!("\x1b[200~{text}\x1b[201~");
        let typed = pasted_slowly(paste.as_bytes(), &cuts);
        prop_assert_eq!(typed, vec![keys(&paste), Typed::Reports("\x1b[I".into())]);
    }

    #[test]
    fn splitting_a_read_anywhere_sorts_it_the_same(bytes in pieces(), cuts in vec(any::<prop::sample::Index>(), 0..4)) {
        let mut at: Vec<usize> = cuts.iter().map(|cut| cut.index(bytes.len() + 1)).collect();
        at.sort_unstable();
        let mut reads = Vec::new();
        let mut start = 0;
        for end in at {
            reads.push(&bytes[start..end]);
            start = end;
        }
        reads.push(&bytes[start..]);
        prop_assert_eq!(sorted(&reads), sorted(&[&bytes]));
    }
}
