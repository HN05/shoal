// The handoff of a zmx session from an agent that stops in its place to the
// rerun of its restore, as docs/design/terminals.md (An agent that continues
// in its place) describes it. The wrapper marks the session for the rerun,
// reports its end, then becomes the user's login shell. Once the end is
// reported, the daemon queues the restore, whose rerun reads the mark, waits
// for the shell at its prompt, and under zmx's ownership lock either types
// the restore into it or hands the session to the user. Between any of these
// steps, the user runs programs in the shell or replaces it with `exec`, the
// space's removal closes the session, and its next agent starts in a new one.
//
// A process keeps its ID across `exec`, so the wrapper, the login shell it
// becomes and what the user execs in its place share one. The restore the
// shell runs gets a new one.
//
// Nothing holds off the user, whose keys reach the terminal whenever the
// user types them, and who may start a session under the place's name. The
// spec lets the user do neither between the rerun's last check of the shell
// and its typing, the moment of one `zmx set` that the design names.
module reruns {
  // Reruns of restores that name the same place, which compete for its
  // session.
  pure val RERUNS = Set(1, 2)

  // What holds the session's terminal, as the process `Session.pid`.
  type Holder =
    // A wrapper that runs its agent.
    | Agent
    // A wrapper that stopped keeping its place and marked the session.
    | Marked
    // That wrapper after its end is reported, on its way to the login shell.
    | Leaving
    // A login shell that reads its startup files, before its prompt.
    | Starting
    // A login shell whose line editor reads the terminal at its prompt.
    | Prompt
    // A program the user ran from the shell, which holds the foreground.
    | Busy
    // A program the user execed in place of the shell.
    | Replaced

  // The `shoal.rerun` label: the process whose rerun the session waits for.
  type Mark = Unmarked | Awaits(int)

  type Session = {
    alive: bool,
    // The `shoal.created` label, which lets a close end the session.
    created: bool,
    mark: Mark,
    pid: int,
    holder: Holder,
  }

  // Where a rerun stands. It waits for the shell its read of the mark named,
  // then knows whether the shell came to its prompt within the limit.
  type Phase =
    | Idle
    | Waiting(int)
    | Waited({ shell: int, ready: bool })
    // Holding the lock, it cleared the mark of the shell it types into.
    | Typing(int)
    | Done(Outcome)

  type Outcome =
    // No marked session: the agent restarts in a background place.
    | Background
    // Another rerun, or a close, took the session first.
    | Lost
    | HandedOver
    | Typed
    | Failed

  type Lock = Free | HeldBy(int)

  // Where a typing landed: the process that held the terminal, and what it
  // was.
  type Landing = { rerun: int, shell: int, pid: int, holder: Holder }

  var session: Session
  var nextPid: int
  // An agent's end was reported, so the daemon queued its restore.
  var reported: bool
  var phases: int -> Phase
  // zmx's ownership lock, as a rerun holds it between its steps.
  var lock: Lock
  // Every typing, in order.
  var typings: List[Landing]
  // A rerun handed the session to the user.
  var handedOver: bool
  // A close ended the session after a rerun handed it to the user.
  var closedTheUsers: bool

  action init = all {
    session' = { alive: true, created: true, mark: Unmarked, pid: 1, holder: Agent },
    nextPid' = 2,
    reported' = false,
    phases' = RERUNS.mapBy(_ => Idle),
    lock' = Free,
    typings' = List(),
    handedOver' = false,
    closedTheUsers' = false,
  }

