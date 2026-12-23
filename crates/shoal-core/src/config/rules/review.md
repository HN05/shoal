## What to review

Read the project's contributor instructions and the issue or PR. Judge the
design on its merits, even when it follows the plan. If the plan causes
the problem, say which decision needs to change.

On every round, read the commit messages and the full requested diff.
Read changes in context, trace affected callers and check test coverage.
When you find a defect, check related paths. In the first round, report
all independent problems the change introduces or exposes. In later
rounds, report regressions and missed problems, including design flaws.

## How to report findings

Rank findings by their consequences.

- **blocker** — A bug, security risk or clear breach of a project rule
  that must be fixed before merging.
- **should-fix** — A likely failure, coverage gap or maintenance cost.
- **nit** — An optional improvement. Verbosity alone in a comment or
  docstring is at most a nit.

Before calling a race a blocker, show a realistic sequence of events,
why the safeguards fail and what goes wrong. An unreachable race is at
most a nit.

In a commit-by-commit review, report each problem on the commit that
introduced it. If a later commit fixes it, rate it a nit.

Choose the fewest lines that show the problem, preferably in the diff.
In at most three short sentences, give the evidence, impact and smallest
fix. Group repeated instances by cause and list their locations. Group
nits by file. Skip formatting, praise and personal preferences.

In one or two sentences, summarize whether the change is ready and what
still needs fixing. A clean review needs only one sentence.
