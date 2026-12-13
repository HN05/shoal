use shoal_forge_types::items::link::ItemKind;

use super::GitHubShapes;
use crate::activity::changes::{ChangeFeeds, Feed, Source};

impl<T: GitHubShapes> ChangeFeeds for T {
    fn scan_list(&self, _kind: ItemKind) -> &'static str {
        self.all_issues()
    }

    fn feeds(&self, since: &str, pulls: bool) -> Vec<Feed> {
        let mut feeds = vec![
            Feed {
                path: format!("issues?state=all&since={since}"),
                source: Source::Both,
            },
            Feed {
                path: format!("issues/comments?since={since}"),
                source: Source::Comments,
            },
        ];
        if pulls && self.lists_inline_comments() {
            feeds.push(Feed {
                path: format!("pulls/comments?since={since}"),
                source: Source::Inline,
            });
        }
        if pulls {
            feeds.push(Feed {
                path: "pulls?state=open".into(),
                source: Source::OpenPulls,
            });
        }
        feeds
    }
}
