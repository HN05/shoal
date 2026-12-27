//! Opening the daemon's [`Manager`] and keeping its configuration.
use crate::paths::StateFiles;

use crate::{config::Config, daemon::store::Store, paths::Paths};
use anyhow::Result;
use shoal_core::host_readings::HostReadings;
use shoal_daemon_base::forge_access::ForgeAccess;
use shoal_daemon_base::operations::Operations;
use std::sync::Arc;

use super::Manager;

mod worker_records;

/// The workers a daemon starts. A test daemon starts fake ones that tests
/// drive, and discovers none of the machine's terminal hosts. Tests choose
/// it as they open a daemon, rather than through the `test-support` feature,
/// which a workspace test build gives the `shoal` binary too.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Workers {
    Real,
    #[cfg(any(test, feature = "test-support"))]
    Fake,
}

fn acts_on_global_config(paths: &Paths) -> bool {
    crate::config_file::refuse_user_config(&Config::path(paths)).is_ok()
}

impl Manager {
    /// The manager of the daemon's state, for a daemon that inherited
    /// `inherited`, sending HTTP requests directly and reading a fixed host,
    /// with its view kept current, for tests.
    #[cfg(any(test, feature = "test-support"))]
    pub async fn open(
        paths: Paths,
        inherited: shoal_core::env::Environment,
        workers: Workers,
    ) -> Result<Arc<Self>> {
        let http = shoal_http::Client::new(&shoal_http::Proxies::default())?;
        let python = Arc::default();
        let manager = Self::open_through(
            paths,
            inherited,
            http,
            workers,
            HostReadings::fixed(),
            python,
        )
        .await?;
        // Keep the view current after each batch, as a daemon does, so its
        // check runs in every test.
        tokio::spawn(super::view::keep_current_while_held(Arc::downgrade(
            &manager.view,
        )));
        Ok(manager)
    }

