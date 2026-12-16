use super::*;

fn label(name: &str, color: &str, description: &str, source: LabelSource) -> Label {
    Label {
        name: name.into(),
        description: description.into(),
        color: color.into(),
        exclusive: name.contains('/'),
        source,
    }
}

fn shown(labels: &[Label], width: Option<usize>) -> Vec<String> {
    lines(labels, Palette::stdout(true), width)
}

#[test]
fn inherited_labels_follow_the_repository_s_under_their_own_heading() {
    let labels = [
        label("area/cli", "#0052cc", "CLI", LabelSource::Inherited),
        label("bug", "#d73a4a", "", LabelSource::Repository),
        label("type/feature", "#a2eeef", "New", LabelSource::Repository),
    ];
    assert_eq!(
        shown(&labels, None),
        [
            "Repository labels",
            "bug           #d73a4a",
            "type/feature  #a2eeef  exclusive  New",
            "",
            "Inherited labels",
            "area/cli      #0052cc  exclusive  CLI",
        ]
    );
}

#[test]
fn without_exclusive_labels_the_marker_column_is_left_out() {
    let labels = [label("bug", "#d73a4a", "Broken", LabelSource::Repository)];
    assert_eq!(
        shown(&labels, None),
        ["Repository labels", "bug  #d73a4a  Broken"]
    );
}

#[test]
fn a_terminal_cuts_long_descriptions_to_its_width() {
    let labels = [label(
        "bug",
        "#d73a4a",
        "Something is broken in a way that takes many words",
        LabelSource::Repository,
    )];
    let lines = shown(&labels, Some(30));
    assert_eq!(lines[1], "bug  #d73a4a  Something is br…");
}

#[test]
fn an_empty_list_says_so() {
    assert_eq!(shown(&[], None), ["No labels"]);
}
