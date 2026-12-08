use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use shoal_store::test_support::seeds;
use std::path::Path;

use super::*;
use crate::stand_in::Fixture;

#[tokio::test]
async fn a_post_s_files_come_back_in_order_without_those_whose_record_is_gone() -> Result<()> {
    let fixture = &Fixture::new().await;
    fixture
        .store()
        .write(|tx| {
            seeds::ready_workspace(tx, "repo", "work", "worker")?;
            let post = crate::test_support::post(tx, &SpaceId::from("work"))?;
            let space = SpaceId::from("work");
            let file =
                |name: &str| seeds::space_file(tx, &space, name, &Path::new("/f").join(name));
            let (first, gone, last) = (file("first")?, file("gone")?, file("last")?);
            set(tx, post, &[last, gone, first]);
            tx.execute("DELETE FROM space_files WHERE id=?1", [gone])?;
            let names: Vec<_> = (of_posts(&tx.read(), &[post])?
                .remove(&post)
                .unwrap_or_default()
                .into_iter())
            .map(|file| file.name)
            .collect();
            assert_eq!(names, ["last", "first"]);
            assert_eq!(ids(&tx.state(), post), [last, gone, first]);
            assert_eq!(posts_sending(&tx.state(), gone), [post]);
            set(tx, post, &[first]);
            assert_eq!(ids(&tx.state(), post), [first]);
            Ok(())
        })
        .await
}
