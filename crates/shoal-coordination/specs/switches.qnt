module switches {
  type Selection = NoThread | Local | FirstRemote | SecondRemote
  type Reply = Waiting | Open | Stale | Offline

  var selected: Selection
  var checking: Selection
  var reply: Reply
  var chosen: Selection
  var assigned: Selection

  pure def remote(s: Selection): bool = s == FirstRemote or s == SecondRemote

  action init = all {
    selected' = NoThread,
    checking' = NoThread,
    reply' = Waiting,
    chosen' = NoThread,
    assigned' = NoThread,
  }

  action selectThread(s: Selection): bool = all {
    selected' = s,
    checking' = checking,
    reply' = reply,
    chosen' = s,
    assigned' = NoThread,
  }

  action check = all {
    remote(selected),
    checking == NoThread,
    checking' = selected,
    selected' = selected,
    reply' = Waiting,
    chosen' = chosen,
    assigned' = assigned,
  }

  action receive(r: Reply): bool = all {
    checking != NoThread,
    reply == Waiting,
    reply' = r,
    checking' = checking,
    selected' = selected,
    chosen' = chosen,
    assigned' = assigned,
  }

  action commit = {
    val clear = reply == Stale and checking == selected
    val canAssign = reply == Open and checking == selected
    all {
      reply != Waiting,
      selected' = if (clear) NoThread else selected,
      chosen' = if (reply == Stale and checking == chosen) NoThread else chosen,
      assigned' = if (canAssign) checking else NoThread,
      checking' = NoThread,
      reply' = Waiting,
    }
  }

  action switch = {
    nondet choice = Set(NoThread, Local, FirstRemote, SecondRemote).oneOf()
    selectThread(choice)
  }

  action response = {
    nondet result = Set(Open, Stale, Offline).oneOf()
    receive(result)
  }

  action step = any { switch, check, response, commit }

  val invariants = all {
    selected == chosen,
    assigned == NoThread or assigned == chosen,
  }

  run switchDuringCheckTest =
    init.then(selectThread(FirstRemote)).then(check).then(selectThread(SecondRemote))
      .then(receive(Stale)).then(commit).expect(selected == SecondRemote)

  run switchBeforeCommitTest =
    init.then(selectThread(FirstRemote)).then(check).then(receive(Open))
      .then(selectThread(Local)).then(commit).expect(assigned == NoThread)

  run staleSelectionTest =
    init.then(selectThread(FirstRemote)).then(check).then(receive(Stale))
      .then(commit).expect(selected == NoThread and assigned == NoThread)

  run offlineTest =
    init.then(selectThread(FirstRemote)).then(check).then(receive(Offline))
      .then(commit).expect(selected == FirstRemote and assigned == NoThread)
}
