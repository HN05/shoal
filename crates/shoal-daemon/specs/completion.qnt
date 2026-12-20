// The completion of a ready chat and the workspace below it, on one machine
// and without agents: holds, a blocker, a thread that waits, `shoal done`
// and its undo, with the guards and transitions of `spaces.qnt`. Its traces
// replay against a temporary daemon, as docs/design/states.md (Replaying
// completion through the daemon) describes.
module completion {
  import spaces as S from "./spaces"

  pure val COMPLETING = Set("lead", "work")

  action init = S::st' = S::leadAndWorkState

  action step = {
    nondet s = COMPLETING.oneOf()
    nondet cleanup = Set(true, false).oneOf()
    any {
      S::hold(s),
      S::release(s),
      S::blockerAdded(s),
      S::blockersClear(s),
      S::threadOpens(s),
      S::threadAnswered(s),
      S::done(s, cleanup),
      S::undoDone(s),
    }
  }

  // Completion closes the waiting thread and clears the blocker; its undo
  // reopens the thread and leaves the blocker cleared.
  run undoReopensTheThreadWithoutTheBlockerTest =
    init
      .then(S::threadOpens("work"))
      .then(S::blockerAdded("work"))
      .then(S::done("work", false))
      .expect(not(S::st.waitingThread.get("work")) and not(S::st.blocked.get("work")))
      .then(S::undoDone("work"))
      .expect(S::st.waitingThread.get("work") and not(S::st.blocked.get("work")))

  run aHoldSurvivesCompletionTest =
    init
      .then(S::hold("lead"))
      .then(S::done("lead", true))
      .expect(S::st.held.get("lead") and S::st.work.get("lead") == S::Done(true))
}