  action keepReruns = all { phases' = phases, lock' = lock, typings' = typings }
  action keepGhosts = all { handedOver' = handedOver, closedTheUsers' = closedTheUsers }
  action keepDaemon = all { nextPid' = nextPid, reported' = reported }
  action keepEverything = all { session' = session, keepReruns, keepGhosts, keepDaemon }

  // The holder of a live session becomes `holder`, keeping its process.
  action becomes(from: Set[Holder], holder: Holder): bool = all {
    session.alive,
    from.contains(session.holder),
    session' = { ...session, holder: holder },
    keepReruns,
    keepGhosts,
    keepDaemon,
  }

  // A conversion stops the agent, keeping its place: the wrapper marks the
  // session with its own process under the lock, before it reports its end.
  action stopInPlace: bool = all {
    session.alive,
    session.holder == Agent,
    lock == Free,
    session' = { ...session, mark: Awaits(session.pid), holder: Marked },
    keepReruns,
    keepGhosts,
    keepDaemon,
  }

  // The wrapper reports its end and then becomes the shell.
  action reportEnd: bool = all {
    session.alive,
    session.holder == Marked,
    session' = { ...session, holder: Leaving },
    reported' = true,
    nextPid' = nextPid,
    keepReruns,
    keepGhosts,
  }

  // The agent ends without keeping its place, or the wrapper fails to mark
  // or to report, so the session ends with it. Whether the daemon heard of
  // the end decides whether a restore follows.
  action agentEnds(heard: bool): bool = all {
    session.alive,
    Set(Agent, Marked).contains(session.holder),
    session' = { ...session, alive: false },
    reported' = (reported or heard),
    nextPid' = nextPid,
    keepReruns,
    keepGhosts,
  }

  action becomeShell: bool = becomes(Set(Leaving), Starting)

  action shellPrompts: bool = becomes(Set(Starting), Prompt)

  // The user does nothing that reaches the session while a rerun types.
  def userActs: bool = phases.keys().forall(r => not(isTyping(phases.get(r))))

  action userRuns: bool = all { userActs, becomes(Set(Prompt), Busy) }

  action programEnds: bool = becomes(Set(Busy), Prompt)

  // `exec "$SHELL" -l` starts the login shell again under the same process.
  action userExecsShell: bool = all { userActs, becomes(Set(Prompt), Starting) }

  action userExecs: bool = all { userActs, becomes(Set(Prompt), Replaced) }

  // What holds the session ends, which ends the session: the shell or the
  // program the user execed exits, or a wrapper's exec fails.
  action holderExits: bool = all {
    session.alive,
    Set(Leaving, Starting, Prompt, Replaced).contains(session.holder),
    session' = { ...session, alive: false },
    keepReruns,
    keepGhosts,
    keepDaemon,
  }

  // The space's next agent starts in a new session under the place's name,
  // with a process of its own, while reruns of earlier restores may still
  // run. Shoal starts a background session under the lock; a session the
  // user starts is the user's doing.
  action agentStarts: bool = all {
    not(session.alive),
    userActs,
    session' = { alive: true, created: true, mark: Unmarked, pid: nextPid, holder: Agent },
    nextPid' = nextPid + 1,
    reported' = reported,
    handedOver' = false,
    closedTheUsers' = closedTheUsers,
    keepReruns,
  }

  // The space's removal closes the session under the lock, when it still
  // carries the label that says Shoal created it.
  action close: bool = all {
    session.alive,
    lock == Free,
    val ends = session.created
    all {
      session' = { ...session, alive: not(ends) },
      closedTheUsers' = (closedTheUsers or (ends and handedOver)),
    },
    handedOver' = handedOver,
    keepReruns,
    keepDaemon,
  }

  // The process the mark of a live session names, or none.
  def markedShell: Mark = if (session.alive) session.mark else Unmarked

  def atPrompt(shell: int): bool =
    session.alive and session.pid == shell and session.holder == Prompt

  action setPhase(r: int, phase: Phase): bool = phases' = phases.set(r, phase)

  pure def isOver(p: Phase): bool = match p { | Idle => true | Done(_) => true | _ => false }

  // Rerun `r` of a queued restore reads the mark.
  action read(r: int): bool = all {
    reported,
    isOver(phases.get(r)),
    setPhase(r, match markedShell {
      | Awaits(shell) => Waiting(shell)
      | Unmarked => Done(Background)
    }),
    session' = session,
    lock' = lock,
    typings' = typings,
    keepGhosts,
    keepDaemon,
  }

  pure def isWaiting(p: Phase): bool = match p { | Waiting(_) => true | _ => false }
  pure def isWaited(p: Phase): bool = match p { | Waited(_) => true | _ => false }
  pure def isTyping(p: Phase): bool = match p { | Typing(_) => true | _ => false }

  // The shell a rerun reads the mark for, once it read one.
  pure def shellOf(p: Phase): int = match p {
    | Waiting(shell) => shell
    | Waited(w) => w.shell
    | Typing(shell) => shell
    | _ => 0
  }

  pure def isReady(p: Phase): bool = match p { | Waited(w) => w.ready | _ => false }

  // The wait for the shell ends: it sees the shell at its prompt, or it
  // reaches its limit, whatever holds the session then.
  action waited(r: int, ready: bool): bool = all {
    isWaiting(phases.get(r)),
    val shell = shellOf(phases.get(r))
    all {
      ready implies atPrompt(shell),
      setPhase(r, Waited({ shell: shell, ready: ready })),
    },
    session' = session,
    lock' = lock,
    typings' = typings,
    keepGhosts,
    keepDaemon,
  }

  // Under the lock, the rerun reads the mark again. When it still names the
  // shell, the rerun clears it to type there if the shell came to its prompt
  // and is still there, and otherwise hands the session to the user.
  action settle(r: int): bool = all {
    lock == Free,
    isWaited(phases.get(r)),
    val shell = shellOf(phases.get(r))
    if (markedShell != Awaits(shell)) all {
      setPhase(r, Done(Lost)),
      session' = session,
      lock' = lock,
      handedOver' = handedOver,
    } else if (isReady(phases.get(r)) and atPrompt(shell)) all {
      setPhase(r, Typing(shell)),
      session' = { ...session, mark: Unmarked },
      lock' = HeldBy(r),
      handedOver' = handedOver,
    } else all {
      setPhase(r, Done(HandedOver)),
      session' = { ...session, mark: Unmarked, created: false },
      lock' = lock,
      handedOver' = true,
    },
    typings' = typings,
    closedTheUsers' = closedTheUsers,
    keepDaemon,
  }

  // The rerun types the restore into whatever holds the terminal, and
  // releases the lock. A shell at its prompt runs the restored agent, under
  // a process of its own, and exits after it, which ends the session as the
  // agent ends. Typing into a session that ended fails.
  action typeIn(r: int): bool = all {
    isTyping(phases.get(r)),
    if (session.alive) all {
      typings' = typings.append({
        rerun: r,
        shell: shellOf(phases.get(r)),
        pid: session.pid,
        holder: session.holder,
      }),
      setPhase(r, Done(Typed)),
      session' = if (session.holder == Prompt)
        { ...session, pid: nextPid, holder: Agent }
      else session,
      nextPid' = nextPid + 1,
    } else all {
      typings' = typings,
      setPhase(r, Done(Failed)),
      session' = session,
      nextPid' = nextPid,
    },
    lock' = Free,
    reported' = reported,
    keepGhosts,
  }

