use proptest::prelude::*;
use shoal_core::test_support::properties;

use super::*;

fn bracketed(text: &str) -> Vec<u8> {
    format!("{PASTE_START}{text}{PASTE_END}").into_bytes()
}

fn exists(_: &Path) -> bool {
    true
}

/// A path as a terminal pastes a file dropped on it: plain, single-quoted
/// or backslash-escaped.
fn dropped(path: &str, style: u8) -> String {
    match style {
        0 => format!("'{}'", path.replace('\'', "'\\''")),
        1 => format!("\"{}\"", path.replace('\\', "\\\\").replace('"', "\\\"")),
        _ => {
            let escaped = path.chars().map(|character| match character {
                ' ' | '\'' | '"' | '\\' | '(' | ')' => format!("\\{character}"),
                character => character.to_string(),
            });
            format!("{} ", escaped.collect::<String>())
        }
    }
}

fn image_path() -> impl Strategy<Value = String> {
    let name = "[a-zA-Z0-9 ()'\"._-]{1,24}";
    let extension = proptest::sample::select(&["png", "JPG", "jpeg", "gif", "webp"][..]);
    (name, extension).prop_map(|(name, extension)| format!("/tmp/{name}.{extension}"))
}

#[test]
fn ctrl_v_alone_pastes_the_clipboard() {
    assert_eq!(classify(&[CTRL_V], exists), Read::ClipboardPaste);
    assert_eq!(classify(&[CTRL_V, b'a'], exists), Read::Keys);
}

#[test]
fn ctrl_v_reported_as_an_extended_key_pastes_the_clipboard() {
    for read in [
        "\x1b[118;5u",
        "\x1b[118;5:1u",
        "\x1b[118;5:1u\x1b[118;5:3u",
        "\x1b[118:86;69u",
        "\x1b[27;5;118~",
    ] {
        assert_eq!(
            classify(read.as_bytes(), exists),
            Read::ClipboardPaste,
            "{read:?}"
        );
    }
    for read in [
        "\x1b[118;5:3u",
        "\x1b[118;6u",
        "\x1b[118;1u",
        "\x1b[99;5u",
        "\x1b[118;5uv",
        "\x1b[27;7;118~",
    ] {
        assert_eq!(classify(read.as_bytes(), exists), Read::Keys, "{read:?}");
    }
}

#[test]
fn a_dropped_image_file_is_a_file_paste_only_while_it_exists() {
    let read = bracketed("/Users/me/Shot\\ 1.png ");
    let path = PathBuf::from("/Users/me/Shot 1.png");
    assert_eq!(classify(&read, exists), Read::FilePaste(path));
    assert_eq!(classify(&read, |_| false), Read::Keys);
}

#[test]
fn a_paste_of_text_other_than_one_image_path_is_keys() {
    for text in [
        "/tmp/notes.md",
        "tmp/shot.png",
        "/tmp/a.png /tmp/b.png",
        "look at /tmp/shot.png",
    ] {
        let exists = |path: &Path| path.ends_with("shot.png") || path.ends_with("notes.md");
        assert_eq!(classify(&bracketed(text), exists), Read::Keys, "{text}");
    }
}

proptest! {
    #![proptest_config(properties::config())]

    #[test]
    fn a_dropped_image_path_reads_back_whatever_its_quoting(
        path in image_path(),
        style in 0u8..3,
    ) {
        let read = bracketed(&dropped(&path, style));
        prop_assert_eq!(classify(&read, exists), Read::FilePaste(path.into()));
    }

    #[test]
    fn a_read_that_is_no_paste_passes_as_keys(read in proptest::collection::vec(any::<u8>(), 0..64)) {
        prop_assume!(read != [CTRL_V] && !read.starts_with(b"\x1b["));
        prop_assert_eq!(classify(&read, exists), Read::Keys);
    }

    #[test]
    fn a_key_report_is_ctrl_v_only_with_control_alone(
        code in prop_oneof![Just(118u32), 0u32..1000],
        held in 0u32..256,
        event in 1u32..4,
    ) {
        let report = format!("\x1b[{code};{}:{event}u", held + 1);
        let control_alone = code == 118 && held & !0b1100_0000 == 0b100 && event != 3;
        let expected = if control_alone { Read::ClipboardPaste } else { Read::Keys };
        prop_assert_eq!(classify(report.as_bytes(), exists), expected);
    }

    #[test]
    fn a_pasted_path_without_an_image_extension_is_keys(
        name in "[a-z]{1,12}",
        extension in "(md|txt|pngx|svg)",
    ) {
        let read = bracketed(&format!("/tmp/{name}.{extension}"));
        prop_assert_eq!(classify(&read, exists), Read::Keys);
    }
}
