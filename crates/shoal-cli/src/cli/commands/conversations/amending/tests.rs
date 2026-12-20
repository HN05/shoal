use super::*;
use crate::cli::args::conversations::conversation_arg;

fn amended(
    post: &str,
    space: Option<&str>,
    text: Option<&str>,
    attach: &[&str],
) -> Result<Amendment> {
    let space = space.map(SpaceArg::parse).transpose()?;
    let post = conversation_arg(post).map_err(anyhow::Error::msg)?;
    let files = AttachArgs {
        attach: attach.iter().map(|path| (*path).to_owned()).collect(),
    };
    let body = BodyArgs {
        body: text.map(str::to_owned),
        body_file: None,
    };
    amendment(post, space, body, &files)
}

fn refusal(amendment: Result<Amendment>) -> String {
    match amendment {
        Ok(amendment) => panic!("amend was not refused: {amendment:?}"),
        Err(refused) => refused.to_string(),
    }
}

#[test]
fn a_thread_post_takes_text_and_an_item_comment_takes_files() -> Result<()> {
    let thread = amended("s3/t2/post3", None, Some("Use 8081"), &[])?;
    let Amendment::ThreadPost {
        thread,
        post: 3,
        body,
    } = thread
    else {
        panic!("s3/t2/post3 did not amend a thread's post: {thread:?}");
    };
    assert_eq!(
        (thread.to_string(), body.body.as_deref()),
        ("s3/t2".into(), Some("Use 8081"))
    );
    let comment = amended("pr8/post5", Some("s4"), None, &["shot.png"])?;
    let Amendment::ItemPost {
        item,
        space: Some(_),
        post: 5,
        body: BodyArgs { body: None, .. },
    } = comment
    else {
        panic!("pr8/post5 did not amend a PR's comment: {comment:?}");
    };
    assert_eq!(named(&item), "pr8");
    Ok(())
}

#[test]
fn amend_refuses_whole_conversations_and_options_of_the_other_post_kind() {
    for (post, space, text, attach, expected) in [
        ("t2", None, Some("x"), &[][..], "such as t2/post2"),
        ("i4", None, Some("x"), &[], "shoal issue edit --body"),
        ("s3/t2/post3", Some("s4"), Some("x"), &[], "names its space"),
        (
            "t2/post3",
            None,
            Some("x"),
            &["shot.png"][..],
            "keeps its files",
        ),
        ("t2/post3", None, None, &[], "new text"),
    ] {
        let refused = refusal(amended(post, space, text, attach));
        assert!(refused.contains(expected), "{refused}");
    }
}
