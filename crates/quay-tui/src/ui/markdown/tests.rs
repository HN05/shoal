mod properties;

use super::*;
use crate::markdown::parse;

fn text(lines: &[Line]) -> Vec<String> {
    lines.iter().map(|line| line.to_string()).collect()
}

#[test]
fn draws_lists_with_hanging_indents() {
    let blocks = parse("1. first item here\n2. `two`\n\n> quoted");
    assert_eq!(
        text(&markdown(&blocks, Palette::default(), 12, &[])),
        ["1. first", "   item here", "2. two", "", "│ quoted"]
    );
}

#[test]
fn draws_each_kind_of_block_within_the_indent() {
    let source = "# Title\n\n## Sub\n\ntext **bold** `code` [link](http://x.y) ~~gone~~\n\n```rust\nfn main() {\n\tlet a = 1; // a very long line of code here\n}\n```\n\n- [x] done\n- [ ] open item that wraps around\n  - nested\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n---\n\n> quote one\n>\n> quote two";
    assert_eq!(
        text(&markdown(
            &parse(source),
            Palette::default(),
            24,
            &[Span::raw("  ")]
        )),
        [
            "  Title",
            "  ",
            "  Sub",
            "  ",
            "  text bold code link",
            "  (http://x.y) gone",
            "  ",
            "    fn main() {",
            "        let a = 1; // a…",
            "    }",
            "  ",
            "  - [x] done",
            "  - [ ] open item that",
            "        wraps around",
            "        - nested",
            "  ",
            "  a │ b",
            "  ──┼──",
            "  1 │ 2",
            "  ",
            "  ──────────────────────",
            "  ",
            "  │ quote one",
            "  │ ",
            "  │ quote two",
        ]
    );
}

#[test]
fn a_table_s_cells_stand_in_columns_under_a_ruled_header() {
    let source = "| Check | Result |\n|---|---|\n| `cargo test` | 14 passed |\n| lint | clean |";
    assert_eq!(
        text(&markdown(&parse(source), Palette::default(), 40, &[])),
        [
            "Check      │ Result",
            "───────────┼──────────",
            "cargo test │ 14 passed",
            "lint       │ clean",
        ]
    );
}

#[test]
fn a_table_wider_than_the_columns_wraps_each_row() {
    let source = "| Check | Result |\n|---|---|\n| cargo test | 14 passed |";
    assert_eq!(
        text(&markdown(&parse(source), Palette::default(), 16, &[])),
        ["Check │ Result", "cargo test │ 14", "passed"]
    );
}

#[test]
fn a_code_block_fills_its_lines_where_the_terminal_gives_a_fill() {
    let fill = Color::Rgb(40, 40, 40);
    let palette = Palette {
        panel: Some(fill),
        ..Palette::default()
    };
    let lines = markdown(
        &parse("```\nlet a = 1;\n```"),
        palette,
        16,
        &[Span::raw("  ")],
    );
    assert_eq!(text(&lines), ["   let a = 1;   "]);
    assert_eq!(lines[0].spans[1].style.bg, Some(fill));
}
