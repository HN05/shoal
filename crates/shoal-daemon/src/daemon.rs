//! The per-user daemon, which `docs/design/daemon.md` describes.
#[cfg(target_os = "linux")]
pub(crate) use shoal_agents::oom_scores;
pub(crate) use shoal_agents::{capacity, overload, queue as agent_queue, queued_starts};
pub(crate) use shoal_agents::{
    control as agents, execution_connection, executions, idle_wakes, lost_reports, messages,
    restart_recovery, restarts, shutdown_stop, stopped_work, turn_retry, turn_state, wake_timers,
    warnings,
};
pub(crate) use shoal_coordination::{alerts, approvals, edits, item_numbers, threads};
#[cfg(test)]
pub(crate) use shoal_daemon_base::operations;
pub(crate) use shoal_daemon_base::{
    claims, config_state, events, file_access, gates, log, notifications, retention, signals,
};
pub(crate) use shoal_leases::{allocation, resources};
pub(crate) use shoal_spaces::{
    conversions, hub_moves, imported_sessions, moves, ownership, progress, ready_marks, removing,
    restore, space_processes, spaces, starts, tree,
};
pub use shoal_spaces::{workspace, workspace_files};
// The daemon's tests reach the spaces' modules, and those of the services
// they test with, as the daemon's own.
#[cfg(any(test, feature = "test-support"))]
pub(crate) use shoal_agents::places;
#[cfg(any(test, feature = "test-support"))]
pub(crate) use shoal_spaces::chats;
#[cfg(test)]
pub(crate) use shoal_spaces::{carried_sessions, lifecycle, quarantine, recovery};
mod agent_service;
mod answer;
mod apps;
mod auto_update;
pub(crate) mod blockers;
mod branch_conflicts;
mod caffeine;
mod change_log;
pub mod cleanup;
mod config_answers;
mod config_values;
mod connections;
mod coordination_service;
mod daemon_exit;
pub(crate) mod demos;
mod devices_service;
pub(crate) mod disk;
mod elsewhere;
pub mod environment;
mod exit_wait;
pub(crate) mod gate_service;
mod gateway;
mod gateway_process;
mod http_client;
pub(crate) mod hub_service;
mod idle_sleep;
mod latest_release;
mod lease_service;
pub mod links;
mod log_levels;
pub mod manager;
pub use manager::Workers;
mod open_items;
mod pause;
#[cfg(target_os = "linux")]
mod privileged;
mod protocol_mismatch;
mod relayed;
mod releases;
mod repositories;
mod repository_removals;
mod request_units;
mod requests;
mod resolving;
pub(crate) mod review_service;
mod rex_config;
pub(crate) mod runner_service;
pub(crate) mod schemas;
pub mod scope;
mod selector_candidates;
mod shared_repositories;
mod shutdown_lock;
mod skill_listing;
mod sleep_lock;
mod slow_units;
mod space_service;
mod startup;
pub(crate) use shoal_store as store;
mod subscriptions;
pub(crate) mod target_checks;
#[cfg(any(test, feature = "test-support"))]
#[cfg_attr(
    not(feature = "test-support"),
    expect(dead_code, reason = "other crates' tests read most of it")
)]
pub(crate) mod test_daemon;
#[cfg(any(test, feature = "test-support"))]
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "other crates' tests read only some of the daemon's own fixtures"
    )
)]
pub(crate) mod test_support;

#[cfg(target_os = "linux")]
mod tier_weights;
mod turn_ends;
mod usage_service;
mod view;
mod viewer_terminals;
mod walked_away;
mod watching;
mod work_memory;
mod workspace_usage;

use std::{
    panic::AssertUnwindSafe,
    sync::Arc,
    time::{Duration, Instant},
};

use anyhow::{Context as _, Result, ensure};
use futures_util::FutureExt;
use tokio::{
    net::UnixStream,
    signal::unix::{SignalKind, signal},
    sync::mpsc,
    task::JoinSet,
    time::timeout,
};

use answer::OperationGuard;
use daemon_exit::Ending;
use events::{ShoalEventDetails, ShoalEventKind};
use notifications::AlertKind;
use ownership::Ownership;
use shoal_core::host_readings::HostReadings;
use shoal_core::python::{CommandModules, GenerateCommands};
use shoal_daemon_base::slow_record;

use crate::{
    paths::Paths,
    protocol::{
        self, Body, Encoding, Envelope, ErrorCode, Method, Reattachment, Request, Response, timing,
    },
};
use shoal_protocol::hub::link::Opening;

