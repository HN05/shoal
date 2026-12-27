use shoal_schedule::exclusive::WhenBusy;
use shoal_store::StoredExecution;

use super::*;
use crate::executions::records;

const COMMAND: &str = "command";

fn wait(cache: &str) -> Need<String> {
    Need {
        cache: cache.into(),
        when_busy: WhenBusy::Wait,
    }
}

fn or_temporary(cache: &str) -> Need<String> {
    Need {
        cache: cache.into(),
        when_busy: WhenBusy::Temporary,
    }
}

fn claim_for(tx: &Write<'_>, repository: &RepositoryId, needs: &[Need<String>]) -> Option<Claim> {
    let request = Request {
        repository: repository.clone(),
        claimant: Claimant::Space(Some("space".into())),
        needs: needs.to_vec(),
    };
    claim(tx, &request)
}

/// A command execution in a space of its own, as one registers.
fn register(tx: &Write<'_>, claim: &Claim) -> Result<Claim> {
    let execution = ExecutionId::from(COMMAND);
    records::insert(
        tx,
        (&execution, &"space".into()),
        StoredExecution::default(),
    );
    give_to_execution(tx, &claim.id, &execution)
}

fn in_transaction(test: impl FnOnce(&Write<'_>, &RepositoryId)) {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED).unwrap();
    let tx = shoal_store::test_support::write(&mut db).unwrap();
    test(&tx, &"repository".into());
}

#[test]
fn work_claims_all_its_caches_or_none() {
    in_transaction(|tx, repository| {
        let first = claim_for(tx, repository, &[wait("release")]).unwrap();
        assert_eq!(first.caches["release"], Directory::Held);

        let needs = [wait("docs"), wait("release")];
        assert_eq!(claim_for(tx, repository, &needs), None);
        assert_eq!(held(&tx.state(), repository), ["release".into()].into());

        let needs = [wait("docs"), or_temporary("release")];
        let second = claim_for(tx, repository, &needs).unwrap();
        assert_eq!(second.caches["docs"], Directory::Held);
        assert_eq!(second.caches["release"], Directory::Temporary);
        assert!(claim_for(tx, &"other".into(), &[wait("release")]).is_some());
    });
}

#[test]
fn an_execution_holds_its_claim_until_its_record_goes() {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED).unwrap();
    let repository: RepositoryId = "repository".into();
    let mut committed = |step: &dyn Fn(&Write<'_>)| {
        let schemas = crate::migrations::TESTED;
        let tx = shoal_store::test_support::write_with(&mut db, schemas).unwrap();
        step(&tx);
        tx.commit().unwrap();
    };

    committed(&|tx| {
        shoal_store::test_support::seeds::bare_space(tx, &"space".into()).unwrap();
        let claimed = claim_for(tx, &repository, &[wait("release")]).unwrap();
        assert_eq!(register(tx, &claimed).unwrap(), claimed);
        end(tx, &claimed.id);
        take_over(tx);
    });
    committed(&|tx| {
        assert_eq!(claim_for(tx, &repository, &[wait("release")]), None);
        assert!(records::remove(tx, &COMMAND.into(), None));
    });
    committed(&|tx| assert!(claim_for(tx, &repository, &[wait("release")]).is_some()));
}

#[test]
fn work_that_registers_after_its_claim_went_is_refused() {
    in_transaction(|tx, repository| {
        let claimed = claim_for(tx, repository, &[wait("release")]).unwrap();
        take_over(tx);
        assert!(claim_for(tx, repository, &[wait("release")]).is_some());

        let error = register(tx, &claimed).unwrap_err();
        assert!(error.to_string().contains("run it again"), "{error:#}");
    });
}

#[test]
fn a_warming_s_claim_outlasts_the_daemon_until_its_end() {
    in_transaction(|tx, repository| {
        let request = Request {
            repository: repository.clone(),
            claimant: Claimant::Warming("release".into()),
            needs: vec![wait("release")],
        };
        let claimed = claim(tx, &request).unwrap();
        assert!(left_warmings(&tx.state(), repository).is_empty());
        take_over(tx);

        let state = tx.state();
        let warmings = [(claimed.id.clone(), "release".to_owned())];
        assert_eq!(left_warmings(&state, repository), warmings.into());
        let caches = ["docs".into(), "release".into()];
        assert_eq!(warmings_holding(&state, repository, &caches), ["release"]);
        let holder = holder(&state, repository, "release");
        let warming = CacheHolder::Warming {
            cache: "release".into(),
        };
        assert_eq!(holder, Some(warming));

        end(tx, &claimed.id);
        assert!(held(&tx.state(), repository).is_empty());
    });
}
