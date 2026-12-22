use anyhow::Result;

use crate::config::{
    Config, Effective, modes, parse, recovery,
    repo::{self, ConfigLayers, RepoConfig},
    resolve::{GlobalLayer, Stack},
    template_directories,
};
use crate::paths::Paths;

use super::deduplicate;

struct ResolvedLayers {
    settings: Box<Effective>,
    repository: Box<ConfigLayers>,
    global: Box<[GlobalLayer; 2]>,
}

impl Config {
    pub fn resolve(&self, layers: &ConfigLayers) -> Result<Effective> {
        self.resolve_recovering(Box::new(self.global_layers()), layers)
            .map(|resolved| *resolved.settings)
    }

    pub fn resolve_with_template_files(
        &self,
        layers: &ConfigLayers,
        paths: &Paths,
    ) -> Result<Effective> {
        let mut global = Box::new(self.global_layers());
        let mut diagnostics = Vec::new();
        for (layer, directory) in global.iter_mut().zip(template_directories(paths)?) {
            layer.files =
                modes::fill_recovering(&mut layer.config, &[directory], &mut diagnostics)?;
        }
        let mut settings = *self.resolve_recovering(global, layers)?.settings;
        settings.diagnostics.extend(diagnostics);
        deduplicate(&mut settings.diagnostics);
        Ok(settings)
    }

    pub fn recover_layers(&self, layers: &ConfigLayers) -> Result<ConfigLayers> {
        self.resolve_recovering(Box::new(self.global_layers()), layers)
            .map(|resolved| *resolved.repository)
    }

    pub fn stack(&self, layers: &ConfigLayers) -> Result<Stack> {
        let resolved = self.resolve_recovering(Box::new(self.global_layers()), layers)?;
        Ok(Stack::over(*resolved.global, &resolved.repository)?
            .with_diagnostics(&resolved.settings.diagnostics))
    }

    fn resolve_recovering(
        &self,
        global: Box<[GlobalLayer; 2]>,
        layers: &ConfigLayers,
    ) -> Result<ResolvedLayers> {
        let mut resolved =
            match self.resolve_checked_layers(global.clone(), Box::new(layers.clone())) {
                Ok(resolved) => resolved,
                Err(_) => self.recover_resolved_layers(global, layers)?,
            };
        resolved.settings.diagnostics = self
            .diagnostics
            .iter()
            .chain(&resolved.repository.diagnostics)
            .cloned()
            .collect();
        deduplicate(&mut resolved.settings.diagnostics);
        Ok(resolved)
    }

    fn resolve_checked_layers(
        &self,
        global: Box<[GlobalLayer; 2]>,
        repository: Box<ConfigLayers>,
    ) -> Result<ResolvedLayers> {
        let settings = self.resolve_over(global.as_ref().clone(), &repository)?;
        let defines_rule = |rule: &str| {
            let key = format!("rules.{rule}.text");
            settings.rules.contains_key(rule)
                || global.iter().any(|layer| layer.files.contains_key(&key))
                || repository.worktree_template_files.contains_key(&key)
                || repository.local_template_files.contains_key(&key)
        };
        crate::config_error::at(
            &["modes"],
            modes::check_rules(&settings.modes, defines_rule),
        )?;
        Ok(ResolvedLayers {
            settings: Box::new(settings),
            repository,
            global,
        })
    }

    fn recover_resolved_layers(
        &self,
        global: Box<[GlobalLayer; 2]>,
        layers: &ConfigLayers,
    ) -> Result<ResolvedLayers> {
        let mut diagnostics = layers.diagnostics.clone();
        let mut sources = self.layer_sources(&global, layers)?;
        let mut resolved = recovery::recover(&mut sources, &mut diagnostics, |sources| {
            self.resolve_sources(sources, &global, layers)
        })?;
        resolved.repository.diagnostics = diagnostics;
        Ok(resolved)
    }

    fn resolve_sources(
        &self,
        sources: &[recovery::Source; 5],
        global: &[GlobalLayer; 2],
        layers: &ConfigLayers,
    ) -> Result<ResolvedLayers> {
        let mut global = Box::new(global.clone());
        for (layer, source) in global.iter_mut().zip(&sources[..2]) {
            layer.config = source.parse(global_repository)?;
        }
        let mut layers = Box::new(layers.clone());
        layers.worktree_file = sources[2].parse(repo::parse)?;
        layers.shared_repository = sources[3].parse(repo::parse)?;
        layers.local_config = sources[4].parse(repo::parse)?;
        self.resolve_checked_layers(global, layers)
    }

    fn layer_sources(
        &self,
        global: &[GlobalLayer; 2],
        layers: &ConfigLayers,
    ) -> Result<[recovery::Source; 5]> {
        Ok([
            recovery::Source::repository(
                self.global_files[0]
                    .clone()
                    .unwrap_or_else(|| "shared/config.toml".into()),
                &global[0].config,
            )?,
            recovery::Source::repository(
                self.global_files[1]
                    .clone()
                    .unwrap_or_else(|| "config.toml".into()),
                &global[1].config,
            )?,
            recovery::Source::repository(
                layers
                    .worktree_path
                    .clone()
                    .unwrap_or_else(|| ".shoal.toml".into()),
                &layers.worktree_file,
            )?,
            recovery::Source::repository(
                layers
                    .shared_path
                    .clone()
                    .unwrap_or_else(|| ".shoal/shared.toml".into()),
                &layers.shared_repository,
            )?,
            recovery::Source::repository(
                layers
                    .local_path
                    .clone()
                    .unwrap_or_else(|| ".shoal/config.toml".into()),
                &layers.local_config,
            )?,
        ])
    }
}

fn global_repository(text: &str) -> Result<RepoConfig> {
    let file = parse::global(text)?;
    file.repository.validate()?;
    Ok(file.repository)
}
