use mlua::{Function, Lua, Table};
use shoal_selectors::Refusal;

use super::*;

const NUMBERS: [&str; 8] = [
    "0",
    "007",
    "4294967295",
    "4294967296",
    "9007199254740993",
    "18446744073709551615",
    "18446744073709551616",
    "",
];

/// Texts that try every kind with every number, under every owner and
/// conversation, and malformed ones.
fn corpus() -> Vec<String> {
    let mut texts: Vec<String> = [
        "", "/", "t", "12", "s1a", "s-1", "S12", "space12", "x3", "/t1", "s1/", "s1//t2",
        "s1/s2/t3",
    ]
    .map(str::to_owned)
    .to_vec();
    let owners: Vec<String> = (Kind::ALL.iter())
        .flat_map(|kind| {
            ["1", "4294967296", "18446744073709551616"]
                .map(|number| format!("{}{number}", kind.prefix()))
        })
        .chain(["7", "s3/t2", "r1/pr2", "r1/i2", "r1/ci2", "t2", "pr2"].map(str::to_owned))
        .collect();
    for kind in Kind::ALL {
        for number in NUMBERS {
            let item = format!("{}{number}", kind.prefix());
            texts.extend(owners.iter().map(|owner| format!("{owner}/{item}")));
            texts.push(item);
        }
    }
    texts
}

/// The reason Lua gives for a text that Rust refuses with `refusal`; Lua
/// reports a misspelt prefix as one it does not know.
fn reason(refusal: &Refusal) -> String {
    let reason = match refusal {
        Refusal::Malformed(_) => "malformed",
        Refusal::TooLarge(_) => "too_large",
        Refusal::Prefix { .. } | Refusal::Spelling { .. } => "prefix",
        Refusal::NoKind { .. } => "no_kind",
        Refusal::Owner { .. } => "owner",
        Refusal::Chain(_) => "chain",
        Refusal::Within { .. } => "within",
        other => panic!("one selector's parser refuses no {other:?}"),
    };
    reason.to_owned()
}

#[test]
fn the_lua_parser_agrees_with_the_rust_parser() {
    let lua = Lua::new();
    let selectors: Table = lua.load(module(&rules())).eval().unwrap();
    let parse: Function = selectors.get("parse").unwrap();
    let format: Function = selectors.get("format").unwrap();

    let disagreements: Vec<String> = corpus()
        .into_iter()
        .filter_map(|text| {
            let rust = match Selector::parse(&text) {
                Ok(selector) => Ok((name(selector.kind()), selector.to_string())),
                Err(refusal) => Err(reason(&refusal)),
            };
            let (parsed, refused): (Option<Table>, Option<String>) =
                parse.call(text.as_str()).unwrap();
            let lua = match parsed {
                Some(reference) => {
                    let kind: String = reference.get("kind").unwrap();
                    Ok((kind, format.call::<String>(reference).unwrap()))
                }
                None => Err(refused.unwrap_or_default()),
            };
            (lua != rust).then(|| format!("{text}: Lua {lua:?}, Rust {rust:?}"))
        })
        .collect();

    assert!(disagreements.is_empty(), "{disagreements:#?}");
}

#[test]
fn a_thread_takes_a_narrower_number_than_an_issue_and_may_leave_out_its_space() {
    let rules = rules();
    let rule = |kind| rules.iter().find(|rule| rule.kind == kind).unwrap();

    assert_eq!(
        *rule(Kind::Thread),
        Rule {
            kind: Kind::Thread,
            max: u32::MAX.into(),
            owner_max: Some(u32::MAX.into()),
            relative: true,
        }
    );
    assert_eq!(
        (rule(Kind::Issue).max, rule(Kind::Post).relative),
        (u64::MAX, false)
    );
}