  // The typing fails, which leaves the session at the shell, unmarked.
  action typeFails(r: int): bool = all {
    isTyping(phases.get(r)),
    setPhase(r, Done(Failed)),
    lock' = Free,
    session' = session,
    typings' = typings,
    keepGhosts,
    keepDaemon,
  }

  action step = any {
    stopInPlace,
    reportEnd,
    nondet heard = oneOf(Set(true, false))
    agentEnds(heard),
    becomeShell,
    shellPrompts,
    userRuns,
    programEnds,
    userExecsShell,
    userExecs,
    holderExits,
    close,
    agentStarts,
    nondet r = RERUNS.oneOf()
    nondet ready = oneOf(Set(true, false))
    any { read(r), waited(r, ready), settle(r), typeIn(r), typeFails(r) },
  }

  // A rerun types only into the shell it waited for, at its prompt.
  val typesOnlyAtThePrompt: bool = typings.foldl(true, (ok, t) =>
    ok and t.holder == Prompt and t.pid == t.shell
  )

  // A rerun types into each shell at most once.
  val typesOnce: bool =
    typings.foldl(Set(), (shells, t) => shells.union(Set(t.shell))).size() == typings.length()

  // No close ends a session a rerun handed to the user.
  val noCloseEndsTheUsers: bool = not(closedTheUsers)

