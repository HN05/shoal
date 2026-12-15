use anyhow::Result;

mod layers;

use super::{Config, Shared, modes, parse, recovery, template_directories};
use crate::paths::Paths;

impl Config {
    pub fn load(paths: &Paths) -> Result<Self> {
        Shared::migrate(paths)?;
        let mut diagnostics = Vec::new();
        let mut sources = [
            recovery::Source::read_global(Shared::path(paths), &mut diagnostics)?,
            recovery::Source::read_global(Self::path(paths), &mut diagnostics)?,
        ];
        let signing_secrets = sources[0]
            .signing_secrets
            .clone()
            .combine(sources[1].signing_secrets.clone());
        let (mut config, template_diagnostics) =
            recovery::recover(&mut sources, &mut diagnostics, |sources| {
                let shared = sources[0].parse(|text| {
                    let file = parse::shared(text)?;
                    file.repository.validate()?;
                    Ok(Shared {
                        machine: file.machine,
                        repository: file.repository,
                    })
                })?;
                let own = sources[1].parse(|text| {
                    let file = parse::global(text)?;
                    file.repository.validate()?;
                    Ok(file)
                })?;
                let mut template_diagnostics = Vec::new();
                let config =
                    Self::checked_with(&shared, Some(own), paths, |config, directories| {
                        modes::fill_recovering(config, directories, &mut template_diagnostics)
                    })?;
                Ok((config, template_diagnostics))
            })?;
        diagnostics.extend(template_diagnostics);
        config.global_files = [Some(Shared::path(paths)), Some(Self::path(paths))];
        config.diagnostics = diagnostics;
        config.signing_secrets = signing_secrets;
        Ok(config)
    }

    pub fn load_with_templates(paths: &Paths) -> Result<Self> {
        let mut config = Self::load(paths)?;
        let [shared, own] = template_directories(paths)?;
        config.shared_template_files =
            modes::fill_recovering(&mut config.shared, &[shared], &mut config.diagnostics)?;
        config.template_files =
            modes::fill_recovering(&mut config.repository, &[own], &mut config.diagnostics)?;
        deduplicate(&mut config.diagnostics);
        Ok(config)
    }
}

fn deduplicate(diagnostics: &mut Vec<recovery::Diagnostic>) {
    let mut unique = Vec::new();
    for diagnostic in diagnostics.drain(..) {
        if !unique.contains(&diagnostic) {
            unique.push(diagnostic);
        }
    }
    *diagnostics = unique;
}
