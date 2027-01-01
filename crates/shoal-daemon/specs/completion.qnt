module completion {
  import spaces as S from "./spaces"

  pure val COMPLETING = Set("lead", "work")

  action init = S::st' = S::leadAndWorkState

  action step = {
    nondet s = COMPLETING.oneOf()
    nondet cleanup = Set(true, false).oneOf()
    any {
      S::blockerAdded(s),
      S::blockersClear(s),
      S::threadOpens(s),
      S::threadAnswered(s),
      S::done(s, cleanup),
      S::undoDone(s),
    }
  }

  run undoReopensTheThreadWithoutTheBlockerTest =
    init
      .then(S::threadOpens("work"))
      .then(S::blockerAdded("work"))
      .then(S::done("work", false))
      .expect(not(S::st.waitingThread.get("work")) and not(S::st.blocked.get("work")))
      .then(S::undoDone("work"))
      .expect(S::st.waitingThread.get("work") and not(S::st.blocked.get("work")))
}
