use super::*;

fn text(value: &str) -> Inline {
    Inline::Text(value.into())
}

#[test]
fn parses_blocks_and_nested_inlines() {
    let blocks = parse(
        "# Plan\n\nRun **`cargo test`** and\nsee [docs](https://example.com).\n\n```rust title\nfn main() {}\n```\n\n> quoted\n\n---\n",
    );
    assert_eq!(
        blocks,
        [
            Block::Heading {
                level: 1,
                content: vec![text("Plan")]
            },
            Block::Paragraph(vec![
                text("Run "),
                Inline::Strong(vec![Inline::Code("cargo test".into())]),
                text(" and see "),
                Inline::Link {
                    url: "https://example.com".into(),
                    content: vec![text("docs")]
                },
                text("."),
            ]),
            Block::Code {
                language: Some("rust".into()),
                text: "fn main() {}".into()
            },
            Block::Quote(vec![Block::Paragraph(vec![text("quoted")])]),
            Block::Rule,
        ]
    );
}

#[test]
fn tight_and_task_lists_hold_paragraphs() {
    let blocks = parse("3. first\n4. second\n   - [x] done\n   - [ ] open\n");
    let Block::List { start, items } = &blocks[0] else {
        panic!("expected a list: {blocks:?}");
    };
    assert_eq!(*start, Some(3));
    assert_eq!(items[0].blocks, [Block::Paragraph(vec![text("first")])]);
    let Block::List { items: tasks, .. } = &items[1].blocks[1] else {
        panic!("expected a nested list: {:?}", items[1]);
    };
    assert_eq!(
        tasks.iter().map(|item| item.checked).collect::<Vec<_>>(),
        [Some(true), Some(false)]
    );
    assert_eq!(tasks[1].blocks, [Block::Paragraph(vec![text("open")])]);
}

#[test]
fn parses_tables() {
    let blocks = parse("| a | b |\n|---|---|\n| 1 | *2* |\n");
    assert_eq!(
        blocks,
        [Block::Table {
            header: vec![vec![text("a")], vec![text("b")]],
            rows: vec![vec![
                vec![text("1")],
                vec![Inline::Emphasis(vec![text("2")])]
            ]],
        }]
    );
}

#[test]
fn a_loose_task_list_keeps_its_marks() {
    let blocks = parse("- [x] done\n\n- [ ] open");
    let [Block::List { items, .. }] = &blocks[..] else {
        panic!("expected a list: {blocks:?}");
    };
    let checked: Vec<_> = items.iter().map(|item| item.checked).collect();
    assert_eq!(checked, [Some(true), Some(false)]);
    assert_eq!(items[1].blocks, [Block::Paragraph(vec![text("open")])]);
}
