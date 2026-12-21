use std::path::Path;

use super::*;

fn paths() -> Paths {
    Paths::for_test(Path::new("/home/me"))
}

fn layers(inherit: bool, env: &[(&str, &str)]) -> Vec<(RexSource, PathBuf)> {
    let env: Environment = env.iter().copied().collect();
    (RexLayer::all(&paths(), inherit, &env).into_iter())
        .map(|layer| (layer.source, layer.path))
        .collect()
}

#[test]
fn the_machine_file_loads_last_over_the_shared_one() {
    let config = Config::path(&paths());
    assert_eq!(
        layers(false, &[("HOME", "/home/me")]),
        [
            (RexSource::Shared, config.with_file_name("shared/rex.lua")),
            (RexSource::Machine, config.with_file_name("rex.lua")),
        ]
    );
}

#[test]
fn the_personal_config_loads_first_where_rex_finds_it() {
    for (env, personal) in [
        (
            &[("HOME", "/home/me"), ("REX_CONFIG", "/keys/rex.lua")][..],
            "/keys/rex.lua",
        ),
        (
            &[("HOME", "/home/me"), ("XDG_CONFIG_HOME", "/xdg")],
            "/xdg/rex/init.lua",
        ),
        (
            &[
                ("HOME", "/home/me"),
                ("REX_CONFIG", ""),
                ("XDG_CONFIG_HOME", ""),
            ],
            "/home/me/.config/rex/init.lua",
        ),
    ] {
        let first = layers(true, env).remove(0);
        assert_eq!(first, (RexSource::Personal, personal.into()), "{env:?}");
    }
}
