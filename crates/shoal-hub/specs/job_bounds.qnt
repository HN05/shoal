// The lower bounds that protection stops set, from the machine that stopped
// a job to the one that runs it again. The actions model
// `crates/shoal-hub/src/pool/jobs/bounds.rs` and `rerun_bounds` in
// `jobs/decide.rs`, and `bounds.rs`, `taken.rs` and `reruns.rs` in
// `crates/shoal-runner/src/jobs`.
module job_bounds {
  // A job of the one run modelled. Models `WaitingJob::reruns`, which
  // compares the run too.
  type Job = { name: str, labels: Set[str] }

  // A machine's claim: the job it claimed, with the bound that job carries.
  // Its runner may take another job, which `known` says the claim recorded.
  type Claim = Free | Claimed({ job: Job, taken: Job, known: bool, bound: int })

  pure val MACHINES = Set("m1", "m2")
  pure val FULL = { name: "rust", labels: Set("shoal", "linux") }
  pure val TINY = { name: "rust", labels: Set("docker") }
  pure val DOCS = { name: "docs", labels: Set("docker") }
  pure val JOBS = Set(FULL, TINY, DOCS)
  pure val PEAKS = Set(4, 8, 12)
  pure val NONE = 0

  // The bound each job that waits in the pool carries.
  var pooled: Job -> int
  // Models `hub_pool_job_bounds`.
  var kept: Job -> int
  var claims: str -> Claim
  // The most a stop of each job ever showed it needs.
  var shown: Job -> int

  pure def max(a: int, b: int): int = if (a > b) a else b

  action init = all {
    pooled' = JOBS.mapBy(j => NONE),
    kept' = Map(),
    claims' = MACHINES.mapBy(m => Free),
    shown' = JOBS.mapBy(j => NONE),
  }

