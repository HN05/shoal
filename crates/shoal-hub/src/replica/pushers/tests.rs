use super::*;
use crate::{replica::tests::laptop, stand_in};

#[tokio::test]
async fn a_machine_counts_from_a_stream_s_first_delivery_until_its_last_stream_ends_in_either_order()
 {
    let root = tempfile::tempdir().unwrap();
    let hub = stand_in::hub(&root, Default::default()).await;
    let mut older = hub.pushing(laptop());
    assert!(hub.pushers.current().is_empty());
    older.taken();
    assert_eq!(hub.pushers.current(), HashSet::from([laptop()]));
    let mut newer = hub.pushing(laptop());
    newer.taken();
    drop(older);
    assert_eq!(hub.pushers.current(), HashSet::from([laptop()]));
    drop(newer);
    assert!(hub.pushers.current().is_empty());
    drop(hub.pushing(laptop()));
    assert!(hub.pushers.current().is_empty());

    let mut older = hub.pushing(laptop());
    older.taken();
    let mut newer = hub.pushing(laptop());
    newer.taken();
    drop(newer);
    assert_eq!(hub.pushers.current(), HashSet::from([laptop()]));
    drop(older);
    assert!(hub.pushers.current().is_empty());
}
