use super::{Group, score};
use crate::{
    Msg,
    fixtures::{model_with, named, space, workspace},
    views::palette::items,
};

#[test]
fn a_query_matches_its_characters_in_order() {
    assert!(score("nt", "new thread").is_some());
    assert!(score("tn", "new thread").is_none());
    assert_eq!(score("", "anything"), Some(0));
}

#[test]
fn consecutive_characters_and_word_starts_score_higher() {
    let together = score("set", "settings").unwrap();
    let apart = score("set", "show test").unwrap();
    assert!(together > apart, "{together} > {apart}");
    let at_word = score("t", "new thread").unwrap();
    let inside = score("t", "settings").unwrap();
    assert!(at_word > inside, "{at_word} > {inside}");
}

#[test]
fn the_palette_lists_matching_commands_then_threads_with_one_selected() {
    let mut model = model_with(vec![
        space(named(workspace("w1", 1, "cache", 0), "Fix the cache")),
        space(named(workspace("w2", 2, "docs", 0), "Write docs")),
    ]);
    model.update(Msg::OpenPalette);
    model.update(Msg::FilterPalette("cache".to_owned()));
    let found = items(&model);
    let titles: Vec<_> = found
        .iter()
        .map(|item| (item.group, item.title.as_str()))
        .collect();
    assert_eq!(titles, [(Group::Threads, "#1 Fix the cache")]);
    model.update(Msg::FilterPalette(String::new()));
    model.update(Msg::MovePalette(1));
    let found = items(&model);
    assert_eq!(found[0].group, Group::Commands);
    assert!(found[1].selected && !found[0].selected);
    model.update(Msg::MovePalette(100));
    assert!(items(&model).last().unwrap().selected);
}

#[test]
fn the_palette_runs_its_shown_selection_after_its_list_shrinks() {
    let mut model = model_with(vec![
        space(named(workspace("w1", 1, "cache", 0), "Fix the cache")),
        space(named(workspace("w2", 2, "docs", 0), "Write docs")),
    ]);
    model.update(Msg::OpenPalette);
    model.update(Msg::FilterPalette("#".to_owned()));
    model.update(Msg::MovePalette(1));
    let removed =
        shoal_protocol::subscriptions::Update::Removed(space(workspace("w2", 2, "docs", 0)).key());
    model.update(Msg::Records {
        source: crate::replica::Source::local(),
        update: removed,
        at: crate::fixtures::at(crate::fixtures::NOW),
    });
    let shown: Vec<_> = items(&model)
        .into_iter()
        .filter(|item| item.selected)
        .collect();
    assert!(matches!(&shown[..], [item] if matches!(&item.action.msg, Msg::SelectSpace(_))));
    model.update(Msg::RunPalette);
    assert_eq!(
        model
            .ui
            .selected_space()
            .map(ToString::to_string)
            .as_deref(),
        Some("w1")
    );
}
