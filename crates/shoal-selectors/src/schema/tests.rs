use super::*;

fn schema(text: &str) -> Schema {
    let paths = Path::parse_all(text).unwrap();
    let kind = paths[0].kind().unwrap();
    Schema::of(&paths[0], kind)
}

fn parses(text: &str) {
    if let Err(refusal) = Path::parse_all(text) {
        panic!("{text}: {refusal}");
    }
}

fn narrows(text: &str, narrowing: &Narrowing) {
    for filter in &narrowing.filters {
        parses(&format!("{text}{filter}"));
    }
    narrowing.condition.iter().for_each(|text| parses(text));
}

fn members(schema: &Schema) -> &Members {
    match &schema.names {
        Described::Entity { members, .. } | Described::Set { members, .. } => members,
        other => panic!("{other:?} has no members"),
    }
}

#[test]
fn a_size_names_its_units_and_a_comparison_that_parses() {
    let Described::Property(property) = schema("m2/memory").names else {
        panic!("a group of one property describes it");
    };
    assert_eq!(property.path, "/memory/free");
    assert_eq!(property.value, Type::Bytes);
    assert!(
        property.units.contains(&"GiB".to_owned()),
        "{:?}",
        property.units
    );
    assert!(
        property.operators.contains(&Op::Le),
        "{:?}",
        property.operators
    );
    let condition = property.condition.unwrap();
    assert_eq!(condition, "m[memory/free<10GiB]");
    parses(&condition);
}

#[test]
fn all_a_schema_offers_can_follow_its_path() {
    for kind in Kind::ALL {
        let one = match kind {
            Kind::Post => "s3/t2/post1".to_owned(),
            Kind::Review => "s3/review2".to_owned(),
            kind => format!("{}1", kind.prefix()),
        };
        let set = kind.forms_sets().then(|| kind.prefix().to_owned());
        for text in std::iter::once(one).chain(set) {
            let schema = schema(&text);
            let members = members(&schema);
            for property in &members.properties {
                parses(&format!("{text}{}", property.path));
                property.condition.iter().for_each(|text| parses(text));
            }
            for step in &members.steps {
                parses(&format!("{text}{}", step.path));
            }
            for section in &members.sections {
                parses(&format!("{text}{}", section.path));
                if section.entry.is_some() {
                    parses(&format!("{text}{}/1", section.path));
                }
            }
            match &schema.names {
                Described::Entity {
                    items, narrowing, ..
                } => {
                    for item in items {
                        let item = item.path.replace("<number>", "1");
                        parses(&format!("{text}{item}"));
                    }
                    narrows(&text, narrowing);
                }
                Described::Set { narrowing, .. } => narrows(&text, narrowing),
                other => panic!("{text}: {other:?}"),
            }
        }
    }
}

#[test]
fn a_set_offers_only_the_narrowing_its_last_step_still_takes() {
    let narrowing = |text: &str| match schema(text).names {
        Described::Set {
            narrowing, default, ..
        } => (narrowing, default),
        other => panic!("{other:?}"),
    };
    let (plain, default) = narrowing("r12/pr");
    assert_eq!(default.as_deref(), Some(":open"));
    assert!(
        plain.filters.contains(&":merged".to_owned()),
        "{:?}",
        plain.filters
    );
    assert!(plain.condition.is_some());
    let (filtered, default) = narrowing("r12/pr:draft");
    assert_eq!((default, filtered.condition), (None, None));
    assert!(!filtered.filters.is_empty());
    let (conditional, _) = narrowing("r12/pr[conflicted]");
    assert!(conditional.filters.is_empty());
    assert_eq!(conditional.condition, None);
}

#[test]
fn an_entity_offers_the_states_that_narrow_it() {
    let narrowing = |text: &str| match schema(text).names {
        Described::Entity { narrowing, .. } => narrowing,
        other => panic!("{other:?}"),
    };
    let review = narrowing("s3/review2");
    assert_eq!(review.filters, [":pending", ":finished", ":cancelled"]);
    let pr = narrowing("r12/pr42");
    assert!(
        pr.condition
            .is_some_and(|condition| condition.starts_with("r12/pr42["))
    );
    assert_eq!(narrowing("r12").filters, Vec::<String>::new());
}

#[test]
fn a_set_offers_the_sections_of_its_members() {
    let sections = |text: &str| members(&schema(text)).sections.clone();
    assert!(!sections("s").is_empty());
    assert_eq!(sections("s"), sections("s3"));
}

#[test]
fn a_current_entity_offers_no_steps() {
    assert!(members(&schema("s.")).steps.is_empty());
    assert!(!members(&schema("s.")).properties.is_empty());
}

#[test]
fn a_step_without_records_is_left_out() {
    let schema = schema("ci7");
    let steps: Vec<&str> = (members(&schema).steps.iter())
        .map(|step| step.path.as_str())
        .collect();
    assert_eq!(steps, ["/s", "//s", "/r", "/pr", "//pr"]);
}

#[test]
fn a_kind_of_lease_says_how_a_path_names_one() {
    let entry = |text: &str| match schema(text).names {
        Described::Section(section) => section.entry,
        other => panic!("{text}: {other:?}"),
    };
    assert_eq!(entry("s3/ports").as_deref(), Some("/<name>"));
    assert_eq!(entry("s3/resources").as_deref(), Some("/<pool>/<name>"));
    assert_eq!(entry("s3/resources/devices").as_deref(), Some("/<name>"));
}

#[test]
fn a_lease_offers_its_values_only_where_a_space_holds_it() {
    let values = |text: &str| match schema(text).names {
        Described::Entry { values, .. } => values,
        other => panic!("{text}: {other:?}"),
    };
    let port = values("s3/ports/web");
    assert!(port.contains(&"/number".to_owned()), "{port:?}");
    assert_eq!(values("ports/web"), values("s3/ports/web"));
    assert!(values("m1/ports/web").is_empty());
    assert!(matches!(
        schema("s3/ports/web/number").names,
        Described::LeaseValue { .. }
    ));
}
