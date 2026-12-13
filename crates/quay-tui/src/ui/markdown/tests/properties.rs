use proptest::{collection::vec, prelude::*, sample::select};
use shoal_core::test_support::properties::config;

use super::super::{Palette, markdown};
use crate::markdown::parse;

/// Text of words and of what markdown reads as structure, in any order.
fn marked_up() -> impl Strategy<Value = String> {
    let piece = select(vec![
        "word",
        "a",
        "longerwordthanmost",
        "界",
        " ",
        "\n",
        "\n\n",
        "**",
        "*",
        "`",
        "~~",
        "# ",
        "- ",
        "- [x] ",
        "1. ",
        "> ",
        "    ",
        "|",
        "---",
        "```",
        "[a](b)",
        "<b>",
    ]);
    vec(piece, 0..40).prop_map(|pieces| pieces.concat())
}

proptest! {
    #![proptest_config(config())]

    #[test]
    fn no_line_is_wider_than_the_columns(
        text in marked_up(),
        columns in 12usize..60,
        filled in any::<bool>(),
    ) {
        let palette = Palette::over(filled.then_some((30, 30, 46)));
        for line in markdown(&parse(&text), palette, columns, &[]) {
            prop_assert!(line.width() <= columns, "{columns} columns: {line}");
        }
    }

    #[test]
    fn a_paragraph_keeps_every_word(
        words in vec("[a-z]{1,8}", 1..24),
        columns in 12usize..60,
    ) {
        let lines = markdown(&parse(&words.join(" ")), Palette::default(), columns, &[]);
        let drawn: Vec<_> = lines.iter().map(ToString::to_string).collect();
        let drawn = drawn.join(" ");
        prop_assert_eq!(drawn.split_whitespace().collect::<Vec<_>>(), words);
    }
}
