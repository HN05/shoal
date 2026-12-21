use crate::test_support::write_global_config;

fn layer_lines(entry: &str) -> Vec<&str> {
    entry
        .lines()
        .filter(|line| line.starts_with("layer("))
        .collect()
}

#[tokio::test]
async fn a_reload_points_the_dedicated_rex_server_at_the_layers_it_names() {
    let inherited = [("REX_CONFIG", "/keys/personal.lua")].into_iter().collect();
    let (_root, manager) = crate::daemon::test_support::manager_inheriting(inherited).await;
    let entry = manager.paths.state.join("rex/init.lua");
    manager.reload_config_and_recheck().await.unwrap();
    assert!(!entry.exists());
    let rex = "[terminal]\ndefault_host = 'rex'\n[terminal.rex]\n";
    write_global_config(&manager.paths, &format!("{rex}inherit_config = true\n"));
    manager.reload_config_and_recheck().await.unwrap();
    let text = std::fs::read_to_string(&entry).unwrap();
    let machine = shoal_core::config::Config::path(&manager.paths).with_file_name("rex.lua");
    let lines = layer_lines(&text);
    assert_eq!(lines.len(), 3, "{text}");
    assert!(lines[0].contains("\"/keys/personal.lua\""), "{text}");
    assert!(lines[2].contains(&*machine.to_string_lossy()), "{text}");
    write_global_config(&manager.paths, rex);
    manager.reload_config_and_recheck().await.unwrap();
    let text = std::fs::read_to_string(&entry).unwrap();
    assert_eq!(layer_lines(&text).len(), 2, "{text}");
}
