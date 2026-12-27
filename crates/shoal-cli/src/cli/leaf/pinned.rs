//! The commands whose JSON output a pin holds, and what the Python
//! package's generator reads of each.
use super::{Effect, LeafCommand};
use crate::cli::{
    args::{
        approvals, changes, ci, conversations, coordination, create, integration, internal, items,
        lifecycle, merge, network, repository, resources, run, service, sessions, space, threads,
        transfer, workspace,
    },
    python_package::{Output, Passthrough},
};

/// Call the macro `$callback` with each pinned command: the name of its pin
/// test and its arguments' type, then the builder of its samples where a
/// test builds them instead of reading its golden samples file.
macro_rules! with_pinned_commands {
    ($callback:ident) => {
        $callback! {
            absorb: lifecycle::AbsorbArgs,
            acquire_containers: resources::AcquireContainersArgs,
            acquire_hold: resources::AcquireHoldArgs,
            acquire_port: resources::AcquirePortArgs,
            acquire_repo: resources::AcquireRepoArgs,
            acquire_resource: resources::AcquireResourceArgs,
            acquire_secret: resources::AcquireSecretArgs,
            acquire_sim: resources::AcquireSimArgs,
            alert_clear: coordination::AlertClearArgs,
            alert_list: coordination::AlertListArgs,
            alert_withdraw: coordination::AlertWithdrawArgs,
            amend: conversations::AmendArgs,
            approvals: approvals::ApprovalsArgs => samples::approvals::shown(),
            approvals_withdraw: approvals::WithdrawArgs => samples::approvals::requests(),
            caffeinate: sessions::CaffeinateArgs,
            attach: sessions::AttachArgs,
            branch_base: changes::BranchBaseArgs,
            branch_base_clear: changes::BaseClearArgs,
            branch_base_set: changes::BaseSetArgs,
            branch_create: changes::BranchCreateArgs,
            branch_delete: changes::BranchDeleteArgs,
            branch_ls: changes::BranchLsArgs,
            branch_rename: changes::BranchRenameArgs,
            catalog: resources::CatalogArgs,
            cd: workspace::CdArgs,
            checkpoint: workspace::CheckpointArgs,
            ci_approve: ci::CiApproveArgs,
            ci_cancel: ci::CiCancelArgs,
            ci_ls: ci::ListArgs,
            ci_rerun: ci::CiRerunArgs,
            ci_run: ci::RunArgs,
            cleanup: lifecycle::CleanupArgs,
            cleanup_branches: lifecycle::CleanupBranchesArgs,
            cleanup_caches: lifecycle::CleanupCachesArgs,
            cleanup_outputs: lifecycle::CleanupOutputsArgs,
            cleanup_spaces: lifecycle::CleanupSpacesArgs,
            config_check: service::ConfigCheckArgs,
            config_install: service::ConfigInstallArgs,
            config_reference: service::ConfigReferenceArgs,
            config_reload: service::ConfigReloadArgs,
            config_reset: service::ConfigResetArgs,
            config_set: service::ConfigSetArgs,
            config_show: service::ConfigShowArgs,
            config_unset: service::ConfigUnsetArgs,
            conflicts: changes::ConflictsArgs,
            contribute: create::ContributeArgs,
            convert_agent: create::ConvertAgentArgs,
            daemon_dump: service::DaemonDumpArgs,
            daemon_install: service::DaemonInstallArgs,
            daemon_restart: service::DaemonRestartArgs,
            daemon_slow: service::DaemonSlowArgs,
            daemon_start: service::DaemonStartArgs,
            daemon_stop: service::DaemonStopArgs,
            demo_ls: sessions::DemoLsArgs,
            demo_open: sessions::DemoOpenArgs,
            demo_screen: sessions::DemoScreenArgs,
            demo_send: sessions::DemoSendArgs,
            demo_start: sessions::DemoStartArgs,
            demo_stop: sessions::DemoStopArgs,
            diff: changes::DiffArgs,
            done: coordination::DoneArgs,
            edits: coordination::EditsArgs,
            edits_claim: coordination::EditsClaimArgs,
            edits_unclaim: coordination::EditsUnclaimArgs,
            files: coordination::FilesArgs,
            files_add: coordination::FilesAddArgs,
            files_cp: coordination::FilesCpArgs,
            files_rm: coordination::FilesRmArgs,
            forge_api: repository::ApiArgs,
            forge_capabilities: repository::CapabilitiesArgs,
            forge_download: repository::DownloadArgs,
            forge_reactions: repository::ReactionsArgs,
            history_sim: resources::HistorySimArgs,
            inbox: space::InboxArgs,
            internal_env: internal::EnvArgs => samples::environment::exported(),
            internal_events: internal::EventsArgs => samples::events::items(),
            interrupt: lifecycle::InterruptArgs,
            issue_close: changes::IssueCloseArgs,
            issue_edit: changes::IssueEditArgs,
            issue_ls: changes::IssueLsArgs,
            issue_open: changes::IssueOpenArgs,
            issue_reopen: changes::IssueReopenArgs,
            label_create: repository::LabelCreateArgs,
            label_rm: repository::LabelRmArgs,
            label_edit: repository::LabelEditArgs,
            label_ls: repository::LabelLsArgs,
            leases: resources::LeasesArgs,
            link: items::LinkArgs,
            list: space::ListArgs,
            log: space::LogArgs => samples::log::entries(),
            lua_path: integration::LuaPathArgs,
            merge: merge::MergeArgs,
            network_join: network::JoinArgs,
            network_leave: network::NetworkLeaveArgs,
            network_ls: network::NetworkLsArgs,
            network_pair: network::NetworkPairArgs,
            network_rename: network::NetworkRenameArgs,
            network_revoke: network::NetworkRevokeArgs,
            r#move: transfer::MoveArgs,
            pause: sessions::PauseArgs,
            pr_close: changes::PrCloseArgs,
            pr_edit: changes::PrEditArgs,
            pr_ls: changes::PrLsArgs,
            pr_open: changes::PrOpenArgs,
            pr_reopen: changes::PrReopenArgs,
            pr_revert: changes::PrRevertArgs,
            pr_review: changes::PrReviewArgs,
            pr_reviewers: changes::PrReviewersArgs,
            pr_update: changes::PrUpdateArgs,
            progress: coordination::ProgressArgs,
            python_path: integration::PythonPathArgs,
            queue: sessions::QueueArgs,
            queue_cancel: sessions::QueueCancelArgs,
            queue_start: sessions::QueueStartArgs,
            react: conversations::ReactArgs,
            ready: items::ReadyArgs,
            refresh: workspace::RefreshArgs,
            release: resources::ReleaseEveryArgs,
            release_containers: resources::ReleaseContainersArgs,
            release_hold: resources::ReleaseHoldArgs,
            release_port: resources::ReleasePortArgs,
            release_repo: resources::ReleaseRepoArgs,
            release_resource: resources::ReleaseResourceArgs,
            release_secret: resources::ReleaseSecretArgs,
            release_sim: resources::ReleaseSimArgs,
            set: space::SetArgs,
            reparent: space::ReparentArgs,
            repo_add: repository::RepoAddArgs,
            repo_config: repository::RepoConfigArgs,
            repo_ls: repository::RepoLsArgs,
            repo_move: repository::RepoMoveArgs,
            repo_rename: repository::RepoRenameArgs,
            repo_rm: repository::RepoRmArgs,
            repo_share: repository::RepoShareArgs,
            repo_sync: repository::RepoSyncArgs,
            repo_unshare: repository::RepoUnshareArgs,
            resolve: conversations::ResolveArgs,
            restart: sessions::RestartArgs,
            restore: sessions::RestoreArgs,
            resume: sessions::ResumeArgs,
            review_cancel: changes::ReviewCancelArgs,
            review_ls: changes::ReviewLsArgs,
            review_publish: changes::ReviewPublishArgs,
            review_request: changes::ReviewRequestArgs,
            review_submit: changes::ReviewSubmitArgs,
            review_vouch: changes::ReviewVouchArgs,
            rm: lifecycle::RmArgs,
            run: run::RunArgs,
            send: coordination::SendArgs,
            setup: workspace::SetupArgs,
            skill: integration::SkillArgs,
            skill_add: integration::SkillAddArgs,
            skill_ls: integration::SkillLsArgs,
            skill_rm: integration::SkillRmArgs,
            sleep: coordination::SleepArgs,
            start: create::StartArgs,
            status: space::StatusArgs,
            stop: lifecycle::StopArgs,
            thread_add: threads::ThreadAddArgs,
            thread_forward: threads::ThreadForwardArgs,
            thread_invite: threads::ThreadInviteArgs,
            thread_list: threads::ThreadListArgs,
            thread_open: threads::ThreadOpenArgs,
            thread_remove: threads::ThreadRemoveArgs,
            thread_switch: threads::ThreadSwitchArgs,
            trigger_ls: sessions::TriggerLsArgs,
            trigger_pause: sessions::TriggerPauseArgs,
            trigger_resume: sessions::TriggerResumeArgs,
            trigger_run: sessions::TriggerRunArgs,
            unlink: items::UnlinkArgs,
            unmerge: changes::UnmergeArgs,
            unpause: sessions::UnpauseArgs,
            unwatch: items::UnwatchArgs,
            update: service::UpdateArgs,
            view: items::ViewArgs,
            watch: items::WatchArgs,
            worktree_add: workspace::WorktreeAddArgs,
            worktree_ls: workspace::WorktreeLsArgs,
            worktree_read: workspace::WorktreeReadArgs,
            worktree_release: workspace::WorktreeReleaseArgs,
            worktree_rm: workspace::WorktreeRmArgs,
            worktree_write: workspace::WorktreeWriteArgs,
        }
    };
}