/// The daemon's shared state: the store, the gates and each subsystem's
/// service, which `manager` opens.
pub struct Manager {
    pub store: store::Store,
    pub gates: Arc<gates::Gates>,
    pub claims: Arc<claims::Claims>,
    pub runner: Arc<shoal_runner::Runner>,
    disk_status: tokio::sync::watch::Sender<Option<crate::model::DiskStatus>>,
    disk_reserve: disk::Reserve,
    pub host: HostReadings,
    pub config_state: Arc<config_state::ConfigState>,
    pub notifications: Arc<notifications::Notifications>,
    pub leases: shoal_leases::Leases,
    pub paths: crate::paths::Paths,
    pub(crate) operations: Arc<shoal_daemon_base::operations::Operations>,
    pub coordination: shoal_coordination::Coordination,
    pub spaces: shoal_spaces::Spaces,
    pub(crate) signals: Arc<signals::Signals>,
    pub agents: Arc<shoal_agents::Agents>,
    pub repositories: Arc<shoal_repositories::Repositories>,
    pub links: Arc<shoal_links::Links>,
    pub reviews: Arc<shoal_reviews::Reviews>,
    pub gate: Arc<shoal_gate::Gate>,
    /// Directories whose file access stalls, shared with startup's status answer.
    pub(crate) file_access: Arc<file_access::FileAccess>,
    pub hub: Arc<shoal_hub::Hub>,
    pub apps: shoal_apps::Apps,
    pub devices: shoal_devices::Devices,
    /// What the gateway this daemon starts presents, which only this
    /// daemon run knows.
    pub(crate) gateway: shoal_protocol::devices::GatewayCredential,
    pub demos: shoal_demos::Demos,
    pub skills: Arc<shoal_skills::Skills>,
    pub usage: Arc<shoal_usage::Meter>,
    pub(crate) watches: Arc<shoal_watches::Watches>,
    pub forges: Arc<shoal_daemon_base::forge_access::ForgeAccess>,
    /// The open items of the repositories subscriptions follow.
    pub(crate) open_items: Arc<shoal_daemon_base::open_items::OpenItemLists>,
    /// What the inventories of this user's processes remember, which every
    /// subsystem's inventories share.
    pub inventories: crate::process::identity::Inventories,
    /// The slow units of work the daemon keeps, which every service's
    /// units join.
    pub slow_record: Arc<slow_record::SlowRecord>,
    /// The protocol records subscriptions and listings read.
    pub(crate) view: Arc<view::View>,
}

const SIMULATOR_SWEEP_INTERVAL: Duration = Duration::from_secs(15);
const ITEM_ACTIVITY_SWEEP_INTERVAL: Duration = Duration::from_secs(30);
/// Keeps a background loop that panics at once from spinning.
const RESTART_DELAY: Duration = Duration::from_secs(10);

/// Settings fixed for the daemon's lifetime and shared by every connection.
#[derive(Clone)]
struct Server {
    manager: Arc<Manager>,
    started: Instant,
    /// Running under the OS service manager, which owns shutdown.
    managed: bool,
    mismatches: Arc<protocol_mismatch::Mismatches>,
    /// Ends the daemon, with what becomes of running work and the client
    /// that asked.
    exit: mpsc::Sender<requests::daemon::RequestedExit>,
    capacity: Arc<connections::Capacity>,
}

