use shoal_forge_types::items::link::ItemKind;

use super::GitLab;
use crate::activity::changes::{ChangeFeeds, Feed, Source};

impl ChangeFeeds for GitLab {
    fn scan_list(&self, kind: ItemKind) -> &'static str {
        match kind {
            ItemKind::Issue => "issues?scope=all&state=all",
            ItemKind::Pr => "merge_requests?scope=all&state=all",
        }
    }

    fn feeds(&self, since: &str, pulls: bool) -> Vec<Feed> {
        let mut feeds = vec![Feed {
            path: format!("issues?state=all&updated_after={since}"),
            source: Source::Issues,
        }];
        if pulls {
            feeds.push(Feed {
                path: format!("merge_requests?state=all&updated_after={since}"),
                source: Source::Pulls,
            });
            feeds.push(Feed {
                path: "merge_requests?state=opened".into(),
                source: Source::OpenPulls,
            });
        }
        feeds
    }
}