  // A mark names the process that holds the session, so no other process
  // receives a typing meant for the shell.
  val markNamesTheHolder: bool = session.alive implies match session.mark {
    | Awaits(shell) => shell == session.pid
    | Unmarked => true
  }

  // A session handed to the user carries neither the mark nor the label
  // that lets a close end it.
  val handedOverIsTheUsers: bool =
    handedOver implies (session.mark == Unmarked and not(session.created))

  val invariants: bool = typesOnlyAtThePrompt and typesOnce and noCloseEndsTheUsers
    and markNamesTheHolder and handedOverIsTheUsers

  // The wrapper stops in its place and becomes the shell.
  run stopsAtTheShell =
    init
      .then(stopInPlace)
      .then(reportEnd)
      .then(becomeShell)

  run theRerunTypesIntoTheWaitingShellTest =
    stopsAtTheShell
      .then(shellPrompts)
      .then(read(1))
      .then(waited(1, true))
      .then(settle(1))
      .then(typeIn(1))
      .then(all {
        assert(phases.get(1) == Done(Typed)),
        assert(session.holder == Agent and session.pid != 1),
        assert(session.created and session.mark == Unmarked),
        close,
      })
      .then(all { assert(not(session.alive)), keepEverything })

  // A rerun that reads the mark while the wrapper still leaves waits for its
  // shell.
  run aRerunWaitsForTheShellTest =
    init
      .then(stopInPlace)
      .then(reportEnd)
      .then(read(1))
      .then(all { assert(phases.get(1) == Waiting(1)), waited(1, true) })
      .fail()

  run aRerunTypesOnceTheShellWaitsTest =
    init
      .then(stopInPlace)
      .then(reportEnd)
      .then(read(1))
      .then(becomeShell)
      .then(shellPrompts)
      .then(waited(1, true))
      .then(settle(1))
      .then(typeIn(1))
      .then(all { assert(phases.get(1) == Done(Typed)), keepEverything })

  // A program the user starts after the wait saw the prompt keeps the rerun
  // from typing, and the session is the user's: no close ends it.
  run aProgramTheUserRunsTakesTheSessionTest =
    stopsAtTheShell
      .then(shellPrompts)
      .then(read(1))
      .then(waited(1, true))
      .then(userRuns)
      .then(settle(1))
      .then(all {
        assert(phases.get(1) == Done(HandedOver) and not(session.created)),
        close,
      })
      .then(all { assert(session.alive and typings == List()), programEnds })
      .then(all { assert(session.holder == Prompt), keepEverything })

  // A program the user ran that ends before the rerun settles leaves the
  // shell at its prompt, where the rerun types.
  run aProgramThatEndedLeavesThePromptTest =
    stopsAtTheShell
      .then(shellPrompts)
      .then(read(1))
      .then(userRuns)
      .then(programEnds)
      .then(waited(1, true))
      .then(settle(1))
      .then(typeIn(1))
      .then(all { assert(phases.get(1) == Done(Typed)), keepEverything })

  // A program the user execs in place of the shell keeps its process, so
  // only the check of the prompt keeps the rerun from it.
  run aProgramExecedInPlaceTakesTheSessionTest =
    stopsAtTheShell
      .then(shellPrompts)
      .then(userExecs)
      .then(read(1))
      .then(all { assert(phases.get(1) == Waiting(1)), waited(1, false) })
      .then(settle(1))
      .then(all {
        assert(phases.get(1) == Done(HandedOver) and session.holder == Replaced),
        keepEverything,
      })