#[cfg(test)]
pub(super) use with_pinned_commands;

macro_rules! outputs {
    ($($test:ident: $command:ty $(=> $samples:expr)?,)*) => {
        /// Each pinned command's output, in the order of the list.
        pub(in crate::cli) fn outputs() -> Vec<Output> {
            vec![$(output_of::<$command>()),*]
        }
    };
}

with_pinned_commands!(outputs);

macro_rules! effects {
    ($($test:ident: $command:ty $(=> $samples:expr)?,)*) => {
        /// The effect of the command at `path`; none for one that no user
        /// or agent runs by hand.
        pub(in crate::cli) fn effect_of(path: &[String]) -> Option<Effect> {
            let effects = [
                $((<$command>::PATH, <$command>::EFFECT),)*
                (space::OpenArgs::PATH, space::OpenArgs::EFFECT),
                (workspace::EditArgs::PATH, workspace::EditArgs::EFFECT),
                (workspace::HomeArgs::PATH, workspace::HomeArgs::EFFECT),
            ];
            let of = |(named, _): &(&[&str], Effect)| *named == path;
            effects.into_iter().find(of).map(|(_, effect)| effect)
        }
    };
}

with_pinned_commands!(effects);

fn output_of<C: LeafCommand>() -> Output {
    Output {
        path: C::PATH,
        schema: shoal_protocol::written_schema::of::<C::Output>(),
        lines: prints_lines::<C>(),
        passthrough: passthrough(C::PATH),
    }
}

/// Whether `C` prints a stream of JSON lines, each of its output type.
fn prints_lines<C: LeafCommand>() -> bool {
    [
        internal::EventsArgs::PATH,
        service::DaemonDumpArgs::PATH,
        space::LogArgs::PATH,
    ]
    .contains(&C::PATH)
}

/// The arguments that make the command at `path` print what it runs
/// instead of its output.
fn passthrough(path: &[&str]) -> &'static [Passthrough] {
    match path {
        ["run"] => &["name", "args"],
        _ => &[],
    }
}
