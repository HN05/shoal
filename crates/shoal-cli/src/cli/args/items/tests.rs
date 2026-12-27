use clap::{CommandFactory, Parser};

use super::*;

#[derive(Parser)]
struct Command {
    #[command(flatten)]
    items: ItemArgs,
}

fn word(args: &[&str]) -> Result<Option<ItemWord>> {
    let command = Command::try_parse_from(std::iter::once("view").chain(args.iter().copied()))?;
    Ok(command.items.item)
}

fn named(text: &str) -> NamedItem {
    match word(&[text]).unwrap() {
        Some(ItemWord::Item(item)) => item,
        other => panic!("{text} named {other:?}"),
    }
}

#[test]
fn a_selector_names_its_item_and_kind() {
    let pull = named("pr505");
    assert_eq!(
        (pull.kind, pull.input),
        (LinkKind::Pr, ItemInput::Number(505))
    );
    assert_eq!(named("ci2765").kind, LinkKind::Ci);
    let other = named("r12/i4");
    assert_eq!(other.repository, Some(RepositoryNumber::new(12)));
    assert_eq!(other.selector().unwrap().to_string(), "r12/i4");
}

#[test]
fn a_bare_number_or_a_kind_word_before_it_is_refused() {
    for refused in [&["505"][..], &["#505"], &["pr", "505"], &["issue"], &["0x"]] {
        assert!(word(refused).is_err(), "{refused:?}");
    }
}

#[test]
fn a_prefix_alone_selects_the_linked_items_of_its_kind() {
    assert_eq!(word(&["pr"]).unwrap(), Some(ItemWord::Kind(LinkKind::Pr)));
    assert_eq!(word(&["i"]).unwrap(), Some(ItemWord::Kind(LinkKind::Issue)));
    assert_eq!(word(&[]).unwrap(), None);
}

#[test]
fn a_url_gives_its_kind() {
    let run = "https://forge.example/team/repo/actions/runs/2765/jobs/1";
    assert_eq!(named(run).kind, LinkKind::Ci);
    let pull = "https://code.corp.example/group/sub/project/-/merge_requests/3";
    assert_eq!(named(pull).kind, LinkKind::Pr);
}

#[test]
fn view_takes_threads_and_reviews_beside_items() {
    let view = ItemWords::viewed();
    assert!(matches!(view.word("s3/t2"), Ok(ItemWord::Thread(_))));
    assert_eq!(view.word("review").unwrap(), ItemWord::Review(None));
    for review in ["review2", "s3/review2"] {
        let word = view.word(review).unwrap();
        assert_eq!(word, ItemWord::Review(Selector::parse(review).ok()));
    }
    assert!(ItemWords::items().word("s3/t2").is_err());
    assert!(ItemWords::items().word("review").is_err());
}

#[test]
fn view_shows_paths_through_other_kinds_sets_sections_and_properties() {
    let view = ItemWords::viewed();
    let shown = |text: &str| match view.word(text) {
        Ok(ItemWord::Labels(target)) => {
            target.map_or_else(|| "labels".into(), |path| format!("{path}/labels"))
        }
        Ok(ItemWord::Paths(paths)) => paths
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(" "),
        other => panic!("{text} named {other:?}"),
    };
    for text in [
        "s12",
        "m1",
        "r12",
        "a7",
        "s.",
        "pr42/diff",
        "s12/progress",
        "s:blocked/pr",
        "pr:failing",
        "labels",
        "m/labels",
        "s42/labels",
        "r12/labels",
        "r:ios/s/labels",
    ] {
        assert_eq!(shown(text), text);
    }
    assert_eq!(shown("m/name,state"), "m/name m/state");
    for entry in ["r3/branches/feature/labels", "s12/files/labels"] {
        let word = view.word(entry);
        assert!(matches!(word, Ok(ItemWord::Paths(_))), "{entry}: {word:?}");
    }
    assert!(matches!(view.word("pr42"), Ok(ItemWord::Item(_))));
    assert!(matches!(view.word("pr"), Ok(ItemWord::Kind(LinkKind::Pr))));
    let refused = view.word("s12/progres").unwrap_err().to_string();
    assert!(refused.contains("a space holds no `progres`"), "{refused}");
    let refused = view.word("r12/labels/bug").unwrap_err().to_string();
    assert!(
        refused.contains("a repository holds no `labels`"),
        "{refused}"
    );
    let refused = view.word("s:-done[priority>80]").unwrap_err().to_string();
    assert!(refused.contains("'s[!done & priority>80]'"), "{refused}");
    assert!(ItemWords::items().word("s12/progress").is_err());
}

#[test]
fn a_pr_position_takes_a_bare_number_as_a_pr() {
    let prs = ItemWords::prs();
    assert!(matches!(prs.word("12"), Ok(ItemWord::Item(item)) if item.kind == LinkKind::Pr));
    assert!(prs.word("i12").is_err());
}

