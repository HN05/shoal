use super::*;

fn listed(id: u64, name: &str, source: LabelSource) -> Identified {
    Identified {
        id: LabelId::new(id),
        label: Label {
            name: name.into(),
            description: String::new(),
            color: "#ededed".into(),
            exclusive: false,
            source,
        },
    }
}

fn ids(found: &[&Identified]) -> Vec<u64> {
    found.iter().map(|found| found.id.get()).collect()
}

#[test]
fn names_match_exactly_before_they_match_ignoring_case() {
    let labels = [
        listed(1, "Bug", LabelSource::Repository),
        listed(2, "area/cli tools", LabelSource::Repository),
    ];
    assert_eq!(ids(&matching(&labels, "bug", false)), [] as [u64; 0]);
    assert_eq!(ids(&matching(&labels, "bug", true)), [1]);
    assert_eq!(ids(&matching(&labels, "area/cli tools", false)), [2]);
    let both = [
        listed(1, "Bug", LabelSource::Repository),
        listed(3, "bug", LabelSource::Repository),
    ];
    assert_eq!(ids(&matching(&both, "bug", true)), [3]);
}

#[test]
fn a_target_is_the_one_repository_label_its_name_matches() {
    let labels = [
        listed(1, "bug", LabelSource::Repository),
        listed(2, "bug", LabelSource::Inherited),
        listed(3, "area/cli", LabelSource::Inherited),
        listed(4, "dup", LabelSource::Repository),
        listed(5, "dup", LabelSource::Repository),
    ];
    assert_eq!(
        target(&labels, "bug", false).map(|found| found.id.get()),
        Ok(1)
    );
    assert_eq!(
        target(&labels, "area/cli", false),
        Err(LabelRefusal::Inherited {
            name: "area/cli".into()
        })
    );
    assert_eq!(
        target(&labels, "feature", false),
        Err(LabelRefusal::Missing {
            name: "feature".into()
        })
    );
    assert_eq!(
        target(&labels, "dup", false),
        Err(LabelRefusal::Ambiguous {
            name: "dup".into(),
            matches: vec!["ID 4".into(), "ID 5".into()],
        })
    );
}

#[test]
fn a_name_is_free_unless_another_label_holds_it() {
    let labels = [
        listed(1, "bug", LabelSource::Repository),
        listed(2, "area/cli", LabelSource::Inherited),
    ];
    assert_eq!(check_free(&labels, "feature", true, None), Ok(()));
    assert_eq!(
        check_free(&labels, "Area/CLI", true, None),
        Err(LabelRefusal::Taken {
            name: "Area/CLI".into(),
            existing: "area/cli".into(),
        })
    );
    assert_eq!(check_free(&labels, "Area/CLI", false, None), Ok(()));
    assert_eq!(
        check_free(&labels, "Bug", true, Some(LabelId::new(1))),
        Ok(())
    );
    assert!(check_free(&labels, "bug", true, Some(LabelId::new(2))).is_err());
}

#[test]
fn a_label_is_unchanged_while_its_id_and_fields_are() {
    let read = listed(1, "bug", LabelSource::Repository);
    let mut recolored = read.clone();
    recolored.label.color = "#d73a4a".into();
    let mut replaced = read.clone();
    replaced.id = LabelId::new(2);
    assert_eq!(check_unchanged(std::slice::from_ref(&read), &read), Ok(()));
    for listed in [recolored, replaced] {
        assert_eq!(
            check_unchanged(&[listed], &read),
            Err(LabelRefusal::Changed { name: "bug".into() })
        );
    }
}

#[test]
fn a_described_label_shows_exclusivity_and_a_description_only_when_set() {
    let label = Label {
        exclusive: true,
        description: "Something is broken".into(),
        color: "#d73a4a".into(),
        ..listed(1, "type/bug", LabelSource::Repository).label
    };
    assert_eq!(
        label.described(),
        "type/bug (#d73a4a, exclusive): Something is broken"
    );
    let plain = Label {
        exclusive: false,
        description: String::new(),
        ..label
    };
    assert_eq!(plain.described(), "type/bug (#d73a4a)");
}
