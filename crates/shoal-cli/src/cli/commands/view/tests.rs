use super::*;

fn reaction(content: &str, count: u64, reacted: bool) -> Reaction {
    Reaction {
        content: content.into(),
        count,
        reacted,
    }
}

#[test]
fn reactions_show_emoji_where_the_terminal_allows_and_names_otherwise() {
    let reactions = [
        reaction("+1", 2, true),
        reaction("heart", 1, false),
        reaction("party_parrot", 1, false),
    ];
    assert_eq!(
        reactions_text(&reactions, true),
        "👍 2 (you), ❤️ 1, party_parrot 1"
    );
    assert_eq!(
        reactions_text(&reactions, false),
        "+1 2 (you), heart 1, party_parrot 1"
    );
}

#[test]
fn an_issue_names_each_other_worker_with_its_machine_and_prs() {
    let worker = |id: &str, number: Option<u32>, machine: Option<&str>, prs: &[&str]| Worker {
        id: id.to_owned().into(),
        number: number.map(Into::into),
        name: id.parse().unwrap(),
        machine: machine.map(str::to_owned),
        prs: prs.iter().map(|pr| pr.parse().unwrap()).collect(),
    };
    let pr = "https://git.example.com/owner/repo/pulls/16";
    let workers = [
        worker("fix-login", Some(12), Some("Desktop"), &[pr]),
        worker("try-login", None, None, &[]),
    ];

    let lines = worker_lines(&workers);
    let printed = lines.join("\n");

    assert_eq!(lines.len(), 2, "{printed}");
    assert!(
        lines[0].contains("12 \"fix-login\" on Desktop"),
        "{printed}"
    );
    assert!(lines[0].contains(pr), "{printed}");
    assert!(lines[1].contains("\"try-login\""), "{printed}");
    assert!(!lines[1].contains(" on "), "{printed}");
}
