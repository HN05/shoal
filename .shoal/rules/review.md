# Reviewing Shoal

Use this brief for reviews. For repository-wide audits, follow the
[audit instructions](audit.md).

## Establish scope

Read [AGENTS.md](../../AGENTS.md) in full before the diff. Read the
[overview](../../docs/design/overview.md) and each affected subsystem's
design. Separate decisions from proposals. Check the intent of the issue
or PR against the design and flag unresolved choices as questions.

Read the full diff on every pass. Compare with the base, follow callers
and check tests. Focus on problems the change introduces or exposes and
rules that apply when extending existing code.

- **First review.** Complete every check before reporting. When one case
  fails, check sibling paths, variants and platforms. Report all independent
  defects together. Keep each finding brief.
- **Follow-up.** Start with changes since the last review. Read prior replies,
  verify fixes and look for regressions. Reopen settled points only with
  new evidence. Still report missed defects in the current diff.

## Check the change

1. **Abstraction.** Check that each function operates at a single level of
   abstraction. Judge responsibilities, not function length or the number
   of helpers.
2. **Behavior and ownership.** Compare implementation and design. Identify
   which needs correction. Trace errors, cancellation and restart. Block
   unsafe deletion, unverified process signals, missing simulator checks,
   premature lease release and risks to user work or stored state.
3. **Boundaries.** Apply the [implementation rules](../../AGENTS.md#implementation),
   including dependency changes that pass CI. Check daemon authorization
   under [cooperative scope](../../docs/design/permissions.md). Check coordination
   and communication features for chat support or a reason they cannot apply.
4. **Compatibility.** Check wire versions and migrations. Judge upgrade
   cases, such as an older process that survived an upgrade, by
   [Compatibility](../../AGENTS.md#compatibility). Still flag broken
   migrations, data loss and failures between supported peers.
5. **Tests.** Apply [Validation](../../AGENTS.md#validation). Identify the
   regression each test can catch. Check missing cases, isolation, timing,
   property tests and spec replay. For external protocols, compare behavior
   with available examples or conformance cases.
6. **Clarity.** Apply [Writing](../../AGENTS.md#writing) to the diff and PR
   description. Read identifiers and tests without comments first. Can you
   tell what a value measures and which outcome the test expects? Apply
   [the comment rules](../../AGENTS.md#comments) to docstrings too. Flag
   redundant narration. If a comment supplies missing meaning, ask for a
   clearer name, type or operation.
7. **Commits.** Apply [Commits](../../AGENTS.md#commits). Check that each
   commit is one coherent step that builds and passes with its own tests,
   docs and generated files, and that its message explains non-obvious
   reasoning. Flag a commit that mixes independent outcomes, or a fix that
   belongs in an earlier commit of the series.
8. **User guidance.** Read help, errors and docs against actual behavior.
   Can the user identify the target, result and safe next step? Block unsafe
   recovery advice. Check the PR template, issue links and required
   [recordings](../../AGENTS.md#terminal-recordings).

## Rank and report

- **blocker** — Show a reachable bug, risk to user work or clear violation
  of a mandatory rule. For a race, show a realistic sequence of events,
  why existing guards fail and what goes wrong.
- **should-fix** — Explain a coverage gap, maintenance cost or
  [ambiguity](../../AGENTS.md#reviewing-clarity). Rate races requiring exceptional
  timing at most should-fix. State the timing and impact. Skip speculation.
- **nit** — Use sparingly for optional improvements. Skip personal wording
  preferences, document length, formatting and import order.

Module organization, sibling test files and integration callbacks are
advisory on their own. Assess any resulting bug separately.

Anchor each finding to a relevant line. Cite the rule or give the input
and wrong result. Explain the consequence and the smallest correction.
Group repeated instances by cause and name the affected locations.
Identify gaps in the evidence or rules instead of guessing.
