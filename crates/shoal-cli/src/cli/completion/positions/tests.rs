use super::{super::tests::sample, *};

#[test]
fn every_positional_that_reads_selectors_completes_them() {
    let mut root = crate::cli::Cli::command();
    root.build();
    let mut open = vec![(Vec::<String>::new(), &root)];
    let mut missing = Vec::new();
    while let Some((path, command)) = open.pop() {
        let parent = path.iter().rev().nth(1).map_or("", String::as_str);
        let name = path.last().map_or("", String::as_str);
        for arg in command.get_positionals().filter(|arg| !arg.is_hide_set()) {
            let id = arg.get_id().as_str();
            let reads = |text: &str| reads(arg.get_value_parser(), text);
            let kinds: Vec<_> = (Kind::ALL.into_iter())
                .filter(|kind| reads(sample(*kind)))
                .collect();
            let free = ["word", "not/a selector"].into_iter().any(reads);
            let selectors = !kinds.is_empty() && !free;
            if selectors && completion_of(id, parent, name).is_none() {
                missing.push(format!("{} <{id}>: {kinds:?}", path.join(" ")));
            }
        }
        for child in command
            .get_subcommands()
            .filter(|child| !child.is_hide_set())
        {
            let path = path.iter().cloned().chain([child.get_name().to_owned()]);
            open.push((path.collect(), child));
        }
    }
    assert!(missing.is_empty(), "{missing:#?}");
}
