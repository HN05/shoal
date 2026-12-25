//! A Herdr server with one tab, whose label a test reads back.
use std::path::PathBuf;

use shoal_core::test_support::install_test_script;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    sessions::{HostName, Origin},
    space_names::SpaceSelector,
};

use super::Fixture;

pub(crate) struct HerdrTab {
    label: PathBuf,
}

impl HerdrTab {
    /// Record a tab labeled `label` as one Shoal opened for the space `id`.
    pub(crate) async fn opened_for(fixture: &Fixture, id: &SpaceId, label: &str) -> Self {
        let program = fixture.root.path().join("herdr");
        let tab = Self {
            label: fixture.root.path().join("herdr-tab-label"),
        };
        std::fs::write(&tab.label, label).unwrap();
        install_test_script(
            &program,
            r#"#!/bin/sh
label="$(dirname "$0")/herdr-tab-label"
case "$1 $2" in
"pane get") echo '{"result":{"pane":{"tab_id":"w1:t1"}}}' ;;
"tab get") printf '{"result":{"tab":{"label":"%s"}}}' "$(cat "$label")" ;;
"tab rename") printf %s "$4" > "$label" ;;
*) exit 1 ;;
esac
"#,
        );
        let mut pane = Origin::created(HostName::Herdr, "w1:p1".into());
        let program = program.to_str().unwrap().to_owned();
        pane.data.insert("HERDR_BIN_PATH".into(), program);
        (fixture.agents)
            .record_owned_place(&*fixture.daemon, &SpaceSelector::id(id), pane)
            .await
            .unwrap();
        tab
    }

    pub(crate) fn label(&self) -> String {
        std::fs::read_to_string(&self.label).unwrap()
    }
}
