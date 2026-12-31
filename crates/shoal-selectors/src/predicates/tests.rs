use proptest::prelude::*;
use shoal_core::test_support::properties;

use super::*;

fn parsed(kind: Kind, text: &str) -> Predicate {
    Predicate::parse(text, kind, text).unwrap()
}

fn refused(kind: Kind, text: &str) -> String {
    Predicate::parse(text, kind, text).unwrap_err().to_string()
}

fn state(filter: Filter) -> Predicate {
    Predicate::State(filter)
}

fn not(predicate: Predicate) -> Predicate {
    Predicate::Not(Box::new(predicate))
}

fn compare(property: Property, op: Op, value: Value) -> Predicate {
    Predicate::Compare(Comparison {
        property,
        op,
        value,
    })
}

#[test]
fn not_binds_tighter_than_and_which_binds_tighter_than_or() {
    let read = parsed(Kind::Space, "working | blocked & !done");
    let expected = Predicate::Any(vec![
        state(Filter::Working),
        Predicate::All(vec![state(Filter::Blocked), not(state(Filter::Done))]),
    ]);
    assert_eq!(read, expected);
    let grouped = parsed(Kind::Space, "(working | blocked) & !(done | idle)");
    assert_eq!(grouped.to_string(), "(working | blocked) & !(done | idle)");
}

#[test]
fn a_size_compares_in_bytes_whatever_its_unit() {
    let read = parsed(Kind::Machine, "memory/free<2GiB");
    assert_eq!(
        read,
        compare(Property::MemoryFree, Op::Lt, Value::Bytes(2 << 30))
    );
    let decimal = parsed(Kind::Machine, "memory/free >= 1.5GB");
    assert_eq!(
        decimal,
        compare(Property::MemoryFree, Op::Ge, Value::Bytes(1_500_000_000))
    );
    assert_eq!(decimal.to_string(), "memory/free>=1500000000B");
    assert_eq!(
        parsed(Kind::Machine, "memory/free<2.5GiB").to_string(),
        "memory/free<2560MiB"
    );
}

#[test]
fn a_value_on_the_left_compares_as_its_mirror() {
    let read = parsed(Kind::Space, "80 < priority");
    assert_eq!(read, compare(Property::Priority, Op::Gt, Value::Number(80)));
}

#[test]
fn a_size_without_a_unit_is_refused_asking_for_one() {
    let message = refused(Kind::Machine, "memory/free<10");
    assert!(
        message.contains("`memory/free` is a size, so its value takes a unit"),
        "{message}"
    );
    let message = refused(Kind::Space, "priority>10GiB");
    assert!(
        message.contains("`priority` is a number, which compares with no size"),
        "{message}"
    );
    let message = refused(Kind::Machine, "memory/free<10parsecs");
    assert!(message.contains("no unit a size takes"), "{message}");
}

