use shoal_forge_types::items::link::ItemKind;

use super::Bitbucket;
use crate::activity::changes::{ChangeFeeds, Feed, Source};

impl ChangeFeeds for Bitbucket {
    fn scan_list(&self, kind: ItemKind) -> &'static str {
        match kind {
            ItemKind::Issue => "issues",
            ItemKind::Pr => "pullrequests?state=OPEN&state=MERGED&state=DECLINED&state=SUPERSEDED",
        }
    }

    fn feeds(&self, since: &str, pulls: bool) -> Vec<Feed> {
        let filter = format!("q=updated_on%20%3E%3D%20{since}");
        let mut feeds = vec![Feed {
            path: format!("issues?{filter}"),
            source: Source::Issues,
        }];
        if pulls {
            feeds.push(Feed {
                path: format!("{}&{filter}", self.scan_list(ItemKind::Pr)),
                source: Source::Pulls,
            });
            feeds.push(Feed {
                path: "pullrequests?state=OPEN".into(),
                source: Source::OpenPulls,
            });
        }
        feeds
    }
}
