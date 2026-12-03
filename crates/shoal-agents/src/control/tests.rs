use shoal_protocol::agent_ends::{EndCause, Load};

use super::*;

#[test]
fn a_wrapper_from_before_typed_causes_awaits_the_stop_its_text_names() {
    let waiting = AwaitingRestore::Text {
        reason: "critical memory pressure".into(),
        resumes_when: "an update arrives for it".into(),
    };
    assert_eq!(
        Protection::awaited(&waiting),
        Protection {
            cause: EndCause::Pressure { load: Load::Memory },
            between_turns: true,
        }
    );
    let unknown = AwaitingRestore::Text {
        reason: "memory is low".into(),
        resumes_when: "memory is free".into(),
    };
    assert_eq!(
        Protection::awaited(&unknown),
        Protection {
            cause: EndCause::Unknown,
            between_turns: false,
        }
    );
}