pub async fn run(
    paths: Paths,
    inherited: shoal_core::env::Environment,
    managed: bool,
    mut handoff: Option<crate::daemon_handoff::Handoff>,
    python: GenerateCommands,
) -> Result<()> {
    // Before anything logs; the config's levels apply once the store opens.
    let levels = log::install(Default::default())?;
    // Read before an upgrade can replace it, as the update below is, since
    // wrappers continue only from the binary the daemon runs.
    crate::installed::remember_started();
    #[cfg(debug_assertions)]
    shoal_hub::link_samples::record_where_named(&inherited);
    let mut update = auto_update::Update::new(managed);
    paths.prepare()?;
    let descriptors = connections::raise_descriptor_limit();
    if let Some(handoff) = &mut handoff {
        handoff.reap_inherited_children();
    }
    let mut ownership = Ownership::acquire(&paths, managed, handoff)?;
    let host = HostReadings::inherited(&inherited, cfg!(debug_assertions));
    disk::Reserve::new(&paths.state, host.clone()).make_startup_room(&paths.state);
    crate::executable_link::point(&paths.state)
        .context("point the state directory's shoal link")?;
    let startup = startup::Startup::begin(ownership.listen()?);
    log!("shoal daemon listening on {}", paths.socket.display());
    // Before it starts any place or worker, which keep its score.
    #[cfg(target_os = "linux")]
    oom_scores::lower_own_score(&inherited);
    let http = http_client::from_environment(&inherited)?;
    let opened = (&inherited, http.clone(), host);
    let manager = start(&startup, &paths, opened, python, &levels).await?;
    // Before anything can remove a space, whose removal waits for its usage.
    manager.usage.serve();
    if managed {
        crate::service::apart::start_apart_from_service(&inherited).await;
        manager.refresh_service_definition().await;
    }
    manager.record_start().await;
    let mut terminate = signal(SignalKind::terminate())?;
    let mut interrupt = signal(SignalKind::interrupt())?;
    let (exit, mut exit_requested) = mpsc::channel(1);
    let mut update_tick = tokio::time::interval(Duration::from_secs(1));
    let server = Server {
        manager: manager.clone(),
        started: Instant::now(),
        managed,
        mismatches: Arc::new(protocol_mismatch::Mismatches::new(
            update.as_ref().map(|update| update.executable.clone()),
            managed,
        )),
        exit,
        capacity: Arc::new(connections::Capacity::for_descriptors(descriptors)),
    };
    let resumes_until =
        tokio::time::Instant::now() + shoal_repositories::contributions::holds::RESUME_WINDOW;
    manager
        .repositories
        .contribution_holds()
        .await_resumes(resumes_until);
    let mut background = JoinSet::new();
    spawn_supervised(&mut background, &manager, "log levels", move |manager| {
        log_levels::run(manager, levels.clone())
    });
    spawn_supervised(&mut background, &manager, "auto cleanup", cleanup::run);
    spawn_supervised(&mut background, &manager, "checkout sync", |manager| {
        shoal_repositories::sync::run(manager.repositories.clone(), manager)
    });
    spawn_supervised(
        &mut background,
        &manager,
        "environment check",
        environment::watch_environment,
    );
    spawn_supervised(
        &mut background,
        &manager,
        "Rex config",
        rex_config::apply_at_start,
    );
    spawn_supervised(
        &mut background,
        &manager,
        "restart reconciliation",
        |manager| restart_recovery::run(manager.agents.clone(), manager),
    );
    spawn_supervised(&mut background, &manager, "overload monitor", |manager| {
        overload::run(manager.agents.clone(), manager)
    });
    spawn_supervised(&mut background, &manager, "disk monitor", disk::run);
    spawn_supervised(
        &mut background,
        &manager,
        "device expiry",
        devices_service::expire,
    );
    spawn_supervised(&mut background, &manager, "gateway", gateway_process::run);
    spawn_supervised(&mut background, &manager, "saved watches", watching::run);
    spawn_supervised(&mut background, &manager, "command waits", |manager| {
        shoal_agents::command_waits::run(manager.agents.clone())
    });
    #[cfg(target_os = "linux")]
    spawn_supervised(&mut background, &manager, "OOM scores", |manager| {
        oom_scores::run(manager.agents.clone(), manager)
    });
    #[cfg(target_os = "linux")]
    spawn_supervised(&mut background, &manager, "work memory", work_memory::run);
    #[cfg(target_os = "linux")]
    spawn_supervised(&mut background, &manager, "tier weights", tier_weights::run);
    #[cfg(target_os = "linux")]
    spawn_supervised(
        &mut background,
        &manager,
        "privileged service",
        privileged::report,
    );
    spawn_supervised(
        &mut background,
        &manager,
        "workspace usage",
        workspace_usage::run,
    );
    spawn_supervised(&mut background, &manager, "keep awake", |manager| {
        shoal_agents::keep_awake::run(manager.agents.clone(), manager)
    });
    spawn_supervised(&mut background, &manager, "idle wakes", |manager| {
        idle_wakes::run(manager.agents.clone(), manager)
    });
    spawn_supervised(&mut background, &manager, "outdated wrappers", |manager| {
        shoal_agents::outdated_wrappers::run(manager.agents.clone(), manager)
    });
    spawn_supervised(&mut background, &manager, "failed wakes", |manager| {
        shoal_agents::failed_wakes::run(manager.agents.clone(), manager)
    });
    spawn_supervised(&mut background, &manager, "stalled reviews", |manager| {
        shoal_reviews::stalls::run(manager.reviews.clone(), manager)
    });
    spawn_supervised(&mut background, &manager, "idle sleep", idle_sleep::run);
    spawn_supervised(&mut background, &manager, "long run alerts", |manager| {
        shoal_agents::long_run_alerts::run(manager.agents.clone(), manager)
    });
    spawn_supervised(&mut background, &manager, "wake timers", |manager| {
        wake_timers::run(manager.agents.clone(), manager.clone())
    });
    spawn_supervised(&mut background, &manager, "place watchers", |manager| {
        shoal_agents::place_watchers::run(manager.agents.clone())
    });
    spawn_supervised(&mut background, &manager, "session names", |manager| {
        shoal_agents::session_names::run(manager.agents.clone(), manager)
    });
    spawn_power_followers(&mut background, &manager);
    spawn_supervised(&mut background, &manager, "agent queue", |manager| {
        queued_starts::run(manager.agents.clone(), manager)
    });
    spawn_supervised(
        &mut background,
        &manager,
        "demo starts",
        |manager| async move {
            manager.demos.run_starts(&*manager).await;
        },
    );
    spawn_supervised(&mut background, &manager, "skills", |manager| {
        shoal_skills::run(manager.skills.clone())
    });
    spawn_supervised(&mut background, &manager, "triggers", |manager| {
        shoal_runner::triggers::run(manager.runner.clone(), manager)
    });
    spawn_supervised(&mut background, &manager, "webhooks", |manager| {
        shoal_runner::triggers::serve_webhooks(manager.runner.clone(), manager)
    });
    spawn_supervised(&mut background, &manager, "actions cache", |manager| {
        shoal_runner::actions_cache::serve(manager.runner.clone(), manager)
    });
    spawn_supervised(&mut background, &manager, "usage", |manager| async move {
        manager.usage.run(&*manager).await;
    });
    spawn_supervised(&mut background, &manager, "turn retries", |manager| {
        turn_retry::run(manager.agents.clone(), manager.clone())
    });
    spawn_supervised(&mut background, &manager, "upstream probes", |manager| {
        shoal_agents::upstream_limits::probing::run(manager.agents.clone(), manager)
    });
    spawn_supervised(
        &mut background,
        &manager,
        "shared upstream limits",
        |manager| {
            shoal_agents::upstream_limits::elsewhere::follow(
                manager.agents.clone(),
                manager.clone(),
            )
        },
    );
    spawn_supervised(&mut background, &manager, "interrupted moves", |manager| {
        moves::finish_interrupted(manager.daemon())
    });
    spawn_supervised(
        &mut background,
        &manager,
        "interrupted demo stops",
        |manager| async move { manager.demos.resume_stops(&*manager).await },
    );
    spawn_supervised(
        &mut background,
        &manager,
        "interrupted pause",
        Manager::finish_interrupted_pause,
    );
    spawn_supervised(
        &mut background,
        &manager,
        "interrupted restarts",
        |manager| async move {
            (manager.agents)
                .continue_interrupted_renewals(&*manager)
                .await;
        },
    );
    spawn_supervised(
        &mut background,
        &manager,
        "interrupted repository removals",
        |manager| async move { manager.repositories.resume_removals(&*manager).await },
    );
    spawn_supervised(
        &mut background,
        &manager,
        "interrupted reverts",
        |manager| async move { manager.links.resume_reverts(manager.clone()).await },
    );
    spawn_supervised(
        &mut background,
        &manager,
        "interrupted approved pushes",
        |manager| async move { manager.links.resume_approved_pushes().await },
    );
    spawn_supervised(
        &mut background,
        &manager,
        "interrupted PR openings",
        |manager| async move { manager.links.resume_pull_openings(manager.clone()).await },
    );
    spawn_supervised(
        &mut background,
        &manager,
        "interrupted preparations",
        |manager| async move { manager.spaces.resume_preparations(&manager.daemon()).await },
    );
    spawn_supervised(
        &mut background,
        &manager,
        "launches waiting for a skipped setup",
        |manager| async move { manager.agents.release_skipped_setup_waits(&*manager).await },
    );
    spawn_supervised(
        &mut background,
        &manager,
        "interrupted unmerges",
        |manager| async move { manager.spaces.resume_unmerges(&manager.daemon()).await },
    );
    spawn_supervised(
        &mut background,
        &manager,
        "interrupted merges",
        |manager| async move { manager.spaces.resume_merges(&manager.daemon()).await },
    );
    spawn_supervised(
        &mut background,
        &manager,
        "requests left by moves",
        |manager| async move { manager.spaces.keep_passing_on(&*manager.daemon()).await },
    );
    spawn_supervised(
        &mut background,
        &manager,
        "requests left by ended deciders",
        |manager| async move {
            manager
                .coordination
                .keep_passing_on_released(&*manager)
                .await
        },
    );
    spawn_supervised(
        &mut background,
        &manager,
        "read alert copies",
        |manager| async move { manager.coordination.keep_returning_copies(&*manager).await },
    );
    spawn_supervised(
        &mut background,
        &manager,
        "alert copies on departed machines",
        |manager| async move {
            manager
                .coordination
                .keep_releasing_departed(&*manager)
                .await
        },
    );
    spawn_supervised(&mut background, &manager, "lost hook reports", |manager| {
        lost_reports::run(manager.agents.clone(), manager)
    });
    spawn_supervised(&mut background, &manager, "turn ends", turn_ends::run);
    spawn_supervised(
        &mut background,
        &manager,
        "branch conflicts",
        branch_conflicts::run,
    );
    spawn_supervised(
        &mut background,
        &manager,
        "sequential restarts",
        |manager| restarts::run_line(manager.agents.clone(), manager),
    );
    spawn_supervised(&mut background, &manager, "progress sections", |manager| {
        progress::run(manager.daemon())
    });
    spawn_supervised(&mut background, &manager, "blocker sections", |manager| {
        progress::blocker_sections::run(manager.daemon())
    });
    spawn_supervised(&mut background, &manager, "agent assignees", |manager| {
        shoal_links::issue::agent_settles::run(manager.links.clone(), manager)
    });
    spawn_supervised(&mut background, &manager, "merge queues", |manager| {
        shoal_links::merge_queue::driver::run(manager.links.clone(), manager)
    });
    spawn_supervised(&mut background, &manager, "gate", |manager| {
        shoal_gate::run(manager.gate.clone(), manager)
    });
    spawn_supervised(
        &mut background,
        &manager,
        "simulator cleanup",
        expire_simulators,
    );
    spawn_supervised(&mut background, &manager, "seed builds", |manager| {
        shoal_repositories::seed::builds::run(manager.repositories.clone(), manager)
    });
    spawn_supervised(&mut background, &manager, "seed spares", |manager| {
        shoal_repositories::seed::builds::run_spares(manager.repositories.clone(), manager)
    });
    spawn_supervised(&mut background, &manager, "seed waits", |manager| {
        shoal_repositories::seed::waits::run(manager.repositories.clone(), manager)
    });
    spawn_supervised(&mut background, &manager, "runner", |manager| {
        shoal_runner::jobs::run(manager.runner.clone(), manager)
    });
    let executable = update.as_ref().map(|update| update.executable.clone());
    spawn_supervised(
        &mut background,
        &manager,
        "latest release",
        move |manager| latest_release::run(manager, executable.clone(), http.clone()),
    );
    // A foreground daemon never restarts on a replaced binary.
    let restarts_on_update = update.is_some();
    spawn_supervised(&mut background, &manager, "hub", move |manager| {
        shoal_hub::run(manager.hub.clone(), manager, restarts_on_update)
    });
    spawn_supervised(
        &mut background,
        &manager,
        "item activity",
        poll_item_activity,
    );
    spawn_supervised(&mut background, &manager, "view", |manager| {
        view::keep_current(manager.view.clone())
    });
    let (listener, mut clients) = startup.finish(server.clone()).await;
    let mut quiescence = None;
    let mut requested_exit = None;
    // A signal may come from a shutdown or a logout, so it saves work.
    let result = loop {
        tokio::select! {
            _ = terminate.recv() => break Ok(Ending::Save),
            _ = interrupt.recv() => break Ok(Ending::Save),
            Some(requested) = exit_requested.recv() => {
                let ending = requested.ending;
                requested_exit = Some(requested);
                break Ok(ending);
            }
            _ = update_tick.tick(), if update.is_some() => {
                let replaced = update.as_mut().expect("the tick runs with an update monitor");
                if let Some(guard) = replaced.quiesce(&manager).await {
                    quiescence = Some(guard);
                    break Ok(Ending::Detach);
                }
            },
            Some(_) = clients.join_next(), if !clients.is_empty() => {},
            accepted = connections::accept(&listener) => {
                let stream = match accepted {
                    Ok(stream) => stream,
                    Err(error) => {
                        log!("stopped accepting connections: {error}");
                        break Err(error.into());
                    }
                };
                let server = server.clone();
                // An exit's attempt to quiesce holds operations off for a
                // moment, and one that waited until the daemon has exited,
                // so the loop never waits for one.
                let operation = server.manager.gates.try_owned_operation();
                clients.spawn(serve_unless_exiting(stream, server, operation));
            }
        }
    };
    // A daemon that stops accepting connections fails and leaves work
    // running for the next daemon the service manager starts. Background
    // loops run on meanwhile, so a stop the shutdown lock started finishes.
    // An exit that waited and quiesced only now finds no daemon to end,
    // so its hold on operations goes at once.
    exit_requested.close();
    while exit_requested.try_recv().is_ok() {}
    let ending = *result.as_ref().unwrap_or(&Ending::Detach);
    if let Some(requested) = &mut requested_exit {
        requested.ending_work();
    }
    // Before the links close with the background loops.
    if let Ok(Ending::Detach) = result {
        manager.hub.announce_restart(&*manager).await;
    }
    let mut stopped = manager.end_work(ending).await;
    manager.record_exit(ending, result.as_ref().err()).await;
    background.shutdown().await;
    // Aborting a run kills its process group; what it started elsewhere
    // carries its marker.
    manager.gate.stop_runs().await;
    manager.stop_remaining_work(&mut stopped).await;
    if let Some(requested) = &mut requested_exit {
        requested.answer(&manager, &stopped).await;
    }
    clients.shutdown().await;
    manager.store.shutdown().await;
    if quiescence.is_some() {
        log!("daemon executable was updated; restarting");
        return ownership.hand_off(
            &update.expect("update monitor enabled").executable.path,
            &listener,
        );
    }
    result.map(|_| ())
}

