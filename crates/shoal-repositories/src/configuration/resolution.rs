use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_core::{
    config::{Config, Effective, repo::ConfigLayers},
    fsutil::off_runtime,
    paths::Paths,
};

pub(super) fn recover_layers(
    config: &Config,
    layers: ConfigLayers,
) -> BoxFuture<'static, Result<ConfigLayers>> {
    read(config, layers, Config::recover_layers)
}

pub(super) fn settings(
    config: &Config,
    layers: ConfigLayers,
) -> BoxFuture<'static, Result<Effective>> {
    read(config, layers, Config::resolve)
}

pub(super) fn with_templates(
    config: &Config,
    layers: ConfigLayers,
    paths: &Paths,
) -> BoxFuture<'static, Result<Effective>> {
    let paths = paths.clone();
    read(config, layers, move |config, layers| {
        config.resolve_with_template_files(layers, &paths)
    })
}

fn read<T: Send + 'static>(
    config: &Config,
    layers: ConfigLayers,
    resolve: impl FnOnce(&Config, &ConfigLayers) -> Result<T> + Send + 'static,
) -> BoxFuture<'static, Result<T>> {
    let config = Box::new(Config::clone(config));
    let layers = Box::new(layers);
    Box::pin(async move {
        let result = off_runtime::run(move || resolve(&config, &layers).map(Box::new)).await?;
        Ok(*result)
    })
}
