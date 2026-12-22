use super::*;
use shoal_protocol::{
    config::repo::ConfigLayer,
    labels::{Group, Owner, Sources},
};

#[test]
fn a_label_shows_all_layers_and_one_count_per_entity() {
    let mut repo = Group::new("r12", Owner::Repository, Sources::default());
    for layer in [ConfigLayer::SharedRepository, ConfigLayer::LocalConfig] {
        repo.labels.insert("gpu=amd", Source::Config(layer));
    }
    let mut report = Report {
        entities: vec![repo],
        ..Default::default()
    };
    let shown = lines(&report).join("\n");
    assert!(
        shown.contains("shared repository config, local config"),
        "{shown}"
    );
    assert_eq!(shown.matches("gpu=amd").count(), 1, "{shown}");
    report.aggregate();
    assert_eq!(lines(&report), ["gpu=amd  repository 1"]);
}
