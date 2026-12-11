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
        text(&markdown(&blocks, 12, &[])),
        ["1. first", "   item here", "2. two", "", "│ quoted"]
    );
}

#[test]
fn draws_each_kind_of_block_within_the_indent() {
    let source = "# Title\n\n## Sub\n\ntext **bold** `code` [link](http://x.y) ~~gone~~\n\n```rust\nfn main() {\n\tlet a = 1; // a very long line of code here\n}\n```\n\n- [x] done\n- [ ] open item that wraps around\n  - nested\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n---\n\n> quote one\n>\n> quote two";
    assert_eq!(
        text(&markdown(&parse(source), 24, &[Span::raw("  ")])),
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
