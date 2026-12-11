use super::*;

fn programs(counts: &[(&str, u32)]) -> Programs {
    (counts.iter())
        .map(|(name, count)| (name.to_string(), *count))
        .collect()
}

#[test]
fn a_step_keeps_the_most_numerous_programs_the_first_by_name_among_equals() {
    let found = programs(&[
        ("a", 1),
        ("b", 9),
        ("c", 2),
        ("d", 2),
        ("e", 5),
        ("f", 2),
        ("g", 3),
        ("h", 2),
    ]);
    let kept = kept(found);
    assert_eq!(
        kept,
        programs(&[("b", 9), ("c", 2), ("d", 2), ("e", 5), ("f", 2), ("g", 3)])
    );
}

#[test]
fn a_long_name_is_cut_at_a_character_s_boundary() {
    let long = format!("{}é", "x".repeat(MAX_PROGRAM_NAME - 1));
    let kept = kept(programs(&[(&long, 1), (&format!("{long}tail"), 3)]));
    let cut = "x".repeat(MAX_PROGRAM_NAME - 1);
    assert_eq!(kept, programs(&[(&cut, 3)]));
}

#[test]
fn merged_steps_keep_the_most_of_each_program() {
    let merged = merged(
        programs(&[("cargo", 1), ("rustc", 2)]),
        programs(&[("rustc", 4), ("cc", 1)]),
    );
    assert_eq!(merged, programs(&[("cargo", 1), ("cc", 1), ("rustc", 4)]));
}

#[test]
fn a_curve_names_the_programs_with_the_most_processes_in_a_step() {
    let steps: Vec<Programs> = (0..MAX_PROGRAMS + 2)
        .map(|n| programs(&[(&format!("p{n:03}"), n as u32)]))
        .collect();
    let named = named(steps.iter());
    assert_eq!(named.len(), MAX_PROGRAMS);
    assert!(
        !named.contains("p000") && !named.contains("p001"),
        "{named:?}"
    );
}
