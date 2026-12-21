// The restore of one agent whose Rex block outlives the dedicated server's
// restart, as `docs/design/terminals.md#restored-blocks` describes it. The
// block's resumed Shoal process asks the daemon to carry the restore out
// (`queue/restores_here.rs`), admission picks the carrier
// (`queue/carrier.rs`, `queue/dispatch.rs`), and the queue's start worker
// (`crates/shoal-workers/src/queued_starts/restore.rs`) starts the stopped
// server and returns the restore to wait for its block. Rex and the worker
// run in processes of their own, and the daemon may restart at any step.
module restored_places {
  // The dedicated server, which restores its sessions as it starts.
  type Server = Down | Up

  // What the agent's block runs: nothing while the server is down, a
  // shell, Shoal's resumed process, or the agent.
  type Block = Gone | Shell | Resumer | Agent

  // The agent queue's restore of the agent: none, waiting, started by the
  // daemon's worker, still starting while that worker returns it after it
  // restarted the server, or started by the block.
  type Entry = NoEntry | Queued | ByWorker | Returning | ByBlock

  var server: Server
  var block: Block
  var entry: Entry
  // Whether the agent's wrapper reported the resume command, which Rex
  // keeps while the server is down.
  var reported: bool
  // Whether the block's process holds its link to the restore.
  var linked: bool
  // Whether the daemon holds the restore for its block.
  var held: bool
  // Whether a recovery record saves the agent.
  var saved: bool
  // Whether the user stopped the agent, which leaves it for `shoal resume`.
  var stoppedByUser: bool
  // How many processes of the agent run.
  var agents: int

  action init = all {
    server' = Up, block' = Agent, entry' = NoEntry, reported' = true, linked' = false,
    held' = false, saved' = false, stoppedByUser' = false, agents' = 1,
  }

  action keepRecords = all {
    saved' = saved, stoppedByUser' = stoppedByUser,
  }

  action unchanged = all {
    server' = server, block' = block, entry' = entry, reported' = reported, linked' = linked,
    held' = held, agents' = agents, keepRecords,
  }

  // The server crashes or the machine reboots: the agent ends, and the
  // daemon saves it and queues its restore for its worker.
  action crash = all {
    server == Up,
    server' = Down, block' = Gone, linked' = false,
    entry' = if (block == Agent) Queued else entry,
    saved' = (saved or block == Agent),
    agents' = if (block == Agent) 0 else agents,
    reported' = reported, held' = held, stoppedByUser' = stoppedByUser,
  }

  // Something else, such as `shoal attach`, starts the server, which runs
  // the reported command in the block once.
  action serverStarts = all {
    server == Down,
    server' = Up, block' = if (reported) Resumer else Shell, reported' = false,
    entry' = entry, linked' = linked, held' = held, agents' = agents, keepRecords,
  }

  // `decide::restore_here`: the block links only to a restore the queue
  // holds for the daemon to start, and asks again while the daemon's worker
  // starts it; otherwise it leaves its shell.
  action ask = all {
    block == Resumer, not(linked),
    if (saved and entry == Queued) all { linked' = true, block' = block }
    else if (saved and (entry == ByWorker or entry == Returning)) all {
      linked' = false, block' = block,
    }
    else all { linked' = false, block' = Shell },
    server' = server, entry' = entry, reported' = reported, held' = held, agents' = agents,
    keepRecords,
  }

  // The block's process stops asking again after two minutes.
  action giveUp = all {
    block == Resumer, not(linked),
    block' = Shell,
    server' = server, entry' = entry, reported' = reported, linked' = linked, held' = held,
    agents' = agents, keepRecords,
  }

  // The user leaves the block's wait with Ctrl-C, or a daemon restart
  // drops the link until the process asks again.
  action unlink = all {
    linked,
    linked' = false,
    server' = server, block' = block, entry' = entry, reported' = reported, held' = held,
    agents' = agents, keepRecords,
  }

  // Admission starts the restore: the linked block carries it out, else the
  // daemon's worker unless the restore waits for its block. The daemon
  // answers the block's request, which ends its link.
  action admit = all {
    entry == Queued, linked or not(held),
    entry' = if (linked) ByBlock else ByWorker,
    linked' = false,
    server' = server, block' = block, reported' = reported, held' = held, agents' = agents,
    keepRecords,
  }

  // The block's process runs the admitted restore in place.
  action carryInBlock = all {
    entry == ByBlock, block == Resumer,
    entry' = NoEntry, block' = Agent, agents' = agents + 1, saved' = false, reported' = true,
    server' = server, linked' = linked, held' = held, stoppedByUser' = stoppedByUser,
  }

