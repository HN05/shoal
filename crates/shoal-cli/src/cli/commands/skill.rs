//! `shoal skill`, which prints Shoal's skill and needs no daemon,
//! repository or agent process, `shoal skill ls`, which asks the daemon
//! what it installed, and `add` and `rm`, which change a skill source.
use anyhow::Result;
use shoal_core::skills::SHOAL;
use shoal_protocol::{hub::MachineSelector, skills::SkillListing};

use crate::{
    cli::{
        args::integration::{SkillArgs, SkillLsArgs},
        context::{CommandContext, json_line},
        leaf::{Effect, LeafCommand},
        output::Palette,
    },
    client::output::skill::Skill,
    time::UnixTime,
};

mod change;
mod listing;

pub(super) use change::{add, remove};

impl LeafCommand for SkillArgs {
    const PATH: &'static [&'static str] = &["skill"];
    const EFFECT: Effect = Effect::Read;
    type Output = Skill;
}

impl LeafCommand for SkillLsArgs {
    const PATH: &'static [&'static str] = &["skill", "ls"];
    const EFFECT: Effect = Effect::Read;
    type Output = SkillListing;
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

pub(super) async fn list(ctx: &CommandContext<SkillLsArgs>, args: SkillLsArgs) -> Result<i32> {
    let machine = args.machine.and_then(MachineSelector::named);
    let listing = crate::client::skills::list(&ctx.paths, machine).await?;
    let lines = listing::lines(&listing, Palette::stdout(ctx.json), UnixTime::now());
    ctx.show(listing, |_| {
        for line in &lines {
            outln!("{line}");
        }
    })?;
    Ok(0)
}
