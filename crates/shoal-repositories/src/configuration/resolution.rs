use anyhow::Result;
use shoal_core::{
    config::{Config, Effective, repo::ConfigLayers},
    fsutil::off_runtime,
    paths::Paths,
};

pub(super) async fn recover_layers(config: &Config, layers: ConfigLayers) -> Result<ConfigLayers> {
    read(config, layers, Config::recover_layers).await
}

pub(super) async fn settings(config: &Config, layers: ConfigLayers) -> Result<Effective> {
    read(config, layers, Config::resolve).await
}

pub(super) async fn with_templates(
    config: &Config,
    layers: ConfigLayers,
    paths: &Paths,
) -> Result<Effective> {
    let paths = paths.clone();
    read(config, layers, move |config, layers| {
        config.resolve_with_template_files(layers, &paths)
    })
    .await
}

async fn read<T: Send + 'static>(
    config: &Config,
    layers: ConfigLayers,
    resolve: impl FnOnce(&Config, &ConfigLayers) -> Result<T> + Send + 'static,
) -> Result<T> {
    let config = Box::new(Config::clone(config));
    let layers = Box::new(layers);
    let result = off_runtime::run(move || resolve(&config, &layers).map(Box::new)).await?;
    Ok(*result)
}
