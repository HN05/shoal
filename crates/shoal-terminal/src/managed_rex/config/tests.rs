use std::fs;

use shoal_core::config::RexSource;

use super::*;
use crate::managed_rex::fixture;

fn layer(source: RexSource, path: &Path) -> RexLayer {
    RexLayer {
        source,
        path: path.to_owned(),
    }
}

/// Three layer directories below `root`, each with an entry file and a
/// `keys` module that binds keys of its own.
fn layers(root: &Path) -> Vec<RexLayer> {
    let sources = [
        (RexSource::Personal, "personal/init.lua", "cmd+1"),
        (RexSource::Shared, "shoal/shared/rex.lua", "cmd+2"),
        (RexSource::Machine, "shoal/rex.lua", "cmd+3"),
    ];
    let mut layers = Vec::new();
    for (source, file, key) in sources {
        let path = root.join(file);
        let directory = path.parent().unwrap();
        fs::create_dir_all(directory).unwrap();
        fs::write(&path, "require(\"keys\")\n").unwrap();
        let keys = format!("rex.bind(\"{key}\", \"window.new\")\n");
        fs::write(directory.join("keys.lua"), keys).unwrap();
        layers.push(layer(source, &path));
    }
    layers
}

/// The pinned Rex release, or None after saying why the test skips.
async fn pinned_binary(root: &Path) -> Result<Option<PathBuf>> {
    let archive = std::env::var_os("SHOAL_TEST_REX_ARCHIVE");
    let binary = fixture::disposable_binary(&root.join("rex"), archive.as_deref()).await?;
    if binary.is_none() {
        eprintln!("skipped: install Rex or set SHOAL_TEST_REX_ARCHIVE to the pinned archive");
    }
    Ok(binary)
}

async fn bindings(binary: &Path, root: &Path, entry: &Path) -> Result<u64> {
    let mut command = rex(binary, root);
    command.args(["config", "check", "--json"]).arg(entry);
    let output = Run::new(command).checked().await?;
    let report: serde_json::Value = serde_json::from_slice(&output.stdout)?;
    report["bindings"].as_u64().context("bindings")
}

#[test]
fn the_entry_quotes_each_path_as_a_lua_string() {
    let path = Path::new("/home/me \"quoted\"/back\\slash/caf\u{e9}/rex.lua");
    let text = entry(&[layer(RexSource::Machine, path)]).unwrap();
    assert!(
        text.ends_with(concat!(
            r#"layer("/home/me \"quoted\"/back\\slash/caf\195\169", "#,
            r#""/home/me \"quoted\"/back\\slash/caf\195\169/rex.lua")"#,
            "\n"
        )),
        "{text}"
    );
}

#[test]
fn a_directory_that_package_path_cannot_name_is_refused() {
    for path in ["/home/a;b/rex.lua", "/home/a?b/rex.lua"] {
        let error = entry(&[layer(RexSource::Shared, Path::new(path))]).unwrap_err();
        assert!(error.to_string().contains(path), "{error}");
    }
}

#[tokio::test]
async fn each_layer_loads_its_own_modules_of_a_shared_name() -> Result<()> {
    let root = tempfile::tempdir()?;
    let Some(binary) = pinned_binary(root.path()).await? else {
        return Ok(());
    };
    let mut layers = layers(root.path());
    layers.insert(
        0,
        layer(RexSource::Personal, &root.path().join("missing/init.lua")),
    );
    let state = root.path().join("state");
    let entry = write_entry(&state.join("rex"), &layers).await?;
    assert_eq!(bindings(&binary, &state.join("rex"), &entry).await?, 3);
    Ok(())
}

#[tokio::test]
async fn a_failing_layer_leaves_the_later_layers_loaded() -> Result<()> {
    let root = tempfile::tempdir()?;
    let Some(binary) = pinned_binary(root.path()).await? else {
        return Ok(());
    };
    let layers = layers(root.path());
    fs::write(&layers[0].path, "error(\"broken\")\n")?;
    let state = root.path().join("state");
    let entry = write_entry(&state.join("rex"), &layers).await?;
    assert_eq!(bindings(&binary, &state.join("rex"), &entry).await?, 2);
    Ok(())
}

#[tokio::test]
async fn an_error_fails_a_reload_without_a_server() -> Result<()> {
    let state = tempfile::tempdir()?;
    if pinned_binary(state.path()).await?.is_none() || installed(state.path()).await?.is_none() {
        eprintln!("skipped: set SHOAL_TEST_REX_ARCHIVE to the pinned archive");
        return Ok(());
    }
    let root = tempfile::tempdir()?;
    let layers = layers(root.path());
    fs::write(&layers[2].path, "rex.bind({}, \"window.new\")\n")?;
    let error = format!(
        "{:#}",
        apply(state.path(), &layers, true).await.unwrap_err()
    );
    let machine = layers[2].path.display().to_string();
    assert!(error.contains(&machine), "{error}");
    assert!(state.path().join("rex/init.lua").is_file());
    Ok(())
}

#[tokio::test]
async fn an_error_fails_the_reload_and_names_its_layer() -> Result<()> {
    let Some(pinned) = fixture::pinned().await? else {
        return Ok(());
    };
    let root = tempfile::tempdir()?;
    let layers = layers(root.path());
    apply(&pinned.state, &layers, true).await?;
    let shared_keys = root.path().join("shoal/shared/keys.lua");
    fs::write(&shared_keys, "rex.bind({}, \"window.new\")\n")?;
    let shared = layers[1].path.display().to_string();
    let error = format!(
        "{:#}",
        apply(&pinned.state, &layers, true).await.unwrap_err()
    );
    assert!(error.contains("keeps its previous config"), "{error}");
    assert!(error.contains(&shared), "{error}");
    let checks = check_layers(&pinned.state, &layers)
        .await?
        .context("installed")?;
    let invalid: Vec<_> = (checks.iter())
        .filter(|check| check.outcome != Outcome::Valid)
        .map(|check| check.path.display().to_string())
        .collect();
    assert_eq!((checks.len(), invalid), (3, vec![shared]));
    Ok(())
}
