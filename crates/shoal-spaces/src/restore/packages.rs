//! Only once the whole package checks out does the daemon record its spaces,
//! leaving those it carries recorded for the caller to open after it, parents
//! first.
use crate::Spaces;
use crate::daemon::Daemon;
use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Result, ensure};

use super::{answer_kept_number, imports::SpaceImport};
use crate::scope::Caller;
use crate::{
    model::{RemovedSpace, SpaceRef},
    refusal::{Reason, Refusal},
    transfer::{
        CarriedRecord, Claim, ImportedFile, ImportedPackage, Manifest, ManifestExt, PackageImport,
        PackageSource, PackagedSpace, PackagedSpaceExt, Parts, Sessions,
    },
};
use shoal_core::repository::ChildRepository;
use shoal_ids::agent_session_ids::AgentSessionId;
use shoal_ids::move_tickets::MoveTicket;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::transcripts::CarriedSessionFile;

mod destinations;
mod input;

use destinations::Destinations;
pub use input::PackageInput;

struct Package {
    own: SpaceImport,
    parent: Option<SpaceRef>,
    carried: Vec<SpaceImport>,
    warnings: Vec<String>,
    _parts: input::Unpacked,
}

impl Spaces {
    pub async fn import_package(
        &self,
        daemon: &dyn Daemon,
        import: &PackageImport,
        input: PackageInput,
        caller: &Caller,
    ) -> Result<ImportedPackage> {
        let mut imported = (self.open_package(daemon, import, input, caller)).await?;
        answer_kept_number(daemon, &mut imported.restored).await;
        Ok(imported)
    }

    /// The hub may still give the space it opens another number.
    pub(super) async fn open_package(
        &self,
        daemon: &dyn Daemon,
        import: &PackageImport,
        input: PackageInput,
        caller: &Caller,
    ) -> Result<ImportedPackage> {
        let package = (self.read_package(daemon, import, input, caller).await)
            .map_err(|error| Refusal::wrap(Reason::NotImported, error))?;
        let Package {
            own,
            parent,
            carried,
            warnings,
            _parts,
        } = package;
        let original = own.space.space_id.clone();
        let mut restored = self.import_below(daemon, own, parent).await?;
        restored.warnings.extend(warnings);
        let opened = (original, restored.space.id.clone());
        let carried = self.record_carried(daemon, carried, opened).await;
        Ok(ImportedPackage { restored, carried })
    }

    pub async fn import_removed(
        &self,
        daemon: &dyn Daemon,
        input: PackageInput,
        ticket: MoveTicket,
    ) -> Result<Vec<SpaceId>> {
        let import = PackageImport {
            package: PackageSource::Stream,
            parent: None,
            repository: None,
            sessions: None,
            claim: Claim::Move(ticket),
        };
        let package = (self
            .read_package(daemon, &import, input, Caller::root())
            .await)
            .map_err(|error| Refusal::wrap(Reason::NotImported, error))?;
        let Package {
            own,
            carried,
            _parts,
            ..
        } = package;
        let removed = self.record_import(daemon, own, None).await?.removed;
        let opened = (removed.space_id.clone(), removed.space_id);
        let recorded = self.record_carried(daemon, carried, opened).await;
        Ok((recorded.into_iter())
            .filter_map(|record| match record {
                CarriedRecord::Recorded { space, .. } => Some(space),
                CarriedRecord::Failed { .. } => None,
            })
            .collect())
    }

    /// Refuses what any of its spaces would refuse before one is recorded.
    async fn read_package(
        &self,
        daemon: &dyn Daemon,
        import: &PackageImport,
        input: PackageInput,
        caller: &Caller,
    ) -> Result<Package> {
        let (manifest, input) = input.read_manifest().await?;
        let warnings = copy_warnings(&manifest, import.sessions)?;
        let destinations = self
            .destinations(daemon, &manifest, import.repository.as_ref(), caller)
            .await?;
        let directory = self.unpacking_directory(daemon, destinations.own()).await?;
        let parts = input.read_parts(&manifest, directory).await?;
        self.ensure_none_here(&manifest).await?;
        let kept = (import.sessions, import.claim.clone());
        let (own, carried) = space_imports(&manifest, kept, &destinations, &parts.parts);
        let parent = match &import.parent {
            Some(named) => {
                let child = (!own.copy).then_some(&own.space.space_id);
                Some(
                    self.chosen_parent(
                        daemon,
                        named,
                        ChildRepository::Local(destinations.own()),
                        child,
                    )
                    .await?,
                )
            }
            None => None,
        };
        Ok(Package {
            own,
            parent,
            carried,
            warnings,
            _parts: parts,
        })
    }

