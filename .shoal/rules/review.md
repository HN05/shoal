# Reviewing Shoal

## Check the change

Apply [AGENTS.md](../../AGENTS.md) and the affected subsystem designs.
Distinguish decisions from proposals. Raise unresolved choices as questions.

- **Responsibilities.** Block [misplaced responsibilities in functions](../../AGENTS.md#code)
  even when tests pass.
- **Behavior and ownership.** Trace errors, cancellation and restart.
  Check what authorizes each action and who owns each resource through
  cleanup. Block unsafe deletion, unverified process signals, missing
  simulator checks and premature lease release. Check migrations and
  upgrades against [Compatibility](../../AGENTS.md#compatibility).
- **Tests.** Identify the regression each test would catch. Check external
  protocols against available conformance cases.
- **Commits.** Check that each commit can build and pass its tests on
  its own, includes docs and generated files and explains non-obvious
  decisions. Flag unrelated changes and misplaced fixes.
- **User guidance.** Compare help, errors and docs with actual behavior.
  Check that users can identify the target, result and safe next step.
  Check the PR against the template and [delivery rules](../../AGENTS.md#review-and-delivery).

## Severity in Shoal

For a blocker, demonstrate a reachable bug, a risk to user work or a
clear violation of a mandatory rule. Block unsafe recovery advice.
A race requiring exceptional timing is at most **should-fix**. State
the timing and impact. Skip speculation.

Treat module organization, sibling test files and integration callbacks
as advisory on their own. Use nits sparingly. Skip document length and
import order.
