use crate::{
    Config, Model, Msg,
    fixtures::{NOW, at},
};

fn labels(config: Config) -> Vec<&'static str> {
    let (mut model, _) = Model::new(config, at(NOW), None);
    model.update(Msg::OpenSettings);
    let settings = model.screen().settings.expect("the settings are open");
    settings.rows.iter().map(|row| row.label).collect()
}

#[test]
fn only_a_shell_that_draws_in_a_theme_offers_one() {
    let themed = Config {
        offers_theme: true,
        ..Config::default()
    };
    assert_eq!(labels(themed), ["Theme", "Show done threads"]);
    assert_eq!(labels(Config::default()), ["Show done threads"]);
}