  // A login shell the user execs is the waiting shell once at its prompt.
  run aLoginShellExecedInPlaceStillWaitsTest =
    stopsAtTheShell
      .then(shellPrompts)
      .then(userExecsShell)
      .then(read(1))
      .then(shellPrompts)
      .then(waited(1, true))
      .then(settle(1))
      .then(typeIn(1))
      .then(all { assert(phases.get(1) == Done(Typed)), keepEverything })

  // A shell that never reaches its prompt within the limit is the user's.
  run aShellThatNeverWaitsIsHandedOverTest =
    stopsAtTheShell
      .then(read(1))
      .then(waited(1, false))
      .then(shellPrompts)
      .then(settle(1))
      .then(all {
        assert(phases.get(1) == Done(HandedOver) and session.mark == Unmarked),
        keepEverything,
      })

  // Two reruns that both saw the shell wait take the lock in turn: the
  // first types, and the second finds the mark gone.
  run competingReruns =
    stopsAtTheShell
      .then(shellPrompts)
      .then(read(1))
      .then(read(2))
      .then(waited(1, true))
      .then(waited(2, true))
      .then(settle(1))

  run aCompetingRerunWaitsForTheLockTest = competingReruns.then(settle(2)).fail()

  run competingRerunsTypeOnceTest =
    competingReruns
      .then(typeIn(1))
      .then(settle(2))
      .then(all {
        assert(phases.get(2) == Done(Lost) and typings.length() == 1),
        keepEverything,
      })

  // A rerun that hands the session over leaves the competing one nothing.
  run aRerunAfterTheHandOverTypesNothingTest =
    stopsAtTheShell
      .then(shellPrompts)
      .then(read(1))
      .then(read(2))
      .then(waited(1, false))
      .then(waited(2, true))
      .then(settle(1))
      .then(settle(2))
      .then(all {
        assert(phases.get(2) == Done(Lost) and typings == List()),
        assert(handedOver and not(session.created)),
        keepEverything,
      })

  // A rerun that read the mark of an earlier stop finds the mark of the
  // restored agent's own stop, of another process, and leaves it alone.
  run aStaleRerunLeavesTheNextMarkTest =
    stopsAtTheShell
      .then(shellPrompts)
      .then(read(1))
      .then(read(2))
      .then(waited(1, true))
      .then(waited(2, true))
      .then(settle(1))
      .then(typeIn(1))
      .then(stopInPlace)
      .then(reportEnd)
      .then(becomeShell)
      .then(shellPrompts)
      .then(settle(2))
      .then(all {
        assert(phases.get(2) == Done(Lost) and session.mark == Awaits(2)),
        keepEverything,
      })

  // A close while the rerun waits ends the session; the rerun finds no
  // mark, and the agent restarts in a background place.
  run aCloseDuringTheWaitLeavesNothingTest =
    stopsAtTheShell
      .then(read(1))
      .then(close)
      .then(waited(1, false))
      .then(settle(1))
      .then(all {
        assert(phases.get(1) == Done(Lost) and not(session.alive)),
        keepEverything,
      })

  // No close ends the session while a rerun holds the lock to type.
  run noCloseWhileTheRerunTypesTest =
    stopsAtTheShell
      .then(shellPrompts)
      .then(read(1))
      .then(waited(1, true))
      .then(settle(1))
      .then(close)
      .fail()

  // A wrapper that fails to report its end ends the session, so the rerun
  // of a restore the daemon still queued finds no mark.
  run aFailedReportLeavesNoSessionTest =
    init
      .then(stopInPlace)
      .then(agentEnds(true))
      .then(read(1))
      .then(all { assert(phases.get(1) == Done(Background)), keepEverything })
}
