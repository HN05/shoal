use clap::Parser;

use super::*;

/// `shoal rename`'s arguments, as its command takes them.
#[derive(Parser)]
#[command(allow_missing_positional = true)]
struct Rename {
    #[command(flatten)]
    args: RenameArgs,
}

fn asked_of(args: &[&str]) -> Result<Asked> {
    let parsed = Rename::try_parse_from(["rename"].iter().chain(args))?;
    asked(parsed.args)
}

fn item(text: &str) -> Option<SpaceArg> {
    Some(SpaceArg::parse(text).unwrap())
}

#[test]
fn a_flag_names_the_space_a_name_or_a_request_is_for() -> Result<()> {
    const PR: &str = "https://git.example.com/owner/repo/pulls/21";
    assert_eq!(
        asked_of(&["--pr", PR, "Fix login"])?,
        Asked::Rename {
            space: item(PR),
            name: "Fix login".into()
        }
    );
    assert_eq!(
        asked_of(&["--request", "--pr", PR])?,
        Asked::Request(item(PR))
    );
    assert_eq!(asked_of(&["--request", "3"])?, Asked::Request(item("3")));
    assert_eq!(asked_of(&[])?, Asked::Pick(None));
    assert_eq!(asked_of(&["--pr", PR])?, Asked::Pick(item(PR)));
    Ok(())
}

#[test]
fn a_flag_beside_the_space_a_request_names_is_refused() {
    assert!(asked_of(&["--request", "--pr", "21", "3"]).is_err());
}