/// Open the daemon's state and reconcile it with what changed while it was
/// not running.
async fn start(
    startup: &startup::Startup,
    paths: &Paths,
    (inherited, http, host): (
        &shoal_core::env::Environment,
        shoal_http::Client,
        HostReadings,
    ),
    python: GenerateCommands,
    levels: &log::Levels,
) -> Result<Arc<Manager>> {
    let python = install_python(startup, paths, python).await;
    let opening = Manager::open_through(
        paths.clone(),
        inherited.clone(),
        http,
        Workers::Real,
        host,
        python,
    );
    let manager = startup.step("opening the state database", opening).await?;
    // Before recovery logs; the log levels loop follows later reloads.
    levels.set(manager.config().machine.log);
    startup.follow(manager.file_access.clone());
    let claims = manager.claims.release_earlier_runs();
    startup
        .step("releasing earlier runs' claims", claims)
        .await?;
    let caches = manager.agents.take_over_cache_claims();
    startup
        .step("taking over earlier work's caches", caches)
        .await?;
    startup
        .step(
            "quarantining interrupted operations",
            manager.spaces.interrupted_operations(),
        )
        .await?;
    let undecodable = manager.coordination.report_undecodable_requests();
    if let Err(error) = (startup)
        .step("reporting undecodable approval requests", undecodable)
        .await
    {
        log!("{error:#}");
    }
    // Before the gate, which carries out again an allow whose request names
    // no push.
    let pushes = async {
        let recorded = manager.links.recorded_push_approvals()?;
        manager.coordination.forget_earlier_pushes(recorded).await
    };
    if let Err(error) = (startup)
        .step("forgetting earlier runs' pushes", pushes)
        .await
    {
        log!("{error:#}");
    }
    // Before a repository move or the audit verifies the markers.
    let markers = manager.spaces.mark_worktrees_by_their_ids();
    startup
        .step("marking worktrees by their IDs", markers)
        .await?;
    // Finishing a move restores the states quarantine failed.
    let moves = manager.repositories.finish_moves(&*manager);
    if let Err(error) = startup.step("finishing repository moves", moves).await {
        log!("{error:#}");
    }
    // Before requests and the hub, whose readers take a registration
    // without an origin for one that has no origin remote.
    let origins = manager.repositories.record_missing_origins();
    startup.step("reading repositories' origins", origins).await;
    let settings = manager.repositories.split_shared_settings();
    startup
        .step("separating shared repository settings", settings)
        .await;
    // Before requests, so a leftover number selects no space. A waiting
    // CI job's entry outlives the daemon, and so does its space.
    let tasks = async {
        let queued = agent_queue::jobs::spaces(&manager.store.state());
        manager.spaces.remove_leftover_tasks(queued).await
    };
    startup
        .step("removing earlier tasks' spaces", tasks)
        .await?;
    // Before requests, so no listing of untracked worktrees names their checkouts.
    let review_runs = manager.repositories.delete_earlier_review_runs();
    (startup.step("deleting earlier releases' review runs", review_runs)).await;
    let audit = manager.spaces.audit_worktrees(&*manager);
    startup.step("auditing worktrees", audit).await?;
    // Before requests and the agent queue, which admit nothing while paused.
    let pause = manager.agents.keep_pause();
    startup.step("reading this machine's pause", pause).await?;
    let caffeine = manager.agents.keep_caffeine();
    startup
        .step("reading this machine's caffeine", caffeine)
        .await?;
    // Before requests, so no surviving start worker finds its readings held.
    let recovery_starts = manager.agents.return_recovery_starts();
    (startup.step(
        "requeueing restores admitted on old readings",
        recovery_starts,
    ))
    .await?;
    let blocked = manager.agents.release_blocked_reservations();
    startup
        .step("releasing blocked launch reservations", blocked)
        .await?;
    let removals = manager.spaces.restore_interrupted_removals();
    if let Err(error) = startup
        .step("restoring files of interrupted removals", removals)
        .await
    {
        log!("{error:#}");
    }
    let imports = manager.spaces.remove_interrupted_imports(&*manager);
    if let Err(error) = startup
        .step("removing interrupted imports' packages", imports)
        .await
    {
        log!("{error:#}");
    }
    let watches = manager.watches.finish_restores();
    if let Err(error) = startup
        .step("resuming the watches of interrupted restores", watches)
        .await
    {
        log!("{error:#}");
    }
    let gate = manager.gate.recover_gate_runs(&*manager);
    if let Err(error) = startup.step("stopping interrupted gate runs", gate).await {
        log!("{error:#}");
    }
    let sessions = manager.agents.cleanup_orphan_sessions(&*manager);
    startup.step("cleaning up orphan sessions", sessions).await;
    manager.agents.uncarry_earlier_runs(&*manager).await;
    manager.watch_earlier_runners();
    manager.start_carried_runs();
    Ok(manager)
}

