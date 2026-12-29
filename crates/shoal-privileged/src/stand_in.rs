//! An operation set for tests: it makes files in a directory the policy
//! grants, and removes only those.
use std::{
    fs,
    os::unix::fs::{MetadataExt as _, PermissionsExt as _},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
};

use serde::{Deserialize, Serialize};
use shoal_privileged_protocol::{OperationStatus, Perform, RunId};
use tempfile::TempDir;

use crate::{
    operations::{Change, Operations, Performed, User},
    runs::Runs,
    trusted_files::Owner,
};

/// The user the tests' policy serves, who runs them.
pub fn served() -> u32 {
    rustix::process::getuid().as_raw()
}

pub fn run(id: &str) -> RunId {
    RunId::try_from(id.to_owned()).unwrap()
}

pub fn make(id: &str) -> Perform<Request> {
    let id = run(id);
    let operation = Request::Make { guarded: false };
    Perform { id, operation }
}

pub fn remove(id: &str, record: &str) -> Perform<Request> {
    let record = run(record);
    let operation = Request::Remove { record };
    let id = run(id);
    Perform { id, operation }
}

/// The mode the service demands, whatever the umask of the test.
fn keep_to_owner(path: &Path, mode: u32) {
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
}

/// A service's files, in a directory of the test's own.
pub struct Site(TempDir);

impl Site {
    /// A site whose policy grants each of `users` a directory of their own.
    pub fn serving(users: &[u32]) -> Self {
        let site = Self(tempfile::tempdir().unwrap());
        for name in ["etc", "state"] {
            let directory = site.0.path().join(name);
            fs::create_dir(&directory).unwrap();
            keep_to_owner(&directory, 0o700);
        }
        site.write_policy(users);
        site
    }

    pub fn write_policy(&self, users: &[u32]) {
        let entry = |uid: &u32| {
            let files = self.files(*uid);
            fs::create_dir_all(&files).unwrap();
            format!("[[users]]\nuid = {uid}\noperations = {{ files = {files:?} }}\n")
        };
        self.write_policy_text(&users.iter().map(entry).collect::<String>());
    }

    pub fn write_policy_text(&self, text: &str) {
        fs::write(self.policy(), text).unwrap();
        keep_to_owner(&self.policy(), 0o600);
    }

    pub fn policy(&self) -> PathBuf {
        self.0.path().join("etc/privileged.toml")
    }

    pub fn write_ledger(&self, uid: u32, text: &str) {
        let ledger = self.state().join(format!("{uid}.json"));
        fs::write(&ledger, text).unwrap();
        keep_to_owner(&ledger, 0o600);
    }

    pub fn state(&self) -> PathBuf {
        self.0.path().join("state")
    }

    pub fn socket(&self) -> PathBuf {
        self.0.path().join("socket")
    }

    pub fn files(&self, uid: u32) -> PathBuf {
        self.0.path().join(format!("files-{uid}"))
    }

    /// The names of the files of `uid`.
    pub fn made(&self, uid: u32) -> Vec<String> {
        let entries = fs::read_dir(self.files(uid)).unwrap();
        let mut names: Vec<_> = entries
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    pub fn runs(&self) -> Runs<Files> {
        self.runs_with(Files::default())
    }

    pub fn runs_with(&self, files: Files) -> Runs<Files> {
        Runs::open(files, &self.policy(), &self.state(), Owner::this_user()).unwrap()
    }
}

#[derive(Default)]
pub struct Files {
    fault: Mutex<Option<Fault>>,
    pub attempts: AtomicUsize,
    /// Every attempt waits while a test holds this.
    pub gate: Arc<Mutex<()>>,
}

/// Where the next attempt at an effect ends without a result.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Fault {
    BeforeEffect,
    AfterEffect,
}

impl Files {
    pub fn failing(fault: Fault) -> Self {
        Self {
            fault: Mutex::new(Some(fault)),
            ..Self::default()
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Grants {
    files: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Request {
    Make { guarded: bool },
    Remove { record: RunId },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Plan {
    Make { file: PathBuf, guarded: bool },
    Remove { record: RunId, made: Record },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Record {
    pub file: PathBuf,
    pub inode: u64,
    pub guarded: bool,
}

fn inode(file: &Path) -> Option<u64> {
    fs::symlink_metadata(file).ok().map(|found| found.ino())
}

fn effect(user: &User<Files>, plan: &Plan) -> Performed<Record> {
    let (Plan::Make { file, .. }
    | Plan::Remove {
        made: Record { file, .. },
        ..
    }) = plan;
    if !file.starts_with(&user.grants.files) {
        return Performed::Rejected("the policy grants another directory".to_owned());
    }
    match plan {
        Plan::Make { file, guarded } => {
            if inode(file).is_none() {
                fs::write(file, "").unwrap();
            }
            Performed::Done(Change::Made(Record {
                file: file.clone(),
                inode: inode(file).unwrap(),
                guarded: *guarded,
            }))
        }
        Plan::Remove { record, made } => {
            match inode(&made.file) {
                None => {}
                Some(found) if found == made.inode => fs::remove_file(&made.file).unwrap(),
                Some(_) => return Performed::Rejected("the file is another one".to_owned()),
            }
            Performed::Done(Change::Retired(record.clone()))
        }
    }
}

impl Operations for Files {
    type Grants = Grants;
    type Request = Request;
    type Plan = Plan;
    type Record = Record;

    fn status(&self, _: &Grants) -> Vec<OperationStatus> {
        vec![OperationStatus {
            name: "files".to_owned(),
            unavailable: None,
        }]
    }

    fn plan(&self, user: &User<Self>, id: &RunId, request: &Request) -> Result<Plan, String> {
        match request {
            Request::Make { guarded } => Ok(Plan::Make {
                file: user.grants.files.join(id.to_string()),
                guarded: *guarded,
            }),
            Request::Remove { record } => {
                let made = user.records.get(record).cloned();
                Ok(Plan::Remove {
                    record: record.clone(),
                    made: made.ok_or("no such record of this user")?,
                })
            }
        }
    }

    fn perform(&self, user: &User<Self>, plan: &Plan) -> Performed<Record> {
        self.attempts.fetch_add(1, Ordering::SeqCst);
        drop(self.gate.lock().unwrap());
        let lost = || Performed::Unsettled("the test lost the result".to_owned());
        let fault = self.fault.lock().unwrap().take();
        if fault == Some(Fault::BeforeEffect) {
            return lost();
        }
        let performed = effect(user, plan);
        match fault {
            Some(_) => lost(),
            None => performed,
        }
    }

    fn adds_record(&self, plan: &Plan) -> bool {
        matches!(plan, Plan::Make { .. })
    }

    fn obliges(&self, record: &Record) -> bool {
        record.guarded
    }
}
