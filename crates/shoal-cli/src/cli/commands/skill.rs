//! `shoal skill`, which prints Shoal's skill. It needs no daemon, repository
//! or agent process.
use anyhow::Result;

use crate::{
    cli::{args::integration::SkillArgs, context::json_line, leaf::LeafCommand},
    client::output::skill::Skill,
};

impl LeafCommand for SkillArgs {
    const PATH: &'static [&'static str] = &["skill"];
    type Output = Skill;
}

/// What Shoal's commands do.
const SKILL: (&str, &str) = ("shoal", include_str!("skill/shoal.md"));

pub(super) fn run(json_output: bool) -> Result<i32> {
    if json_output {
        let skill = Skill {
            name: SKILL.0.to_owned(),
            skill: SKILL.1.to_owned(),
        };
        outln!("{}", json_line::<SkillArgs, _>(skill)?);
    } else {
        out!("{}", SKILL.1);
    }
    Ok(0)
}