/// Install the Python package that agents import, with the modules that
/// `generate` gives, after the socket is bound, and return those modules.
/// Agents still start without the package or the modules, so a failure is
/// only logged.
async fn install_python(
    startup: &startup::Startup,
    paths: &Paths,
    generate: GenerateCommands,
) -> Arc<CommandModules> {
    let generating = async { tokio::task::spawn_blocking(generate).await? };
    let commands = match startup
        .step("generating the Python package", generating)
        .await
    {
        Ok(commands) => Arc::new(commands),
        Err(error) => {
            log!("could not generate the Python package's commands: {error:#}");
            Arc::default()
        }
    };
    let state = paths.state.clone();
    let installed = commands.clone();
    let python = shoal_core::fsutil::off_runtime::run_io(move || {
        shoal_core::python::install(&state, &installed)
    });
    if let Err(error) = (startup.step("installing the Python package", python)).await {
        log!("could not install the Python package: {error:#}");
    }
    commands
}

impl Manager {
    /// Record in Shoal's log that the daemon started.
    async fn record_start(&self) {
        let mut started = ShoalEventDetails::new(ShoalEventKind::DaemonStarted);
        started.version = Some(env!("CARGO_PKG_VERSION").to_owned());
        crate::daemon::events::record_shoal(&self.store, started).await;
    }

