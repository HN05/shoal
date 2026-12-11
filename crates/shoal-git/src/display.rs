use std::path::Path;

use anyhow::Result;

use super::run;

pub async fn colors_diff(dir: &Path, terminal: bool) -> Result<bool> {
    let terminal = if terminal { "true" } else { "false" };
    let answer = run(dir, &["config", "--get-colorbool", "color.diff", terminal]).await?;
    Ok(answer.trim() == "true")
}

pub async fn diff_pager(dir: &Path, env: &crate::env::Environment) -> Result<Option<String>> {
    let pager = match diff_paging(dir).await? {
        Paging::Off => return Ok(None),
        Paging::Command(command) if !env.is_set("GIT_PAGER") => command,
        _ => run(dir, &["var", "GIT_PAGER"]).await?.trim().to_owned(),
    };
    Ok((!pager.is_empty() && pager != "cat").then_some(pager))
}

enum Paging {
    Default,
    Off,
    Command(String),
}

async fn diff_paging(dir: &Path) -> Result<Paging> {
    const KEY: &str = "pager.diff";
    let mut setting = super::command(dir);
    setting.args(["config", "--get", KEY]);
    let Some(setting) = super::output_unless(setting, 1).await? else {
        return Ok(Paging::Default);
    };
    let boolean = run(dir, &["config", "--type=bool", "--get", KEY]).await;
    Ok(match boolean {
        Ok(boolean) if boolean.trim() == "false" => Paging::Off,
        Ok(_) => Paging::Default,
        Err(_) => Paging::Command(setting.trim_end_matches('\n').to_owned()),
    })
}

#[cfg(test)]
mod tests;
