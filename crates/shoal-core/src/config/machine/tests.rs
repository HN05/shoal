use super::*;

#[test]
fn a_machine_under_a_load_takes_its_levels_and_swap_rules() {
    let mut full_levels = overload::Overload::default();
    full_levels.follow_load(overload::Load::Full, &toml::Table::new());
    let swap = 8 << 30;

    let full = Machine::under(overload::Load::Full);
    let light = Machine::under(overload::Load::Light);

    assert_eq!(full.overload, full_levels);
    assert_eq!(full.planned_overrun(swap).bytes, swap);
    assert!(full.swap_covers_reserve());
    assert_eq!(light.planned_overrun(swap).bytes, 0);
    assert!(!light.swap_covers_reserve());
}