    /// The manager of the daemon's state under `paths`, for a daemon that
    /// inherited `inherited`, sending its HTTP requests through `http` and
    /// reading the machine through `host`, and whose agents import the CLI's
    /// `python` modules.
    pub async fn open_through(
        paths: Paths,
        inherited: shoal_core::env::Environment,
        http: shoal_http::Client,
        workers: Workers,
        host: HostReadings,
        python: Arc<shoal_core::python::CommandModules>,
    ) -> Result<Arc<Self>> {
        paths.prepare()?;
        let config = Config::load(&paths)?;
        let disk_reserve = super::disk::Reserve::new(&paths.state, host.clone());
        let disk_ready = disk_reserve.ready(&config.machine.overload.disk);
        let store = Store::open(paths.database(), super::schemas::SCHEMAS).await?;
        let config_state = Arc::new(super::config_state::ConfigState::new(config, inherited));
        let notifications = Arc::new(super::notifications::Notifications::new(store.clone()));
        let gates = Arc::new(super::gates::Gates::default());
        let inventories = crate::process::identity::Inventories::default();
        let slow_record = Arc::new(shoal_daemon_base::slow_record::SlowRecord::default());
        let signals = Arc::new(super::signals::Signals::default());
        let claims = Arc::new(super::claims::Claims::new(store.clone(), signals.clone()));
        let forges = Arc::new(ForgeAccess::new(
            store.clone(),
            gates.clone(),
            config_state.clone(),
            http.clone(),
        ));
        let operations = Arc::new(Operations::new(
            paths.clone(),
            gates.clone(),
            store.clone(),
            worker_records::records(),
        ));
        let shared_polls = Arc::new(shoal_daemon_base::shared_polls::SharedPolls::default());
        let shared_limits = Arc::new(shoal_daemon_base::shared_limits::SharedLimits::default());
        match workers {
            Workers::Real => {}
            #[cfg(any(test, feature = "test-support"))]
            Workers::Fake => operations.fake_workers(),
        }
        let leases = shoal_leases::Leases::new(
            store.clone(),
            gates.clone(),
            claims.clone(),
            config_state.clone(),
            notifications.clone(),
            Arc::new(super::lease_service::DaemonRecords),
            host.clone(),
        );
        let hub = Arc::new(shoal_hub::Hub::new(
            store.clone(),
            signals.clone(),
            gates.clone(),
            slow_record.clone(),
            claims.clone(),
            config_state.clone(),
            notifications.clone(),
            paths.clone(),
            Arc::new(super::hub_service::HubRecords),
            http,
            shared_polls.clone(),
            shared_limits.clone(),
            host.clone(),
        ));
        let file_access = Arc::new(super::file_access::FileAccess::default());
        let space_removals = crate::daemon::removing::Removing::default();
        let coordination_records = super::coordination_service::CoordinationRecords {
            removing: space_removals.clone(),
            notices: super::hub_service::notices::NoticeWriter(
                acts_on_global_config(&paths).then(|| config_state.clone()),
            ),
        };
        let agent_alerts = Arc::new(super::agent_service::AgentAlerts(
            coordination_records.clone(),
        ));
        let restart_failures =
            shoal_agents::restarts::failures::Failures::new(agent_alerts.clone());
        let space_records: Arc<dyn shoal_spaces::daemon::Records> =
            Arc::new(super::space_service::SpaceRecords::new(
                coordination_records.clone(),
                config_state.clone(),
                restart_failures.clone(),
            ));
        let runner = Arc::new(shoal_runner::Runner::new(
            store.clone(),
            gates.clone(),
            slow_record.clone(),
            claims.clone(),
            config_state.clone(),
            notifications.clone(),
            forges.clone(),
            Arc::new(super::runner_service::RunnerRecords(space_records.clone())),
            paths.clone(),
        ));
        let links = Arc::new(shoal_links::Links::new(
            store.clone(),
            gates.clone(),
            slow_record.clone(),
            claims.clone(),
            config_state.clone(),
            notifications.clone(),
            signals.clone(),
            file_access.clone(),
            forges.clone(),
            operations.clone(),
            Arc::new(super::links::records::LinkRecords(
                coordination_records.clone(),
            )),
            shared_polls,
        ));
        let repositories = Arc::new(shoal_repositories::Repositories::new(
            store.clone(),
            gates.clone(),
            slow_record.clone(),
            claims.clone(),
            config_state.clone(),
            notifications.clone(),
            file_access.clone(),
            forges.clone(),
            paths.clone(),
            inventories.clone(),
            Arc::new(super::repositories::RepositoryRecords(
                space_records.clone(),
            )),
        ));
        let agents = Arc::new(shoal_agents::Agents::new(
            store.clone(),
            gates.clone(),
            slow_record.clone(),
            claims.clone(),
            config_state.clone(),
            signals.clone(),
            notifications.clone(),
            file_access.clone(),
            operations.clone(),
            paths.clone(),
            python,
            inventories.clone(),
            shared_limits,
            Arc::new(super::agent_service::AgentRecords),
            Arc::new(super::agent_service::SpaceRemovals(space_removals.clone())),
            agent_alerts,
            restart_failures,
            Arc::new(super::agent_service::AgentCompletions(
                space_records.clone(),
            )),
            // Tests inject hosts and never discover or close the user's
            // sessions.
            if operations.fakes() {
                Vec::new()
            } else {
                crate::sessions::hosts()
            },
            host.clone(),
        ));
        if !disk_ready {
            agents.agent_queue().stop_for_disk_space();
        }
        let reviews = Arc::new(shoal_reviews::Reviews::new(
            store.clone(),
            gates.clone(),
            claims.clone(),
            Arc::new(super::review_service::ReviewRecords),
        ));
        let gate = Arc::new(shoal_gate::Gate::new(
            store.clone(),
            slow_record.clone(),
            claims.clone(),
            forges.clone(),
            operations.clone(),
            Arc::new(super::gate_service::GatedRequests),
            paths.clone(),
            config_state.inherited().clone(),
            inventories.clone(),
        ));
        let apps = shoal_apps::Apps::new(store.clone(), config_state.clone());
        let devices = shoal_devices::Devices::new(
            store.clone(),
            Arc::new(super::devices_service::DeviceEntries),
        );
        let gateway = shoal_devices::gateway_credential()?;
        let demos = shoal_demos::Demos::new(
            store.clone(),
            (paths.clone(), config_state.inherited().clone()),
            gates.clone(),
            inventories.clone(),
        );
        let skills = Arc::new(shoal_skills::Skills::new(
            config_state.clone(),
            notifications.clone(),
            paths.home.clone(),
            shoal_core::env::agent_config_environment(config_state.inherited()),
            paths.source_clones(),
            paths.skill_edits(),
        ));
        let coordination = shoal_coordination::Coordination::new(
            store.clone(),
            gates.clone(),
            claims.clone(),
            config_state.clone(),
            notifications.clone(),
            signals.clone(),
            operations.clone(),
            Arc::new(coordination_records),
        );
        let usage = Arc::new(shoal_usage::Meter::new(
            store.clone(),
            paths.clone(),
            config_state.inherited().clone(),
            notifications.clone(),
        ));
        let watches = Arc::new(shoal_watches::Watches::new(
            store.clone(),
            gates.clone(),
            slow_record.clone(),
            Arc::new(super::watching::WatchRecords),
        ));
        let spaces = shoal_spaces::Spaces::new(
            store.clone(),
            gates.clone(),
            slow_record.clone(),
            claims.clone(),
            config_state.clone(),
            notifications.clone(),
            signals.clone(),
            paths.clone(),
            file_access.clone(),
            forges.clone(),
            operations.clone(),
            inventories.clone(),
            space_removals,
            space_records,
        );
        let view = Arc::new(super::view::View::new(store.clone(), spaces.reader()));
        let manager = Arc::new(Self {
            disk_status: tokio::sync::watch::channel(None).0,
            disk_reserve,
            host,
            config_state,
            notifications,
            leases,
            runner,
            store,
            gates,
            claims,
            paths,
            operations,
            coordination,
            spaces,
            signals,
            agents,
            repositories,
            links,
            reviews,
            gate,
            file_access,
            hub,
            apps,
            devices,
            gateway,
            demos,
            skills,
            usage,
            watches,
            forges,
            open_items: Default::default(),
            inventories,
            slow_record,
            view,
        });
        manager.report_config_diagnostics().await;
        Ok(manager)
    }

