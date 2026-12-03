//! `shoal skill`, which prints Shoal's skill. It needs no daemon, repository
//! or agent process.
use anyhow::Result;
use shoal_core::skills::SHOAL;

use crate::{
    cli::{args::integration::SkillArgs, context::json_line, leaf::LeafCommand},
    client::output::skill::Skill,
};

impl LeafCommand for SkillArgs {
    const PATH: &'static [&'static str] = &["skill"];
    type Output = Skill;
}

pub(super) fn run(json_output: bool) -> Result<i32> {
    if json_output {
        let skill = Skill {
            name: SHOAL.name.to_owned(),
            skill: SHOAL.contents.to_owned(),
        };
        outln!("{}", json_line::<SkillArgs, _>(skill)?);
    } else {
        out!("{}", SHOAL.contents);
    }
    Ok(0)
}