    /// Bring the installed service definition up to date with this release,
    /// as the daemon its service manager started does, telling the user
    /// when it cannot.
    async fn refresh_service_definition(&self) {
        match crate::service::refresh(&self.paths).await {
            Ok(true) => log!("updated the installed service definition"),
            Ok(false) => {}
            Err(error) => {
                log!("service definition not updated: {error:#}");
                let message = format!(
                    "Shoal could not update its installed service definition: {error:#}; run `shoal daemon install`"
                );
                self.coordination
                    .notify(self, None, AlertKind::EnvironmentProblem, message)
                    .await;
            }
        }
    }

    /// Record in Shoal's log that the daemon exits with `ending`, after
    /// `error` when it failed: a restart where the next daemon takes over
    /// running work, else a stop.
    async fn record_exit(&self, ending: Ending, error: Option<&anyhow::Error>) {
        let kind = match (ending, error) {
            (Ending::Detach, None) => ShoalEventKind::DaemonRestarted,
            _ => ShoalEventKind::DaemonStopped,
        };
        crate::daemon::events::record_shoal_outcome(&self.store, kind, error).await;
    }
}

/// Register a manager-owned loop with panic supervision.
fn spawn_supervised<F, Fut>(
    background: &mut JoinSet<()>,
    manager: &Arc<Manager>,
    name: &'static str,
    task: F,
) where
    F: Fn(Arc<Manager>) -> Fut + Send + 'static,
    Fut: Future<Output = ()> + Send + 'static,
{
    let manager = manager.clone();
    background.spawn(supervise(name, move || task(manager.clone())));
}

/// Follow the machine's shutdowns, sleeps and whether its user walked away.
fn spawn_power_followers(background: &mut JoinSet<()>, manager: &Arc<Manager>) {
    spawn_supervised(background, manager, "shutdown lock", shutdown_lock::run);
    spawn_supervised(background, manager, "sleep lock", sleep_lock::run);
    spawn_supervised(background, manager, "walked away", walked_away::run);
}

