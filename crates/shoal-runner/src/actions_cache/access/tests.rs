use super::*;
use crate::time::UnixTime;

const BRANCH: &str = "refs/heads/feature";
const DEFAULT: &str = "refs/heads/main";

fn branch_job() -> Scopes {
    Scopes {
        restore: vec![BRANCH.into(), DEFAULT.into()],
        save: Some(BRANCH.into()),
    }
}

fn entry(scope: &str, complete: bool) -> Entry {
    Entry {
        key: "deps".into(),
        version: "v1".into(),
        scope: scope.into(),
        created_at: UnixTime::from_seconds(1),
        used_at: UnixTime::from_seconds(1),
        complete,
    }
}

#[test]
fn a_job_writes_only_its_own_scope_s_uploading_entries() {
    let job = branch_job();
    assert_eq!(writable(&job, Some(entry(BRANCH, false))).map(drop), Ok(()));
    assert_eq!(
        writable(&job, Some(entry(DEFAULT, false))).map(drop),
        Err(Denial::AnotherScope)
    );
    assert_eq!(
        writable(&job, Some(entry(BRANCH, true))).map(drop),
        Err(Denial::Committed)
    );
    assert_eq!(writable(&job, None).map(drop), Err(Denial::NoEntry));
}

#[test]
fn a_job_without_a_save_scope_writes_nothing() {
    let job = Scopes {
        restore: vec![DEFAULT.into()],
        save: None,
    };
    assert_eq!(save_scope(&job), Err(Denial::NoSaveScope));
    assert_eq!(
        writable(&job, Some(entry(DEFAULT, false))).map(drop),
        Err(Denial::AnotherScope)
    );
    assert_eq!(save_scope(&branch_job()), Ok(BRANCH));
}

#[test]
fn a_job_downloads_committed_entries_of_the_scopes_it_restores() {
    let job = branch_job();
    assert_eq!(
        restorable(&job, Some(entry(DEFAULT, true))).map(drop),
        Ok(())
    );
    assert_eq!(
        restorable(&job, Some(entry(BRANCH, true))).map(drop),
        Ok(())
    );
    assert_eq!(
        restorable(&job, Some(entry("refs/pull/3/head", true))).map(drop),
        Err(Denial::AnotherScope)
    );
    assert_eq!(
        restorable(&job, Some(entry(BRANCH, false))).map(drop),
        Err(Denial::Uploading)
    );
    assert_eq!(restorable(&job, None).map(drop), Err(Denial::NoEntry));
}
