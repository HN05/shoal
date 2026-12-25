// The actions model `queue/{restores_here,carrier,dispatch}.rs` in
// `crates/shoal-agents/src`, and the worker's `queued_starts/restore.rs` in
// `crates/shoal-workers/src`.
module restored_places {
  type Server = Down | Up

  type Block = Gone | Shell | Resumer | Agent

  type Entry = NoEntry | Queued | ByWorker | Returning | ByBlock

  var server: Server
  var block: Block
  var entry: Entry
  var reported: bool
  var linked: bool
  var held: bool
  var saved: bool
  var stoppedByUser: bool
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

  action crash = all {
    server == Up,
    server' = Down, block' = Gone, linked' = false,
    entry' = if (block == Agent) Queued else entry,
    saved' = (saved or block == Agent),
    agents' = if (block == Agent) 0 else agents,
    reported' = reported, held' = held, stoppedByUser' = stoppedByUser,
  }

  action serverStarts = all {
    server == Down,
    server' = Up, block' = if (reported) Resumer else Shell, reported' = false,
    entry' = entry, linked' = linked, held' = held, agents' = agents, keepRecords,
  }

  // Models `decide::restore_here`.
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

  action giveUp = all {
    block == Resumer, not(linked),
    block' = Shell,
    server' = server, entry' = entry, reported' = reported, linked' = linked, held' = held,
    agents' = agents, keepRecords,
  }

  action unlink = all {
    linked,
    linked' = false,
    server' = server, block' = block, entry' = entry, reported' = reported, held' = held,
    agents' = agents, keepRecords,
  }

  action admit = all {
    entry == Queued, linked or not(held),
    entry' = if (linked) ByBlock else ByWorker,
    linked' = false,
    server' = server, block' = block, reported' = reported, held' = held, agents' = agents,
    keepRecords,
  }

  action carryInBlock = all {
    entry == ByBlock, block == Resumer,
    entry' = NoEntry, block' = Agent, agents' = agents + 1, saved' = false, reported' = true,
    server' = server, linked' = linked, held' = held, stoppedByUser' = stoppedByUser,
  }

  action abandon = all {
    entry == ByBlock, block == Resumer,
    block' = Shell,
    server' = server, entry' = entry, reported' = reported, linked' = linked, held' = held,
    agents' = agents, keepRecords,
  }

  // Models `expire_starts`.
  action expire = all {
    entry == ByBlock, block != Resumer,
    entry' = NoEntry,
    server' = server, block' = block, reported' = reported, linked' = linked, held' = held,
    agents' = agents, keepRecords,
  }

  action workerStartsServer = all {
    entry == ByWorker, server == Down,
    server' = Up, block' = if (reported) Resumer else Shell, reported' = false,
    entry' = Returning,
    linked' = linked, held' = held, agents' = agents, keepRecords,
  }

  // Models `QueueMethod::AwaitPlace`.
  action workerReturns = all {
    entry == Returning,
    entry' = Queued, held' = true,
    server' = server, block' = block, reported' = reported, linked' = linked,
    agents' = agents, keepRecords,
  }

  action workerStartsAt(inBlock: bool): bool = all {
    entry == ByWorker, server == Up, not(inBlock) or block == Shell,
    block' = if (inBlock) Agent else block,
    entry' = NoEntry, agents' = agents + 1, saved' = false, reported' = true,
    server' = server, linked' = linked, held' = held, stoppedByUser' = stoppedByUser,
  }

  action workerStarts = any { workerStartsAt(true), workerStartsAt(false) }

  action holdExpires = all {
    held,
    held' = false,
    server' = server, block' = block, entry' = entry, reported' = reported, linked' = linked,
    agents' = agents, keepRecords,
  }

  action userStops = all {
    entry == Queued,
    entry' = NoEntry, stoppedByUser' = true, linked' = false,
    block' = if (linked) Shell else block,
    server' = server, reported' = reported, held' = held, agents' = agents, saved' = saved,
  }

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
    stoppedByUser implies agents == 0,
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
