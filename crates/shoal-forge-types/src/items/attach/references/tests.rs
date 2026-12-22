use super::*;

#[test]
fn references_resolve_against_the_first_directory_that_has_the_file() {
    let dir = tempfile::tempdir().unwrap();
    let notes = dir.path().join("notes");
    std::fs::create_dir(&notes).unwrap();
    std::fs::write(notes.join("a.png"), "x").unwrap();
    std::fs::write(dir.path().join("b.mp4"), "x").unwrap();
    let attachments = [
        Attachment::parse("notes/a.png", dir.path()),
        Attachment::parse("b.mp4", dir.path()),
    ];
    let body = "See ![login](./a.png) and ![](b.mp4 \"demo\"), not ![c](c.png).";
    let resolved = resolve_references(body, &attachments, &[&notes, dir.path()]);
    assert_eq!(
        resolved,
        format!(
            "See ![login](<{}>) and ![](<{}>), not ![c](c.png).",
            attachments[0].path.display(),
            attachments[1].path.display()
        )
    );
}

#[test]
fn images_need_a_target_and_a_closing_parenthesis_on_their_line() {
    let targets = |body| -> Vec<String> {
        images(body)
            .iter()
            .map(|image| image.target.to_owned())
            .collect()
    };
    assert_eq!(
        targets("![a](x.png) ![b](<y z.png> 'title')"),
        ["x.png", "y z.png"]
    );
    assert!(targets("![a](x.png\n)").is_empty());
    assert!(targets("![a] (x.png)").is_empty());
    assert!(targets("![a](x.png trailing)").is_empty());
    assert_eq!(targets("![[nested]](x.png) ![b](y.png)"), ["y.png"]);
}

#[test]
fn images_in_code_are_text() {
    let targets = |body| -> Vec<String> {
        images(body)
            .iter()
            .map(|image| image.target.to_owned())
            .collect()
    };
    assert_eq!(
        targets("`![a](x.png)` ``a ` ![b](y.png)`` ![c](z.png)"),
        ["z.png"]
    );
    let fenced = "```md\n![a](x.png)\n````\n~~~\n![b](y.png)\n~~~\n![c](z.png)\n";
    assert_eq!(targets(fenced), ["z.png"]);
    assert!(targets("```\n![a](x.png)\n").is_empty());
    assert_eq!(targets("a ` b ![c](z.png)"), ["z.png"]);
}
