use super::*;
use crate::config::{Config, repo::Settings};

fn resolve(text: &str) -> Result<Settings, String> {
    let paths = crate::paths::Paths::for_test(std::path::Path::new("/home"));
    Config::parse(text, &paths)
        .and_then(|config| config.global_settings())
        .map_err(|error| format!("{error:#}"))
}

fn needed(caches: Vec<NeededCache>) -> Vec<(String, String)> {
    (caches.into_iter())
        .map(|cache| (cache.name, cache.patience.to_string()))
        .collect()
}

const CACHES: &str = "[caches.dev]\nwarm = ['make']\n[caches.deps]\nwarm = ['fetch']\n";

#[test]
fn preparation_and_warmings_wait_always_and_commands_never_unless_they_say_otherwise() {
    let settings = resolve(&format!(
        "setup.caches = ['dev', {{ name = 'deps', patience = '30s' }}]\n\
         [commands]\n\
         test = {{ cmd = ['t'], caches = ['dev', {{ name = 'deps', patience = 'always' }}] }}\n\
         [caches.app]\nwarm = {{ cmd = ['a'], caches = ['dev', {{ name = 'deps', patience = '1m' }}] }}\n\
         {CACHES}"
    ))
    .unwrap();
    let pairs = |expected: [(&str, &str); 2]| expected.map(|(a, b)| (a.to_owned(), b.to_owned()));
    assert_eq!(
        needed(settings.worktree_caches()),
        pairs([("dev", "always"), ("deps", "30s")])
    );
    assert_eq!(
        needed(settings.command_caches("test")),
        pairs([("dev", "never"), ("deps", "always")])
    );
    assert_eq!(
        needed(settings.warming_caches("app")),
        pairs([("dev", "always"), ("deps", "1m")])
    );
    assert_eq!(needed(settings.command_caches("absent")), []);
}

#[test]
fn a_named_preset_cache_keeps_its_own_patience() {
    let settings = resolve(
        "[setup]\npresets = ['cargo', 'go']\n\
         caches = [{ name = 'preset.cargo-target', patience = 'never' }]\n",
    )
    .unwrap();
    assert_eq!(
        needed(settings.worktree_caches()),
        [
            ("preset.cargo-target".to_owned(), "never".to_owned()),
            ("preset.go".to_owned(), "always".to_owned())
        ]
    );
}

#[test]
fn requirements_name_defined_caches_once() {
    for (text, error) in [
        (
            "[commands]\ntest = { cmd = ['t'], caches = ['web'] }\n",
            "commands.test.caches names web, which no [caches.web] defines",
        ),
        (
            "[caches.app]\nwarm = { cmd = ['a'], caches = ['web'] }\n",
            "caches.app.warm.caches names web, which no [caches.web] defines",
        ),
        (
            "[commands]\ntest = { cmd = ['t'], caches = ['a', { name = 'a', patience = 'never' }] }\n\
             [caches.a]\n",
            "caches names a twice",
        ),
        (
            "setup.caches = [{ name = 'a', patience = 'soon' }]\n",
            "patience",
        ),
        (
            "setup.caches = [{ name = 'a', patience = '0s' }]\n",
            "patience",
        ),
        ("setup.caches = [{ patience = 'never' }]\n", "patience"),
        ("[caches.a]\nwarm = { cmd = ['a'], pause = false }\n", "cmd"),
    ] {
        let actual = resolve(text).map(drop).unwrap_err();
        assert!(actual.contains(error), "{text}: {actual}");
    }
}

#[test]
fn warmings_that_need_each_other_are_refused() {
    let cache = |name: &str, needs: &str| {
        format!("[caches.{name}]\nwarm = {{ cmd = ['{name}'], caches = [{needs}] }}\n")
    };
    let cycle = [cache("a", "'b'"), cache("b", "'c'"), cache("c", "'b'")].concat();
    let error = resolve(&cycle).map(drop).unwrap_err();
    assert!(error.contains("b needs c needs b"), "{error}");
    let own = resolve(&cache("a", "'a'")).map(drop).unwrap_err();
    assert!(own.contains("a needs a"), "{own}");
    let diamond = [
        cache("a", "'b', 'c'"),
        cache("b", "'d'"),
        cache("c", "'d'"),
        cache("d", ""),
    ];
    resolve(&diamond.concat()).unwrap();
}

#[test]
fn requirements_write_back_as_they_were_read() {
    let written = "caches = [\"dev\", { name = \"deps\", patience = \"30s\" }]";
    #[derive(Deserialize, Serialize, PartialEq, Debug)]
    struct Holder {
        caches: Vec<CacheRequirement>,
    }
    let read: Holder = toml::from_str(written).unwrap();
    let again: Holder = toml::from_str(&toml::to_string(&read).unwrap()).unwrap();
    assert_eq!(read, again);
    assert_eq!(read.caches[0].patience, None);
}

#[test]
fn worktrees_take_the_caches_they_start_from_and_those_commands_need() {
    let settings = resolve(
        "setup.caches = ['dev']\n\
         [commands]\ntest = { cmd = ['t'], caches = ['deps'] }\n\
         [caches.dev]\nwarm = ['make']\n[caches.deps]\nwarm = ['fetch']\n\
         [caches.release]\nwarm = ['release']\n",
    )
    .unwrap();
    let taken = ["dev", "deps", "release"].map(|name| settings.worktrees_take(name));
    assert_eq!(taken, [true, true, false]);
}