  // A single-job runner takes any job its labels match, so `taken` may be
  // another waiting job than the claimed one.
  action claim(m: str, job: Job, taken: Job): bool = all {
    claims.get(m) == Free,
    pooled.keys().contains(job),
    pooled.keys().contains(taken),
    claims' = claims.set(m, Claimed({
      job: job, taken: taken, known: job == taken, bound: pooled.get(job),
    })),
    pooled' = pooled.keys().exclude(Set(taken)).mapBy(j => pooled.get(j)),
    kept' = kept, shown' = shown,
  }

  // Models `follow_taken_job` and `with_bound_of`.
  action learn(m: str): bool = match claims.get(m) {
    | Free => all { false, pooled' = pooled, kept' = kept, claims' = claims, shown' = shown }
    | Claimed(c) => all {
        not(c.known),
        claims' = claims.set(m, Claimed({ ...c,
          job: c.taken, known: true, bound: if (c.job == c.taken) c.bound else NONE,
        })),
        pooled' = pooled, kept' = kept, shown' = shown,
      }
  }

  // Protection stops the job, whose rerun then waits as a new job without a
  // bound. Models `tell_lower_bound` and `bounds::keep`. The hub may not hear.
  action stop(m: str, peak: int, heard: bool): bool = match claims.get(m) {
    | Free => all { false, pooled' = pooled, kept' = kept, claims' = claims, shown' = shown }
    | Claimed(c) => {
        val bound = max(peak, c.bound)
        val earlier = if (kept.keys().contains(c.taken)) kept.get(c.taken) else NONE
        all {
          kept' = if (heard and c.job == c.taken) kept.put(c.taken, max(earlier, bound)) else kept,
          pooled' = pooled.put(c.taken, NONE),
          claims' = claims.set(m, Free),
          shown' = shown.set(c.taken, max(shown.get(c.taken), peak)),
        }
      }
  }

  // The job runs whole. Its later attempt, such as a rerun the user asks
  // for, waits without a bound.
  action complete(m: str): bool = match claims.get(m) {
    | Free => all { false, pooled' = pooled, kept' = kept, claims' = claims, shown' = shown }
    | Claimed(c) => all {
        pooled' = pooled.put(c.taken, NONE),
        claims' = claims.set(m, Free),
        kept' = kept, shown' = shown,
      }
  }

  // Any machine's report lists every waiting job. Models `rerun_bounds`.
  action report = all {
    pooled' = pooled.keys().mapBy(j =>
      if (kept.keys().contains(j)) max(pooled.get(j), kept.get(j)) else pooled.get(j)),
    kept' = kept, claims' = claims, shown' = shown,
  }

  // A day after the job's last stop. Models `bounds::current`.
  action expire(job: Job): bool = all {
    kept.keys().contains(job),
    kept' = kept.keys().exclude(Set(job)).mapBy(j => kept.get(j)),
    pooled' = pooled, claims' = claims, shown' = shown,
  }

  action step = {
    nondet m = MACHINES.oneOf()
    nondet job = JOBS.oneOf()
    nondet taken = JOBS.oneOf()
    nondet peak = PEAKS.oneOf()
    nondet heard = Set(true, false).oneOf()
    any {
      claim(m, job, taken),
      claim(m, job, job),
      learn(m),
      stop(m, peak, heard),
      complete(m),
      report,
      expire(job),
    }
  }

  // No bound passes what stops of its own name and labels showed.
  val boundsAreTheirJobs = and {
    pooled.keys().forall(j => pooled.get(j) <= shown.get(j)),
    kept.keys().forall(j => kept.get(j) <= shown.get(j)),
    MACHINES.forall(m => match claims.get(m) {
      | Free => true
      | Claimed(c) => c.bound <= shown.get(c.job)
    }),
  }

  val invariants = boundsAreTheirJobs

  run aRerunOnAnotherMachineTakesTheBoundTest =
    init
      .then(claim("m1", FULL, FULL))
      .then(stop("m1", 12, true))
      .then(report)
      .then(claim("m2", FULL, FULL))
      .expect(claims.get("m2") == Claimed({ job: FULL, taken: FULL, known: true, bound: 12 }))
      .then(stop("m2", 8, true))
      .then(report)
      .expect(pooled.get(FULL) == 12 and invariants)

  run otherLabelsOfTheNameTakeNoBoundTest =
    init
      .then(claim("m1", FULL, FULL))
      .then(stop("m1", 12, true))
      .then(report)
      .expect(pooled.get(TINY) == NONE and pooled.get(FULL) == 12)

  run otherLabelsNeitherClearNorLowerABoundTest =
    init
      .then(claim("m1", FULL, FULL))
      .then(stop("m1", 12, true))
      .then(claim("m2", TINY, TINY))
      .then(complete("m2"))
      .then(claim("m2", TINY, TINY))
      .then(stop("m2", 4, true))
      .then(expire(TINY))
      .then(report)
      .expect(pooled.get(FULL) == 12 and pooled.get(TINY) == NONE and invariants)

  run aRunnerThatTookOtherLabelsKeepsNoBoundTest =
    init
      .then(claim("m1", FULL, FULL))
      .then(stop("m1", 12, true))
      .then(report)
      .then(claim("m2", FULL, TINY))
      .then(learn("m2"))
      .expect(claims.get("m2") == Claimed({ job: TINY, taken: TINY, known: true, bound: NONE }))
      .then(stop("m2", 4, true))
      .expect(kept.get(TINY) == 4 and kept.get(FULL) == 12 and invariants)

  run aStopBeforeTheRunnersJobIsKnownTellsNothingTest =
    init
      .then(claim("m1", FULL, FULL))
      .then(stop("m1", 12, true))
      .then(report)
      .then(claim("m2", FULL, TINY))
      .then(stop("m2", 4, true))
      .expect(kept.keys() == Set(FULL) and invariants)

  run anExpiredBoundReachesNoRerunTest =
    init
      .then(claim("m1", FULL, FULL))
      .then(stop("m1", 12, true))
      .then(expire(FULL))
      .then(report)
      .expect(pooled.get(FULL) == NONE)
}
