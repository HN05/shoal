use super::*;

const REQUESTS: [Request; 4] = [
    Request {
        name: "ThreadMethod::ListThreads",
        coverage: Coverage::Exposed(&["shoal/threads/list", "shoal/threads/inbox"]),
    },
    Request {
        name: "ThreadMethod::ForwardThread",
        coverage: Coverage::Planned,
    },
    Request {
        name: "PlaceMethod::WatchPlace",
        coverage: Coverage::Excluded("it needs a terminal host"),
    },
    Request {
        name: "PlaceMethod::UnwatchPlace",
        coverage: Coverage::Excluded("it needs a terminal host"),
    },
];

#[test]
fn the_listing_groups_requests_by_coverage_and_exclusions_by_reason() {
    let listing = listing(&REQUESTS);

    assert_eq!(
        listing,
        "Exposed (1):\n  ThreadMethod::ListThreads: shoal/threads/list, shoal/threads/inbox\n\
         Planned (1):\n  ThreadMethod::ForwardThread\n\
         Excluded (2):\n  Because it needs a terminal host:\n    PlaceMethod::WatchPlace\n    \
         PlaceMethod::UnwatchPlace\n"
    );
}

#[test]
fn the_summary_counts_each_coverage() {
    let summary = summary(&REQUESTS);

    assert!(
        summary.starts_with(
            "The public API sends 1 of the daemon's 4 requests; 1 are planned and 2 excluded."
        ),
        "{summary}"
    );
}
