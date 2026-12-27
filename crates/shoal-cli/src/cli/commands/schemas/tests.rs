use super::*;

fn schemas(text: &str) -> PathSchemas {
    let paths = Path::parse_all(text).unwrap();
    let schemas = (paths.iter())
        .map(|path| with_commands(Schema::of(path, path.kind().unwrap()), &path.to_string()))
        .collect();
    PathSchemas { schemas }
}

fn commands(text: &str) -> Vec<String> {
    let mut shown = schemas(text).schemas;
    let commands = shown.remove(0).commands;
    commands.into_iter().map(|each| each.command).collect()
}

fn takes(text: &str, command: &str) -> bool {
    commands(text).iter().any(|each| each == command)
}

#[test]
fn a_command_is_listed_for_the_paths_its_argument_takes() {
    for (text, command) in [
        ("s12", "view"),
        ("s12", "rm"),
        ("m1/s:done", "rm"),
        ("s12", "send"),
        ("s12/s", "send"),
        ("pr42/post5", "send"),
        ("s12", "review request"),
        ("r12/pr42", "merge"),
        ("pr42", "watch"),
        ("s3/ap4", "approvals"),
        ("r2", "repo config"),
        ("m1/memory/free", "view"),
        ("m1/memory/free", "watch"),
        ("m1/memory/free", "unwatch"),
        ("m1", "network revoke"),
        ("m1", "network rename"),
        ("s12/files/notes.md", "view"),
        ("s12/resources/devices/tests", "view"),
        ("s12/ports/web/number", "view"),
    ] {
        assert!(
            takes(text, command),
            "{command} {text}: {:?}",
            commands(text)
        );
    }
    for (text, command) in [
        ("m1", "rm"),
        ("s12/progress", "rm"),
        ("r12/pr", "merge"),
        ("r12/pr", "send"),
        ("s3/t2/post1", "send"),
        ("m", "network revoke"),
        ("i42", "merge"),
    ] {
        assert!(!takes(text, command), "{command} {text}");
    }
}

#[test]
fn a_current_machine_lists_no_command_that_takes_only_members() {
    for text in [".", "m."] {
        let schema = Schema::of_entity(text.to_owned(), Kind::Machine);
        let commands = with_commands(schema, text).commands;
        let has = |command: &str| commands.iter().any(|each| each.command == command);
        assert!(has("view"), "{text}");
        assert!(!has("network revoke") && !has("network rename"), "{text}");
    }
}

#[test]
fn an_item_s_url_lists_the_commands_that_take_the_url() {
    let commands = |url: &str| {
        let Named::Entity {
            text,
            kind,
            argument,
        } = named(Some(url.parse().unwrap())).unwrap()
        else {
            panic!("{url} is a path");
        };
        let shown = with_commands(Schema::of_entity(text, kind), &argument);
        let commands = shown.commands.into_iter().map(|each| each.command);
        commands.collect::<Vec<_>>()
    };
    let has = |of: &[String], command: &str| of.iter().any(|each| each == command);
    let pull = commands("https://forge.example/team/app/pulls/42");
    for command in ["view", "merge", "review request", "rm", "diff"] {
        assert!(has(&pull, command), "{command}: {pull:?}");
    }
    let issue = commands("https://forge.example/team/app/issues/42");
    assert!(has(&issue, "rm"), "{issue:?}");
    for command in ["merge", "review request"] {
        assert!(!has(&issue, command), "{command}: {issue:?}");
    }
    let run = commands("https://forge.example/team/app/actions/runs/42");
    assert!(has(&run, "view") && !has(&run, "rm"), "{run:?}");
}

#[test]
fn every_listed_command_declares_its_effect() {
    for text in [
        "s12",
        "m1",
        "r12",
        "a7",
        "i42",
        "pr42",
        "ci7",
        "s3/t2",
        "s3/ap4",
        "pr42/post5",
        "s3/review2",
        "s",
        "m",
        "r12/pr",
        "m1/name",
        "s12/files",
        "s12/files/a",
    ] {
        let path: Path = Path::parse_all(text).unwrap().remove(0);
        let kind = path.kind().unwrap();
        let set = matches!(path.entities, Entities::Query(Query::Set(_)));
        let taking = commands_taking(
            text,
            kind,
            set && path.member.is_none(),
            path.member.is_some(),
        );
        assert!(!taking.is_empty(), "{text}");
        for command in taking {
            assert!(effect_of(&command).is_some(), "{text}: {command:?}");
        }
    }
    let shown = schemas("s12").schemas.remove(0).commands;
    let effect = |command: &str| {
        (shown.iter())
            .find(|each| each.command == command)
            .map(|each| each.effect)
    };
    assert_eq!(effect("view"), Some(Effect::Read));
    assert_eq!(effect("rm"), Some(Effect::Action));
}

#[test]
fn text_and_json_describe_the_same_paths() {
    for text in [
        "m",
        "s12",
        "r12/pr:draft",
        "m1/name,state",
        "s12/files",
        "pr42/checks",
    ] {
        let shown = schemas(text);
        let printed = lines(&shown, Palette::stdout(true)).join("\n");
        let json = serde_json::to_value(&shown).unwrap();
        let read: PathSchemas = serde_json::from_value(json.clone()).unwrap();
        assert_eq!(read, shown);
        let mut named = Vec::new();
        appended(&json, &mut named);
        for name in named {
            assert!(printed.contains(&name), "{text} omits {name}:\n{printed}");
        }
    }
}

/// Each relative path, filter, condition, unit and command `json` holds.
fn appended(json: &serde_json::Value, named: &mut Vec<String>) {
    use serde_json::Value;
    match json {
        Value::Object(fields) => {
            for (key, value) in fields {
                match value {
                    Value::String(text)
                        if matches!(key.as_str(), "path" | "condition" | "command" | "entry") =>
                    {
                        named.push(text.clone());
                    }
                    Value::Array(texts) if key == "filters" => {
                        named.extend(texts.iter().filter_map(Value::as_str).map(str::to_owned));
                    }
                    value => appended(value, named),
                }
            }
        }
        Value::Array(values) => values.iter().for_each(|value| appended(value, named)),
        _ => {}
    }
}

#[test]
fn a_property_prints_its_units_operators_and_condition() {
    let printed = lines(&schemas("m2/memory/free"), Palette::stdout(true));
    assert_eq!(printed[0], "m2/memory/free  machine property, size");
    let printed = printed.join("\n");
    assert!(printed.contains("= != < <= > >="), "{printed}");
    assert!(printed.contains("GiB, MiB"), "{printed}");
    assert!(printed.contains("'m[memory/free<10GiB]'"), "{printed}");
}

#[test]
fn an_item_argument_of_any_spelling_names_what_it_describes() {
    let text = |word: &str| match named(Some(word.parse().unwrap())).unwrap() {
        Named::Paths(paths) => paths[0].to_string(),
        Named::Entity { text, argument, .. } => format!("{text} as {argument}"),
    };
    assert_eq!(text("pr"), "pr");
    assert_eq!(text("r12/pr42"), "r12/pr42");
    assert_eq!(text("t2"), "t2");
    assert_eq!(text("s3/t2"), "s3/t2");
    assert_eq!(text("s3/review2"), "s3/review2");
    assert_eq!(text("pr."), "pr.");
    assert_eq!(text("review"), "review as s1/review1");
    let url = "https://forge.example/team/app/issues/42";
    assert_eq!(text(url), format!("{url} as {url}"));
    let none = named(None).err().unwrap().to_string();
    assert!(none.contains("m (machine)"), "{none}");
}
