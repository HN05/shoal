module space_guards {
  import spaces.* from "./spaces"
  import presence.* from "../../shoal-protocol/specs/presence"

  type Probe = {
    presence: Presence, agent: Agent, recovery: bool, chat: bool, work: Work,
    blocked: bool, waiting: bool, held: bool, stopped: bool,
    expected: str -> bool,
  }

  def probe(s: str): Probe = {
    val m = st.agentAt.get(s)
    {
      presence: home(s), agent: agentOf(s), recovery: isRecoveryRecord(agentOf(s)),
      chat: isChat(s), work: st.work.get(s), blocked: st.blocked.get(s),
      waiting: st.waitingThread.get(s), held: st.held.get(s),
      stopped: st.prepStopped.get(s),
      expected: Map(
        "done" -> mayMarkDone(s, false),
        "doneCleanup" -> mayMarkDone(s, true),
        "undoDone" -> mayUndoDone(s),
        "runSetup" -> acceptsSetup(m, s),
        "reserve" -> mayReserve(m, s),
        "remove" -> mayRemove(m, s),
        "restore" -> removedHere(m, s),
        "moveStarts" -> moveSource(m, s),
        "cleanupDue" -> cleanupEligible(m, s),
        "userStops" -> mayStop(s),
        "restartBegins" -> mayRestart(s),
        "userResumes" -> mayResume(s),
        "idle" -> maySleep(s, SleptIdle),
        "makingRoom" -> maySleep(s, MakingRoom)
      ),
    }
  }

  var probes: List[Probe]
  action start = all { init, probes' = [] }
  action sample = all {
    if (probes == []) any { soloRuns, create("m1", "solo", true, true) } else step,
    probes' = [probe("lead"), probe("work"), probe("sub"), probe("solo")],
  }
}