#[test]
fn each_command_offers_only_the_kinds_it_takes() {
    let offered = |name: &str| {
        let command = crate::cli::Cli::command();
        let mut command = command.find_subcommand(name).unwrap().clone();
        command.build();
        let arg = (command.get_arguments())
            .find(|arg| arg.get_id() == "item")
            .unwrap();
        (arg.get_possible_values().iter())
            .map(|value| value.get_name().to_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(offered("ready"), ["i", "pr", "ci"]);
    assert_eq!(offered("watch"), ["i", "pr", "ci", "review"]);
    assert_eq!(offered("view"), ["i", "pr", "ci", "review"]);
}

#[test]
fn pr_dot_names_the_current_pr_and_a_current_of_no_item_kind_is_refused() {
    assert_eq!(
        word(&["pr."]).unwrap(),
        Some(ItemWord::Current(Current::Pr))
    );
    for refused in [".", "s.", "i."] {
        let error = word(&[refused]).unwrap_err().to_string();
        assert!(
            error.contains(&format!("`{refused}`")),
            "{refused}: {error}"
        );
    }
}

#[derive(Parser)]
struct View {
    #[command(flatten)]
    view: ViewArgs,
}

#[test]
fn a_pick_shows_one_entity_so_it_takes_no_layout_or_page() {
    let picks = |args: &[&str]| {
        let args = ["view", "--pick"].iter().chain(args).copied();
        View::try_parse_from(args).map(|parsed| parsed.view.pick)
    };
    assert!(picks(&[]).unwrap());
    assert!(picks(&["m", "--no-comments"]).unwrap());
    for refused in [
        &["--full"][..],
        &["--summary"],
        &["--web"],
        &["--limit", "3"],
    ] {
        assert!(picks(refused).is_err(), "{refused:?}");
    }
}

#[test]
fn a_view_is_summarized_or_full_but_not_both() {
    use shoal_protocol::view_rows::Layout;
    let layout = |args: &[&str]| {
        let args = ["view", "s21/pr"].iter().chain(args).copied();
        View::try_parse_from(args).map(|parsed| parsed.view.layout.layout())
    };
    assert_eq!(layout(&[]).unwrap(), Layout::Fitting);
    assert_eq!(layout(&["--summary"]).unwrap(), Layout::Summary);
    assert_eq!(layout(&["--full"]).unwrap(), Layout::Full);
    assert!(layout(&["--summary", "--full"]).is_err());
}

#[derive(Parser)]
struct Items {
    #[command(subcommand)]
    command: ItemsCommand,
}

fn watching(args: &[&str]) -> Result<ItemsCommand, clap::Error> {
    Items::try_parse_from(std::iter::once("shoal").chain(args.iter().copied()))
        .map(|items| items.command)
}

#[test]
fn watch_saves_the_paths_it_is_given_with_the_changes_to_tell() {
    let save = ["watch", "m:offline", "s12/progress,blockers", "--save"];
    let ItemsCommand::Watch(watch) = watching(&save).unwrap() else {
        panic!("a watch");
    };
    assert!(watch.save && watch.on.is_empty());
    assert!(matches!(watch.items.item, Some(ItemWord::Paths(paths)) if paths.len() == 1));
    let more: Vec<String> = (watch.more.iter())
        .flat_map(|more| more.0.iter().map(ToString::to_string))
        .collect();
    assert_eq!(more, ["s12/progress", "s12/blockers"]);

    let ItemsCommand::Watch(watch) =
        watching(&["watch", "pr42", "--save", "--on", "added,removed"]).unwrap()
    else {
        panic!("a watch");
    };
    assert_eq!(watch.on, [WatchedChange::Added, WatchedChange::Removed]);
}

#[test]
fn only_a_saved_watch_takes_changes_or_several_paths() {
    for refused in [
        &["watch", "pr42", "--on", "added"][..],
        &["watch", "pr42", "s3"],
        &["watch", "--save"],
        &["watch", "pr42", "--save", "--on", "moved"],
        &["watch", "pr42", "--save", "--timeout", "60"],
        &["unwatch"],
    ] {
        assert!(watching(refused).is_err(), "{refused:?}");
    }
}

#[test]
fn unwatch_takes_any_path_and_view_lists_the_watches() {
    let ItemsCommand::Unwatch(unwatch) = watching(&["unwatch", "s21/pr", "pr42"]).unwrap() else {
        panic!("an unwatch");
    };
    assert!(matches!(unwatch.items.item, Some(ItemWord::Paths(_))));
    assert_eq!(unwatch.more.len(), 1);
    let word = ItemWords::viewed().word("watches");
    assert_eq!(word.unwrap(), ItemWord::Watches);
    assert!(ItemWords::watched().word("watches").is_err());
}
