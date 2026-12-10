use super::*;

#[test]
fn each_step_has_one_relation() {
    for relation in Relation::ALL {
        let (from, to) = relation.step();
        assert_eq!(Relation::between(from, to), Some(relation));
    }
}

#[test]
fn a_default_filter_is_one_its_set_takes() {
    for relation in Relation::ALL {
        let to = relation.step().1;
        let defaults = relation.default_filters();
        for filter in defaults.iter().flat_map(Filters::named) {
            assert!(
                to.filters().contains(&filter),
                "{relation:?} defaults to {filter}"
            );
        }
    }
}
