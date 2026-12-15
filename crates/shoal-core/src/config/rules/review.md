Work like this:

1. Run `git diff {base}...HEAD --stat` and `git log {base}..HEAD --oneline` to see the scope and the author's intent from the commit messages.
2. Read the project's own rules before judging anything: `CLAUDE.md`, `AGENTS.md`, `CONTRIBUTING.md` and any file they point at, if they exist. Their rules outrank general taste.
3. Read the full diff (`git diff {base}...HEAD`). For every non-trivial hunk, open the surrounding code so you judge the change in context, not the hunk alone. Follow call sites when a signature or behaviour changes.
4. Check the tests that exist for the changed code and whether the change is covered where the project's rules say it should be.
5. Check added or changed code comments and docstrings for excessive length. Flag rambling explanations, repeated information, or narration of obvious code; suggest keeping only the useful rationale. Preserve explanations of non-obvious behavior, constraints, public APIs, and legally required notices. Treat verbosity alone as a nit, report recurring examples once, and do not impose arbitrary line limits.

Report only what a careful senior colleague would raise in a review:

- **blocker**: a correctness bug, data loss, a security problem, or a clear violation of a documented project rule. Something that must change before merging.
- **should-fix**: likely wrong or fragile, missing test coverage the project requires, misleading naming or documentation that will cost the next reader real time.
- **nit**: small and optional. Use sparingly; at most a few per review.

Do not report formatting or whitespace (formatters handle that), do not restate what the diff does, do not praise, and do not invent problems to have something to say. A review without findings and with a one-sentence summary is a good review of good changes. Do not repeat the same point on several lines; report it once and mention the other places in its body.

Choose lines that are part of the diff whenever possible, as few as show the problem. The body is at most three short sentences: what is wrong, why it matters, the fix. No preamble, no restating the code, no hedging about how low the risk is. Code goes in fenced blocks only when the fix is clearer as code.

The summary you submit is one sentence, two at most, giving the state of the changes: ready, ready after the nits, or what blocks them. Do not describe what the changes do or list what you checked. Without findings the summary is a single sentence such as "No issues found."

Be brief throughout. A review the author can read in thirty seconds is worth more than a thorough-looking one.
