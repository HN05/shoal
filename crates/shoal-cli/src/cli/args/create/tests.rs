use clap::Parser;

use super::*;

#[derive(Debug, Parser)]
struct Convert {
    #[command(flatten)]
    args: ConvertArgs,
}

fn convert(line: &str) -> ConvertArgs {
    let words = std::iter::once("convert").chain(line.split_whitespace());
    Convert::try_parse_from(words).unwrap().args
}

fn space(text: &str) -> SpaceArg {
    SpaceArg::parse(text).unwrap()
}

#[test]
fn the_positions_name_a_mode_then_a_space() {
    for (line, mode, named) in [
        ("worker", Some("worker"), None),
        ("worker s5", Some("worker"), Some("s5")),
        ("worker 5 --agent codex", Some("worker"), Some("s5")),
        ("--agent codex", None, None),
        // With only a tool, the one position is the space.
        ("--agent codex s5", None, Some("s5")),
        ("5 --agent codex", None, Some("s5")),
    ] {
        assert_eq!(
            convert(line).named().unwrap(),
            (mode.map(ModeName::from), named.map(space)),
            "{line}"
        );
    }
}

#[test]
fn a_conversion_needs_a_mode_or_a_tool() {
    assert!(Convert::try_parse_from(["convert"]).is_err());
    assert!(Convert::try_parse_from(["convert", "--model", "opus"]).is_err());
    assert_eq!(
        convert("s5").named().unwrap_err().to_string(),
        "name the mode to convert s5 to, or an agent tool with --agent"
    );
    assert_eq!(
        convert("s5 s6 --agent codex")
            .named()
            .unwrap_err()
            .to_string(),
        "pass one space, not both s5 and s6"
    );
}
