use super::*;

fn commands(text: &str) -> Vec<Vec<String>> {
    parse(text).commands
}

#[test]
fn operators_split_commands_and_quotes_keep_them_in_words() {
    assert_eq!(
        commands("a 'b | c' \"d && e\" f\\;g | h || i && j; k & l\nm"),
        [
            vec!["a", "b | c", "d && e", "f;g"],
            vec!["h"],
            vec!["i"],
            vec!["j"],
            vec!["k"],
            vec!["l"],
            vec!["m"],
        ]
    );
}

#[test]
fn redirections_stay_with_their_command() {
    assert_eq!(
        commands("a 2>&1 &>log >out"),
        [vec!["a", "2>&1", "&>log", ">out"]]
    );
}

#[test]
fn a_heredoc_body_runs_nothing_and_a_herestring_is_a_word() {
    assert_eq!(
        commands("a <<-'END' | b\n\tc | d\n\tEND\ne <<< 'f; g'"),
        [vec!["a"], vec!["b"], vec!["e", "<<<", "f; g"]]
    );
}

#[test]
fn substitutions_add_their_commands_and_mark_the_text() {
    let parsed = parse("a $(b c) `d`");
    assert!(parsed.substitutes);
    assert_eq!(parsed.commands, [vec!["a"], vec!["b", "c"], vec!["d"]]);
    let quoted = parse("a \"x $(b \"(c)\" | d) `e`\"");
    assert!(quoted.substitutes);
    assert_eq!(
        quoted.commands,
        [
            vec!["b", "(c)"],
            vec!["d"],
            vec!["e"],
            vec!["a", "x $(b \"(c)\" | d) `e`"]
        ]
    );
    assert!(!parse("a '$(b)' # $(c)").substitutes);
}

#[test]
fn a_heredoc_substitutes_commands_unless_its_delimiter_is_quoted() {
    let expands = parse("a <<END\nx $(b) `c`\nEND");
    assert!(expands.substitutes);
    assert_eq!(expands.commands, [vec!["a"], vec!["b"], vec!["c"]]);
    let literal = parse("a <<'END'\nx $(b)\nEND");
    assert!(!literal.substitutes);
    assert_eq!(literal.commands, [vec!["a"]]);
}
