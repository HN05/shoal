use clap::{Arg, CommandFactory, builder::PossibleValuesParser};

use super::closed;
use crate::cli::Cli;

#[test]
fn listed_values_are_closed_only_where_the_parser_takes_no_other() {
    let listed = Arg::new("state").value_parser(PossibleValuesParser::new(["open", "closed"]));
    assert!(closed(&listed, "open"));
    let mut root = Cli::command();
    root.build();
    let view = root.find_subcommand("view").expect("shoal view");
    let item = (view.get_arguments())
        .find(|arg| arg.get_id() == "item")
        .expect("view's item");
    assert!(
        !closed(item, "ci"),
        "a selector's kinds list only its prefixes"
    );
}