    /// This daemon as the spaces' interface, which their operations that go
    /// on in the background keep.
    pub fn daemon(self: &Arc<Self>) -> Arc<dyn shoal_spaces::daemon::Daemon> {
        self.clone()
    }

    /// The global config as last loaded; see [`super::config_state::ConfigState::current`].
    pub fn config(&self) -> Arc<Config> {
        self.config_state.current()
    }

    /// Whether this daemon acts on what the global config sets up for the
    /// machine, such as its triggers, listeners and hub role: a development
    /// build leaves those of the user's own config to the installed Shoal,
    /// whose daemon acts on them.
    pub(crate) fn acts_on_global_config(&self) -> bool {
        acts_on_global_config(&self.paths)
    }

    /// Make `config` the one later operations read. Changed overload
    /// settings or memory limit withdraw recovery readiness before anything
    /// can read them, so a waiting agent needs a fresh healthy interval under
    /// the new thresholds.
    pub fn publish_config(&self, config: Config) {
        if super::overload::protection_changed(&self.config(), &config) {
            self.agents.overload_recovery().reset();
        }
        self.config_state.publish(config);
        self.runner.wake_triggers();
    }

    /// Apply usable values from the current global files to later operations.
    pub async fn reload_config(&self) -> Result<()> {
        let _reload = self.config_state.lock_reload().await;
        let paths = self.paths.clone();
        let config = tokio::task::spawn_blocking(move || Config::load_settled(&paths)).await??;
        self.publish_config(config);
        self.report_config_diagnostics().await;
        Ok(())
    }
    async fn report_config_diagnostics(&self) {
        let config = self.config();
        let files = [
            Config::path(&self.paths),
            shoal_core::config::Shared::path(&self.paths),
        ];
        for diagnostic in self
            .config_state
            .new_config_diagnostics(files, &config.diagnostics)
        {
            self.notifications
                .notify_user(shoal_daemon_base::alerts::NewAlert::shoal(
                    shoal_protocol::alerts::AlertKind::ConfigIgnored,
                    shoal_daemon_base::notifications::About::named(None),
                    diagnostic.message(),
                ))
                .await;
        }
    }
}

#[cfg(test)]
mod tests;