/// Run a background loop again after it panics, so one failure cannot stop it
/// for the rest of the daemon's life.
async fn supervise<F, Fut>(name: &'static str, mut task: F)
where
    F: FnMut() -> Fut,
    Fut: Future<Output = ()>,
{
    while AssertUnwindSafe(task()).catch_unwind().await.is_err() {
        log!(
            "{name} panicked; restarting in {}s",
            RESTART_DELAY.as_secs()
        );
        tokio::time::sleep(RESTART_DELAY).await;
    }
}

async fn expire_simulators(manager: Arc<Manager>) {
    loop {
        tokio::select! {
            () = manager.leases.simulator_idled() => {}
            () = tokio::time::sleep(SIMULATOR_SWEEP_INTERVAL) => {}
        }
        let _operation = manager.gates.background_pass().await;
        let expired = manager.leases.expire_simulators();
        if let Err(error) = manager.slow_record.pass("simulator expiry", expired).await {
            log!("simulator cleanup: {error:#}");
        }
    }
}

async fn poll_item_activity(manager: Arc<Manager>) {
    let mut interval = tokio::time::interval(ITEM_ACTIVITY_SWEEP_INTERVAL);
    loop {
        interval.tick().await;
        let _operation = manager.gates.operation().await;
        manager
            .slow_record
            .pass("item activity", poll_items_once(&manager))
            .await;
    }
}

/// Poll the linked items' activity and the blockers once.
async fn poll_items_once(manager: &Manager) {
    // Blockers are unrelated items; a slow item sweep must not delay them.
    let (items, blockers) = tokio::join!(
        manager.links.poll_linked_item_activity(manager),
        manager.poll_blockers(),
    );
    if let Err(error) = items {
        log!("item activity: {error:#}");
    }
    if let Err(error) = blockers {
        log!("blockers: {error:#}");
    }
    if let Err(error) = manager.links.pass_up_delegated_activity(manager).await {
        log!("item activity for coordinators elsewhere: {error:#}");
    }
}

/// Serve one connection under `operation`, or under one taken once a
/// passing attempt to quiesce lets go, or refuse it once an exit that
/// waited holds operations off until the daemon has exited.
async fn serve_unless_exiting(
    stream: UnixStream,
    server: Server,
    operation: Option<OperationGuard>,
) {
    let gates = &server.manager.gates;
    let operation = match operation {
        Some(operation) => Some(operation),
        None => gates.operation_unless_exiting().await,
    };
    let Some(operation) = operation else {
        return connections::refuse_while_exiting(stream, gates.exiting()).await;
    };
    if let Err(error) = serve(stream, server, operation).await {
        log!("client connection: {error:#}");
    }
}

/// Answer one connection's request.
async fn serve(
    mut stream: UnixStream,
    server: Server,
    operation_guard: OperationGuard,
) -> Result<()> {
    match read_request(&mut stream).await? {
        Some((encoding, protocol_mismatch::Frame::Request(request))) => {
            serve_request(stream, encoding, server, *request, operation_guard).await
        }
        Some((encoding, protocol_mismatch::Frame::OtherProtocol { id, protocol })) => {
            let mismatches = &server.mismatches;
            (mismatches.refuse(&server.manager, &mut stream, encoding, id, protocol)).await
        }
        None => Ok(()),
    }
}

/// Answer a connection's request within its profile span, as a unit of
/// work for the slow record, in the connection's `encoding`.
async fn serve_request(
    stream: UnixStream,
    encoding: Encoding,
    server: Server,
    request: Request,
    operation_guard: OperationGuard,
) -> Result<()> {
    let name = request.method.name();
    let span = request_span(&request, &name);
    let unit = (request_units::of(&request, &name))
        .map(|unit| request_units::owned(unit, request.scope.as_ref(), &server.manager));
    let learned = unit.as_ref().map(|unit| unit.learned.clone());
    let record = server.manager.slow_record.clone();
    let answered = answer_request(
        stream,
        encoding,
        server,
        request,
        &name,
        operation_guard,
        learned,
    );
    match unit {
        Some(unit) => record.timed(unit, &span, answered).await,
        None => answered.await,
    }
}

/// Admit a connection's request `name`, resume an execution or accept it,
/// then answer it in the connection's `encoding`, recording in `learned` the
/// space its unit acts for.
async fn answer_request(
    mut stream: UnixStream,
    encoding: Encoding,
    server: Server,
    request: Request,
    name: &str,
    operation_guard: OperationGuard,
    learned: Option<slow_record::ActsFor>,
) -> Result<()> {
    let Some(_slot) = admit(&mut stream, encoding, &server, &request).await? else {
        return Ok(());
    };
    let mismatches = &server.mismatches;
    let name = format!("request {name}");
    if request.gateway.is_some() && !matches!(request.method, Method::Operation(_)) {
        let refused = answer::failure(&gateway::only_operations());
        return answer::reply(&mut stream, request.id, refused).await;
    }
    let mut operation = match request.method {
        // Wrappers from any release reattach, and their launch scope does not
        // survive the restart; the record and token they present prove ownership.
        Method::Reattach(Reattachment::Reattach(reattach)) => {
            return execution_connection::reattach(
                stream,
                Envelope {
                    protocol: request.protocol,
                    id: request.id,
                },
                server.manager.agents.clone(),
                server.manager,
                reattach,
                operation_guard,
            )
            .await;
        }
        // A hub member's link, which checks the protocol itself.
        Method::HubLink(Opening::HubLink(hello)) => {
            if request.scope.is_some() {
                let body = Body::error(
                    ErrorCode::OperationFailed,
                    "a space's processes open no hub link; only the user's own terminal or a command it runs, such as over ssh, does",
                );
                let refusal = Response::new(request.id, body);
                return encoding.write(&mut stream, &refusal).await;
            }
            // A link lasts as long as its member keeps it open, so it holds
            // no operation, which would hold off every update meanwhile.
            drop(operation_guard);
            let manager = server.manager.clone();
            shoal_hub::accept_socket_link(
                manager.hub.clone(),
                manager,
                stream,
                request.protocol,
                hello,
            )
            .await;
            return Ok(());
        }
        // Service commands end a daemon of any release.
        Method::Exit(exit) => {
            let scope = request.scope.as_ref();
            return requests::daemon::exit(
                stream,
                request.id,
                &server,
                scope,
                exit,
                operation_guard,
            )
            .await;
        }
        Method::Operation(operation) => operation,
    };
    let scope = request.scope.as_ref();
    if !(mismatches.speaks(&server.manager, &mut stream, request.id, request.protocol)).await? {
        return Ok(());
    }
    // Register before authorization so revocation either refuses this request
    // or waits for its effects before replacing its worker.
    let worker_request = scope.and_then(|token| server.manager.operations.worker_request(token));
    let sent = gateway::sender(&server.manager, scope, request.gateway.as_ref()).await;
    let device = match sent {
        Ok(gateway::Sender::Scoped) => None,
        Ok(gateway::Sender::Device(device)) => Some(device),
        Ok(gateway::Sender::Gateway) => {
            return gateway::answer(stream, &server.manager, request.id, operation).await;
        }
        Err(error) => return answer::reply(&mut stream, request.id, answer::failure(&error)).await,
    };
    let vouched = device.as_ref().map(|device| device.vouched.clone());
    let mut device = gateway::watched(device, &operation);
    let reads_only = operation.reads_only();
    let routing = elsewhere::Routing::of(&server, &operation, scope, vouched.clone())?;
    let routed = async {
        Some(
            elsewhere::route(
                &server.manager,
                routing.as_ref(),
                &operation,
                request.listing_on.as_ref(),
            )
            .await,
        )
    };
    let present = gateway::presence(device.as_deref_mut(), &stream)?;
    let Some(routed) = gateway::while_present(&server.manager, present, reads_only, routed).await
    else {
        return Ok(());
    };
    // A request the hub found no other machine for is handled here without
    // asking it again.
    let routing = match routed {
        elsewhere::Routed::Here => routing,
        elsewhere::Routed::NoMachine => None,
        elsewhere::Routed::Elsewhere(answered) => {
            let request = (request.id, scope);
            let present = gateway::presence(device.as_deref_mut(), &stream)?;
            let written = elsewhere::write(stream, &server, request, answered, operation_guard);
            return gateway::until_closed(&server.manager, present, reads_only, written).await;
        }
    };
    let routes = routing.is_some();
    let authorized = async {
        let caller = scope::sender(&server.manager, scope, vouched.as_ref()).await?;
        scope::confine(&server.manager, caller, &mut operation).await
    };
    let caller = match authorized.await {
        Ok(caller) => caller,
        Err(error) => {
            let failed = elsewhere::Failed {
                error: &error,
                refused: answer::refusal(&error),
                routing,
                caller: None,
                operation: operation_guard,
            };
            let present = gateway::presence(device.as_deref_mut(), &stream)?;
            let answered = elsewhere::answer(stream, &server, request.id, failed);
            return gateway::until_closed(&server.manager, present, reads_only, answered).await;
        }
    };
    if let (Some(learned), Some(space)) = (&learned, request_units::acted_for(&operation, &caller))
    {
        learned.set(space);
    }
    // Its scope narrowed what it names to IDs, which every machine reads.
    let routing = match routes {
        true => elsewhere::Routing::of(&server, &operation, scope, vouched)?,
        false => None,
    };
    let answer = requests::operation(&server, operation, &caller, scope);
    let answer = log::when_slow(&name, answer);
    let present = gateway::presence(device.as_deref_mut(), &stream)?;
    let answer = unless_abandoned(&mut stream, &name, reads_only, answer);
    let answer = gateway::while_present(&server.manager, present, reads_only, answer);
    let Some(answer) = answer.await else {
        return Ok(());
    };
    match answer {
        Ok(answer::Answer::Failed(error)) | Err(error) => {
            let failed = elsewhere::Failed {
                error: &error,
                refused: answer::failure(&error),
                routing,
                caller: Some(caller),
                operation: operation_guard,
            };
            let present = gateway::presence(device.as_deref_mut(), &stream)?;
            let answered = elsewhere::answer(stream, &server, request.id, failed);
            gateway::until_closed(&server.manager, present, reads_only, answered).await
        }
        Ok(answer) => {
            if let (Some(worker), answer::Answer::Body(body)) = (worker_request.as_ref(), &answer) {
                worker.answered(body);
            }
            let present = gateway::presence(device.as_deref_mut(), &stream)?;
            let sent = answer.send(stream, request.id, &server.manager, operation_guard);
            gateway::until_closed(&server.manager, present, reads_only, sent).await
        }
    }
}

/// The request's answer, or `None` once its client hung up first on a
/// request that only reads state, which cancels it. One that changes state
/// finishes, so a hangup never leaves it half done.
async fn unless_abandoned<T>(
    stream: &mut UnixStream,
    name: &str,
    reads_only: bool,
    answer: impl Future<Output = T>,
) -> Option<T> {
    if !reads_only {
        return Some(answer.await);
    }
    tokio::select! {
        answer = answer => Some(answer),
        () = answer::hangup(stream) => {
            log!("cancelled {name}: its client hung up");
            None
        }
    }
}

/// The client's request, in the encoding its connection chose, or `None`
/// once an unreadable one was refused.
async fn read_request(
    stream: &mut UnixStream,
) -> Result<Option<(Encoding, protocol_mismatch::Frame)>> {
    let opening = timeout(timing::REQUEST_READ_TIMEOUT, protocol::read_opening(stream)).await?;
    let (encoding, error) = match opening {
        Ok((encoding, payload)) => match read_frame(encoding, &payload) {
            Ok(frame) => return Ok(Some((encoding, frame))),
            Err(error) => (encoding, error),
        },
        Err(error) => (Encoding::MessagePack, error),
    };
    let response = Response::new(0, Body::error(ErrorCode::InvalidRequest, error));
    encoding.write(stream, &response).await?;
    Ok(None)
}

/// The request `payload`, a frame in `encoding`, holds. Only a member's hub
/// link opens in JSON, as every release reads its opening.
fn read_frame(encoding: Encoding, payload: &[u8]) -> Result<protocol_mismatch::Frame> {
    let frame = protocol_mismatch::read(encoding, payload)?;
    if let (Encoding::Json, protocol_mismatch::Frame::Request(request)) = (encoding, &frame) {
        ensure!(
            matches!(request.method, Method::HubLink(_)),
            "only a hub link opens a connection in JSON"
        );
    }
    Ok(frame)
}

/// A profile span over the request `name`, except one that keeps its
/// connection.
fn request_span(request: &Request, name: &str) -> Option<crate::profile::Span> {
    if request.method.holds_connection() {
        None
    } else {
        crate::profile::span("request", || name.to_owned())
    }
}

/// The connection slot the request keeps, or `None` once it was refused.
async fn admit(
    stream: &mut UnixStream,
    encoding: Encoding,
    server: &Server,
    request: &Request,
) -> Result<Option<connections::Slot>> {
    match server.capacity.admit(&request.method) {
        Ok(slot) => Ok(Some(slot)),
        // Their clients take a reply as final but wait for a free slot this way.
        Err(_) if request.method.retries_when_closed() => Ok(None),
        Err(error) => {
            let body = Body::error(ErrorCode::OperationFailed, format!("{error:#}"));
            encoding
                .write(stream, &Response::new(request.id, body))
                .await?;
            Ok(None)
        }
    }
}

#[cfg(test)]
mod tests;