  // The block's process ends before it runs the restore, as on Ctrl-C.
  action abandon = all {
    entry == ByBlock, block == Resumer,
    block' = Shell,
    server' = server, entry' = entry, reported' = reported, linked' = linked, held' = held,
    agents' = agents, keepRecords,
  }

  // A start whose agent never registers expires, leaving its record for
  // `shoal resume` (`queue/expiry.rs`).
  action expire = all {
    entry == ByBlock, block != Resumer,
    entry' = NoEntry,
    server' = server, block' = block, reported' = reported, linked' = linked, held' = held,
    agents' = agents, keepRecords,
  }

  // The worker finds the server down and starts it, which may run the
  // block's command before the worker returns the restore.
  action workerStartsServer = all {
    entry == ByWorker, server == Down,
    server' = Up, block' = if (reported) Resumer else Shell, reported' = false,
    entry' = Returning,
    linked' = linked, held' = held, agents' = agents, keepRecords,
  }

  // `AwaitPlace`: the worker returns the restore, held for its block.
  action workerReturns = all {
    entry == Returning,
    entry' = Queued, held' = true,
    server' = server, block' = block, reported' = reported, linked' = linked,
    agents' = agents, keepRecords,
  }

  // The worker restores the agent at the block's prompt, `inBlock`, or in
  // a new place; a block that runs anything but its shell never takes it.
  action workerStartsAt(inBlock: bool): bool = all {
    entry == ByWorker, server == Up, not(inBlock) or block == Shell,
    block' = if (inBlock) Agent else block,
    entry' = NoEntry, agents' = agents + 1, saved' = false, reported' = true,
    server' = server, linked' = linked, held' = held, stoppedByUser' = stoppedByUser,
  }

  action workerStarts = any { workerStartsAt(true), workerStartsAt(false) }

  // The hold for the block ends after its 30 seconds.
  action holdExpires = all {
    held,
    held' = false,
    server' = server, block' = block, entry' = entry, reported' = reported, linked' = linked,
    agents' = agents, keepRecords,
  }

  // `shoal stop` cancels the waiting restore and keeps the agent for
  // `shoal resume`.
  action userStops = all {
    entry == Queued,
    entry' = NoEntry, stoppedByUser' = true, linked' = false,
    block' = if (linked) Shell else block,
    server' = server, reported' = reported, held' = held, agents' = agents, saved' = saved,
  }

  // The agent the block runs exits on its own, which ends its record in
  // Rex too.
  action agentExits = all {
    block == Agent, agents > 0,
    block' = Shell, agents' = agents - 1, reported' = false,
    server' = server, entry' = entry, linked' = linked, held' = held, keepRecords,
  }

  action step = any {
    crash, serverStarts, ask, unlink, admit, carryInBlock, abandon, expire,
    giveUp, workerStartsServer, workerReturns, workerStarts, holdExpires, userStops,
    agentExits,
  }

  val invariants = and {
    agents <= 1,
    // A user's stop leaves the agent stopped: nothing restores it.
    stoppedByUser implies agents == 0,
    // A block that holds a link runs Shoal's process, never a shell the
    // user types in.
    linked implies block == Resumer,
  }

  run theBlockCarriesTheRestoreAfterTheWorkerRestartsTheServerTest =
    init
      .then(crash)
      .then(admit)
      .then(workerStartsServer)
      .then(ask)
      .then(all { assert(block == Resumer and not(linked)), workerReturns })
      .then(all { assert(entry == Queued and held), ask })
      .then(admit)
      .then(carryInBlock)
      .then(all { assert(block == Agent and agents == 1 and entry == NoEntry), crash })
      .then(serverStarts)
      .then(all { assert(block == Resumer), ask })
      .then(admit)
      .then(carryInBlock)
      .then(all { assert(agents == 1), unchanged })

  run aBlockWithoutALinkLeavesTheRestoreToTheWorkerTest =
    init
      .then(crash)
      .then(admit)
      .then(workerStartsServer)
      .then(workerReturns)
      .then(holdExpires)
      .then(admit)
      .then(all { assert(entry == ByWorker), ask })
      .then(all { assert(block == Resumer and not(linked)), giveUp })
      .then(all { assert(block == Shell), workerStarts })
      .then(all { assert(agents == 1), unchanged })

  run aStoppedAgentStaysStoppedInItsBlockTest =
    init
      .then(crash)
      .then(userStops)
      .then(serverStarts)
      .then(ask)
      .then(all { assert(block == Shell and agents == 0 and not(linked)), unchanged })
}