    async fn record_carried(
        &self,
        daemon: &dyn Daemon,
        carried: Vec<SpaceImport>,
        opened: (SpaceId, SpaceId),
    ) -> Vec<CarriedRecord> {
        let package = opened.0.clone();
        let mut before = Before::new(opened);
        let mut records = Vec::new();
        for mut import in carried {
            let original = import.space.space_id.clone();
            let name = import.space.name.clone();
            before.place(&mut import);
            records.push(match self.record_import(daemon, import, None).await {
                Ok(recorded) => {
                    let removed = recorded.removed;
                    before.add(original, &removed.space_id);
                    let space = removed.space_id;
                    if let Some(taken_over) = &recorded.taken_over {
                        (self.arriving_takeovers).claimed(&package, &space, taken_over);
                    }
                    CarriedRecord::Recorded { name, space }
                }
                Err(error) => CarriedRecord::Failed {
                    name,
                    error: format!("{error:#}"),
                },
            });
        }
        records
    }

    async fn ensure_none_here(&self, manifest: &Manifest) -> Result<()> {
        let copy = manifest.copy.is_some();
        for packaged in manifest.packaged() {
            self.ensure_not_here(&packaged.record.space_id, copy)
                .await?;
        }
        Ok(())
    }
}

struct Before {
    copies: BTreeMap<SpaceId, SpaceId>,
    recorded: BTreeSet<SpaceId>,
}

impl Before {
    fn new(opened: (SpaceId, SpaceId)) -> Self {
        Self {
            recorded: BTreeSet::from([opened.1.clone()]),
            copies: BTreeMap::from([opened]),
        }
    }

    fn place(&self, import: &mut SpaceImport) {
        if import.copy {
            import.copies = self.copies.clone();
        }
        import.recorded = self.recorded.clone();
    }

    fn add(&mut self, original: SpaceId, space: &SpaceId) {
        self.copies.insert(original, space.clone());
        self.recorded.insert(space.clone());
    }
}

pub fn copy_warnings(manifest: &Manifest, sessions: Option<bool>) -> Result<Vec<String>> {
    let Some(copied) = manifest.copy else {
        return Ok(Vec::new());
    };
    ensure!(
        sessions != Some(true),
        "cannot use --keep-sessions with a copy. Omit the flag so agents start \
         from forks of the original sessions"
    );
    Ok(copied
        .earlier_files
        .then(|| {
            "agent sessions describe changes made after the copied checkpoint. \
             The restored files reflect only that checkpoint"
                .to_owned()
        })
        .into_iter()
        .collect())
}

fn space_imports(
    manifest: &Manifest,
    (sessions, claim): (Option<bool>, Claim),
    destinations: &Destinations,
    parts: &Parts,
) -> (SpaceImport, Vec<SpaceImport>) {
    let machine = crate::process::machine::id();
    let machine = machine.as_deref();
    // A copy takes IDs of its own, which no other machine has.
    let claim = match manifest.copy {
        Some(_) => Claim::Plain,
        None => claim,
    };
    let import_of = |packaged: &PackagedSpace, kept: Sessions| {
        space_import(
            manifest,
            destinations,
            parts,
            packaged,
            (kept, claim.clone()),
        )
    };
    let own = import_of(&manifest.space, manifest.sessions_on(machine, sessions));
    let carried = (manifest.carried.iter())
        .map(|carried| {
            let kept = manifest.carried_sessions_on(carried, machine, sessions);
            import_of(&carried.space, kept)
        })
        .collect();
    (own, carried)
}

fn space_import(
    manifest: &Manifest,
    destinations: &Destinations,
    parts: &Parts,
    packaged: &PackagedSpace,
    (sessions, claim): (Sessions, Claim),
) -> SpaceImport {
    let space = packaged.record_with(sessions);
    let id = &space.space_id;
    SpaceImport {
        notice_sequence: if manifest.copy.is_some() {
            Default::default()
        } else {
            packaged.notice_sequence.clone()
        },
        threads: if manifest.copy.is_some() {
            Vec::new()
        } else {
            packaged.threads.clone()
        },
        heard: if manifest.copy.is_some() {
            BTreeMap::new()
        } else {
            packaged.heard.clone()
        },
        files: (parts.files.get(id).into_iter().flatten())
            .map(ImportedFile::carried)
            .collect(),
        repository: destinations.of(&space),
        bundle: (parts.bundles.get(id)).map(|bundle| bundle.path().to_owned()),
        prerequisite: packaged.prerequisite.clone(),
        session_files: session_files(parts, &space),
        // A copy is another space, and the original goes on watching.
        watches: match manifest.copy {
            Some(_) => None,
            None => packaged.watches.clone(),
        },
        space,
        copy: manifest.copy.is_some(),
        copies: BTreeMap::new(),
        recorded: BTreeSet::new(),
        claim,
    }
}

fn session_files(parts: &Parts, space: &RemovedSpace) -> Vec<CarriedSessionFile> {
    let stopped = space.agents.iter().map(|agent| &agent.record.session);
    let last = space.last_sessions.iter().map(|last| &last.session);
    let kept: BTreeSet<&AgentSessionId> = stopped.chain(last).flatten().collect();
    (parts.sessions.iter())
        .filter(|imported| imported.space == space.space_id)
        .filter(|imported| kept.contains(&imported.file.session))
        .map(|imported| imported.carried())
        .collect()
}

#[cfg(test)]
mod tests;
