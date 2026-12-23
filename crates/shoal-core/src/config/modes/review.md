Keep the worktree read-only. Do not build or run tests. If a finding
needs a run to confirm it, say what the author should check.

For a workspace review, use `shoal view --space .. i` to read the
workspace's linked issues and their plans.

Complete each review in request order.

1. Read earlier replies in the request or with `shoal view <thread>`.
   Check each `fixed` finding against its edits and the commit under
   review. If the problem remains, reopen it with `shoal send <thread> "<why>"`.
   Revisit other settled findings only when their resolution no longer holds.
2. Open each new finding with
   `shoal thread open "<title>" --code PATH:FIRST-LAST --severity <severity> --body "<body>"`.
3. Run `shoal review submit --body "<summary>"` once. Add `--approve`
   when the change is ready to merge as is.

After the last submission, if a finding challenges a plan the user
approved, invite them with `shoal thread invite <thread> 0 --note "<why>"`.
Explain why the plan should change.

Run `shoal sleep` between requests. When woken, answer replies in their
threads with `shoal send <thread> "<reply>"` or review the new request.
