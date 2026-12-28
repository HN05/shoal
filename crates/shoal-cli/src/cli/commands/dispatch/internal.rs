use anyhow::{Context as _, Result};
use shoal_protocol::executions::TrackedAgent;
use shoal_workers::agent_hooks;
use shoal_workers::hosting;

use crate::{
    cli::{
        args::internal::*,
        commands::{approvals, environment, events, menu, sessions},
        context::Context,
    },
    sessions::HostName,
};
use shoal_protocol::space_names::SpaceSelector;

mod arrivals;

/// Run `command`, which `state_version`, the version of the state this
/// build's daemon writes, answers when it asks for it.
pub(in crate::cli::commands) async fn run(
    ctx: Context,
    command: InternalCommand,
    state_version: i64,
) -> Result<i32> {
    match command {
        InternalCommand::Events(args) => {
            events::run(&ctx.typed(&args), args.follow, args.after).await
        }
        InternalCommand::Env(args) => {
            environment::run(&ctx.typed(&args), args.space, args.revoke).await
        }
        InternalCommand::MenuRows(MenuRowsArgs { view }) => menu::print_rows(&ctx, view).await,
        InternalCommand::MenuNext(MenuNextArgs {}) => menu::print_next(&ctx),
        InternalCommand::StateVersion(StateVersionArgs {}) => {
            outln!("{state_version}");
            Ok(0)
        }
        InternalCommand::ApprovalRows(ApprovalRowsArgs { space }) => {
            approvals::print_rows(&ctx, space).await
        }
        InternalCommand::SpaceOverview(args) => {
            super::super::overview::preview(&ctx, &args.space).await
        }
        InternalCommand::EntityDetails(args) => {
            super::super::path_views::pick::preview(&ctx, args.entity, args.space).await
        }
        InternalCommand::ApprovalDecide(args) => {
            approvals::decide_row(&ctx.typed(&args), &args.row, args.decision).await
        }
        InternalCommand::ProxyReport(ProxyReportArgs { report }) => {
            shoal_workers::wrapper_requests::send_relayed(&ctx.paths, &report).await
        }
        InternalCommand::AgentState(args) => {
            let ctx = ctx.typed(&args);
            let report = (args.state, args.ends_turn);
            agent_hooks::turns::report_state(ctx.caller(), &ctx, args.space, report).await
        }
        InternalCommand::Edit(EditHookArgs { integration }) => {
            agent_hooks::edits::report(&ctx.paths, integration).await
        }
        InternalCommand::CheckWrites(CheckWritesArgs { integration }) => {
            agent_hooks::edits::check_writes(&ctx.paths, integration).await
        }
        InternalCommand::RefusedCall(RefusedCallArgs { integration }) => {
            agent_hooks::refused_calls::handle(integration)
        }
        InternalCommand::Plan(PlanArgs { integration, space }) => {
            agent_hooks::plan::report(ctx.caller(), space, integration).await
        }
        InternalCommand::TurnFailed(args) => {
            let ctx = ctx.typed(&args);
            agent_hooks::turns::report_failure(ctx.caller(), &ctx, args.space, args.integration)
                .await
        }
        InternalCommand::TurnInterrupted(args) => {
            let ctx = ctx.typed(&args);
            let (space, integration) = (args.space, args.integration);
            agent_hooks::turns::report_interrupt(ctx.caller(), &ctx, space, integration).await
        }
        InternalCommand::Wake(WakeArgs {
            agent,
            space,
            handed_over,
            resume,
        }) => agent_hooks::delivery::wake(ctx.caller(), agent, space.or(handed_over), resume).await,
        InternalCommand::Deliver(DeliverArgs { integration }) => {
            agent_hooks::delivery::deliver(ctx.caller(), integration).await
        }
        InternalCommand::SubagentStart(SubagentStartArgs {}) => {
            agent_hooks::subagents::start(ctx.caller()).await
        }
        InternalCommand::Subagent(SubagentArgs { integration, space }) => {
            agent_hooks::subagents::report(ctx.caller(), space, integration).await
        }
        InternalCommand::WorktreeCreate(WorktreeCreateArgs {}) => {
            agent_hooks::worktrees::create(ctx.caller()).await
        }
        InternalCommand::WorktreeRemove(args) => {
            let ctx = ctx.typed(&args);
            agent_hooks::worktrees::remove(&ctx.paths, &ctx).await
        }
        InternalCommand::PlaceWatch(PlaceWatchArgs {
            host,
            workspace,
            place,
            instance,
            kept_at,
        }) => {
            let place = crate::terminal::Watched {
                id: place,
                workspace,
                instance,
            };
            shoal_workers::watchers::watch(ctx.caller(), host, place, kept_at).await
        }
        InternalCommand::HerdrWatch(HerdrWatchArgs { workspace, tab }) => {
            let place = crate::terminal::Watched {
                id: tab,
                workspace,
                instance: None,
            };
            shoal_workers::watchers::watch(ctx.caller(), HostName::Herdr, place, None).await
        }
        InternalCommand::Merge(MergeWorkerArgs { result, plan }) => {
            crate::operations::merge_worker(ctx.caller(), plan, result).await
        }
        InternalCommand::CopyIgnored(CopyIgnoredArgs { exclude, setup_cmd }) => {
            shoal_workers::copy_ignored::copy_ignored_worker(
                &exclude,
                setup_cmd,
                ctx.paths.is_scoped(),
            )
            .await
        }
        InternalCommand::Detached(DetachedArgs {
            workspace,
            log,
            agent,
            model,
            mode,
            narrowing,
            new_session,
            job,
            jobserver,
            engine_socket,
            engine_upstream,
            restores,
            acp,
            command,
        }) => {
            let agent = agent.map(|name| TrackedAgent {
                name,
                model: model.into(),
                mode,
                narrowing,
                new_session,
            });
            shoal_workers::execution::run_detached_wrapper(
                ctx.caller(),
                workspace,
                log,
                command,
                agent,
                (job, restores, acp),
                (jobserver, engine_proxy(engine_socket, engine_upstream)),
            )
            .await
        }
        InternalCommand::Runner(RunnerArgs {
            run,
            workspace,
            result,
            key,
            configured,
            now,
            directory,
            arrived_at,
            command,
        }) => {
            let command_run = shoal_workers::execution::CommandRun {
                directory,
                key,
                configured,
                now,
            };
            let ids = (run, workspace, result.as_path());
            let run = (command_run, arrived_at);
            shoal_workers::handed_runs::serve(ctx.caller(), ids, command, run).await
        }
        InternalCommand::FollowRun(FollowRunArgs {
            run,
            stdout,
            stderr,
        }) => {
            let output = shoal_protocol::handed_runs::RunOutput { stdout, stderr };
            shoal_workers::handed_runs::follow(&ctx.paths, run, output).await
        }
        InternalCommand::SecretTool(SecretToolArgs {
            launchers,
            tool,
            args,
        }) => shoal_workers::secrets::run_tool(ctx.caller(), &launchers, &tool, args).await,
        InternalCommand::PushGate(PushGateArgs { remote, url }) => {
            shoal_workers::push_gate::serve(ctx.caller(), remote, url).await
        }
        InternalCommand::GitCredential(GitCredentialArgs { operation }) => {
            shoal_workers::git_credential::answer(&ctx.paths, operation).await
        }
        InternalCommand::QueueStart(QueueStartArgs { entry }) => {
            crate::queued_starts::run(ctx.caller(), entry).await
        }
        InternalCommand::ResumeHere(ResumeHereArgs { execution }) => {
            super::super::resume_here::run(&ctx, &execution).await
        }
        InternalCommand::Operation(OperationArgs {}) => crate::operations::run(ctx.caller()).await,
        InternalCommand::Gateway(GatewayArgs {}) => {
            let http = ctx.http.get()?.clone();
            shoal_gateway::run((*ctx.paths).clone(), http, tokio::io::stdin()).await?;
            Ok(0)
        }
        InternalCommand::ImportMoved(args) => arrivals::import(ctx, args).await,
        InternalCommand::PlaceSessions(args) => arrivals::place_sessions(ctx, args).await,
        InternalCommand::Launch(LaunchArgs { file }) => crate::terminal::run_launch(&file),
        InternalCommand::TakeOver(TakeOverArgs {
            workspace,
            agent,
            model,
            mode,
            narrowing,
            connection,
            saved,
            log,
            first_launch,
        }) => {
            let taken = shoal_workers::execution::TakenOver {
                workspace,
                // The wrapper it continues registered the agent's start.
                agent: TrackedAgent {
                    name: agent,
                    model: model.into(),
                    mode,
                    narrowing,
                    new_session: None,
                },
                connection,
                saved: saved.map(|saved| *saved),
                log,
                first_launch: (!first_launch.is_empty()).then_some(first_launch),
            };
            shoal_workers::execution::take_over(ctx.caller(), taken).await
        }
        InternalCommand::Place(args) => place_worker(ctx, args).await,
        InternalCommand::Demo(DemoWorkerArgs {
            workspace,
            launch,
            command,
        }) => {
            let launch = serde_json::from_str(&launch)
                .map_err(|error| anyhow::anyhow!("invalid demo launch: {error}"))?;
            shoal_workers::execution::run_demo(
                ctx.caller(),
                SpaceSelector::Id(workspace),
                launch,
                command,
            )
            .await
        }
        InternalCommand::PlaceDemo(PlaceDemoArgs {
            workspace,
            demo,
            command,
        }) => {
            let demo = serde_json::from_str(&demo)
                .map_err(|error| anyhow::anyhow!("invalid demo: {error}"))?;
            shoal_workers::demo_starts::place(ctx.caller(), workspace, demo, command).await
        }
        InternalCommand::Attach(args) => {
            let ctx = ctx.typed(&args);
            sessions::attach_for_viewer(&ctx, args.space, args.viewer, args.machine, args.report)
                .await
        }
        InternalCommand::ShowDemo(ShowDemoArgs {
            name,
            place,
            machine,
            app,
        }) => hosting::show_for_viewer((&name, &place), &machine, app.as_deref(), &ctx.env).await,
        InternalCommand::Session(SessionArgs {
            space,
            agent,
            model,
            mode,
            narrowing,
            new_session,
            restores,
            command,
            host,
            close_in,
            manual,
        }) => {
            let agent = TrackedAgent {
                name: agent,
                model: model.into(),
                mode,
                narrowing,
                new_session,
            };
            let session = hosting::Session {
                space,
                agent,
                host,
                close_in,
                restores,
                manual,
                command,
            };
            hosting::run_session(ctx.caller(), session).await
        }
    }
}

async fn place_worker(mut ctx: Context, mut args: PlaceWorkerArgs) -> Result<i32> {
    let plan = serde_json::from_str(&args.plan).context("invalid place plan")?;
    if let Some(host) = args.host.take() {
        ctx.place = Some(hosting::Place::here(
            host,
            (args.close_when_done, args.focused),
            &ctx.env,
        )?);
    }
    shoal_workers::starts::execute_place(&ctx.typed(&args), plan).await
}

/// The API proxy the arguments name, which clap gives both or neither of.
fn engine_proxy(
    socket: Option<std::path::PathBuf>,
    upstream: Option<std::path::PathBuf>,
) -> Option<shoal_workers::execution::EngineProxy> {
    let (socket, upstream) = socket.zip(upstream)?;
    Some(shoal_workers::execution::EngineProxy { socket, upstream })
}
