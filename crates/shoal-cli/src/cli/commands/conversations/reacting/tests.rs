use super::*;
use crate::cli::args::conversations::conversation_arg;

fn reacting(post: &str, space: Option<&str>, reaction: &str) -> Result<Reacted> {
    let space = space.map(SpaceArg::parse).transpose()?;
    let post = conversation_arg(post).map_err(anyhow::Error::msg)?;
    reacted(post, space, reaction)
}

#[test]
fn a_thread_post_takes_shoal_s_reactions_and_an_item_names_its_description() -> Result<()> {
    let thread = reacting("s3/t2/post3", None, "+1")?;
    let Reacted::ThreadPost {
        thread,
        post: 3,
        reaction: ReactionName::PlusOne,
    } = thread
    else {
        panic!("s3/t2/post3 +1 did not react to a thread's post: {thread:?}");
    };
    assert_eq!(thread.to_string(), "s3/t2");
    for (input, expected) in [("pr8", 1), ("pr8/post5", 5)] {
        let item = reacting(input, Some("s4"), "custom")?;
        let Reacted::ItemPost {
            item,
            space: Some(_),
            post,
        } = item
        else {
            panic!("{input} did not react to a PR's post: {item:?}");
        };
        assert_eq!((named(&item), post), ("pr8".into(), expected));
    }
    Ok(())
}

#[test]
fn react_refuses_a_whole_thread_a_space_beside_its_post_and_a_forge_s_own_reaction() {
    for (post, space, reaction, expected) in [
        ("t2", None, "+1", "such as t2/post2"),
        ("s3/t2/post3", Some("s4"), "+1", "names its space"),
        ("t2/post3", None, "custom", "not custom"),
    ] {
        let refused = match reacting(post, space, reaction) {
            Ok(reacted) => panic!("react was not refused: {reacted:?}"),
            Err(refused) => refused.to_string(),
        };
        assert!(refused.contains(expected), "{refused}");
    }
}