#[test]
fn text_and_yes_or_no_compare_only_by_equality() {
    let read = parsed(Kind::Space, r#"name="fix \"login\"""#);
    let named = compare(Property::Name, Op::Eq, Value::Text("fix \"login\"".into()));
    assert_eq!(read, named);
    assert_eq!(read.to_string(), r#"name="fix \"login\"""#);
    let message = refused(Kind::Space, r#"name<"b""#);
    assert!(message.contains("compares only with = and !="), "{message}");
    assert_eq!(
        parsed(Kind::Space, "worktree"),
        Predicate::Holds(Property::Worktree)
    );
    let message = refused(Kind::Space, "name");
    assert!(
        message.contains("`name` is text, which needs a comparison"),
        "{message}"
    );
}

#[test]
fn a_word_its_kind_lacks_is_refused_naming_what_it_takes() {
    let message = refused(Kind::Machine, "disk/free<10GiB");
    assert!(message.contains("takes no `disk/free`"), "{message}");
    assert!(message.contains("memory/free"), "{message}");
    assert!(message.contains("online"), "{message}");
    let message = refused(Kind::Space, "done=true");
    assert!(message.contains("write done or !done"), "{message}");
}

#[test]
fn a_condition_that_does_not_read_is_refused_naming_why() {
    for (text, problem) in [
        ("(done", "no `)` closes"),
        ("done &", "ends where it needs"),
        ("done blocked", "`blocked` follows a whole condition"),
        ("priority>", "without its second side"),
        ("priority>priority", "a property on one side and a value"),
        ("done # idle", "`#` has no meaning"),
        ("priority>8.5", "only a size with a unit takes"),
    ] {
        let message = refused(Kind::Space, text);
        assert!(message.contains(problem), "{text}: {message}");
    }
}

#[test]
fn a_comparison_holds_only_where_the_member_has_the_value() {
    let low = parsed(Kind::Machine, "memory/free<2GiB | paused");
    let free =
        |bytes| move |property| (property == Property::MemoryFree).then_some(Value::Bytes(bytes));
    let none = |_| false;
    assert!(low.holds(&none, &free(1 << 30)));
    assert!(!low.holds(&none, &free(4 << 30)));
    assert!(!low.holds(&none, &|_| None));
    assert!(parsed(Kind::Machine, "!(memory/free<2GiB)").holds(&none, &|_| None));
}

#[test]
fn a_condition_requires_a_state_only_where_every_member_it_keeps_has_it() {
    assert!(parsed(Kind::Pr, "open & draft").requires(Filter::Open));
    assert!(parsed(Kind::Pr, "(open & draft) | (open & failing)").requires(Filter::Open));
    assert!(!parsed(Kind::Pr, "open | draft").requires(Filter::Open));
    assert!(!parsed(Kind::Pr, "!open").requires(Filter::Open));
}

/// A condition on spaces in the form a printed one reads back as: each
/// `|` and `&` has two parts or more, none of its own kind.
pub(crate) fn predicate() -> impl Strategy<Value = Predicate> {
    let filters = Kind::Space.filters().to_vec();
    let atom = prop_oneof![
        proptest::sample::select(filters).prop_map(Predicate::State),
        Just(Predicate::Holds(Property::Worktree)),
        (0..200u64, 0..6usize).prop_map(|(number, op)| compare(
            Property::Priority,
            OPS[op],
            Value::Number(number)
        )),
        "[a-z \"\\\\]{0,6}".prop_map(|name| compare(Property::Name, Op::Ne, Value::Text(name))),
    ];
    atom.prop_recursive(3, 12, 3, |inner| {
        prop_oneof![
            inner.clone().prop_map(|part| match part {
                Predicate::Not(_) => part,
                part => not(part),
            }),
            proptest::collection::vec(inner.clone(), 2..4)
                .prop_map(|parts| joined(parts, Predicate::Any)),
            proptest::collection::vec(inner, 2..4).prop_map(|parts| joined(parts, Predicate::All)),
        ]
    })
}

const OPS: [Op; 6] = [Op::Eq, Op::Ne, Op::Lt, Op::Le, Op::Gt, Op::Ge];

/// `parts` joined as `many` joins them, with a part `many` joins already
/// taken apart, as reading joins them.
fn joined(parts: Vec<Predicate>, many: fn(Vec<Predicate>) -> Predicate) -> Predicate {
    let flat = parts
        .into_iter()
        .flat_map(|part| match (many(Vec::new()), part) {
            (Predicate::Any(_), Predicate::Any(inner))
            | (Predicate::All(_), Predicate::All(inner)) => inner,
            (_, part) => vec![part],
        });
    many(flat.collect())
}

proptest! {
    #![proptest_config(properties::config())]

    #[test]
    fn a_printed_condition_reads_back(predicate in predicate()) {
        let printed = predicate.to_string();
        prop_assert_eq!(Predicate::parse(&printed, Kind::Space, &printed), Ok(predicate));
    }
}
