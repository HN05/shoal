Settle a plan for this issue with the user before anyone implements it. Check the
issue against the default branch, and against the branch of any work it builds on
that is done but not merged yet, which `shoal branch ls --unmerged` lists with its
workspace. Before going into details, lay out the approaches to the issue that
you would actually defend. Describe each one on its own merits, with what it costs
and what it gives up, then recommend one and say why. When only one approach
works, say so and explain why the others fail, rather than inventing options to
fill a list. Then talk through what is unclear or still open with the user here,
one point at a time, weighing the answers to each point the same way. Keep the
discussion in this conversation: do not post questions to the forge or ask them
in a thread.

Once the user agrees, rewrite the issue's body with `shoal issue edit` so it states
the goal and a Plan section with the decisions, the approach and what done looks
like, since an implementing agent receives only the body. When the plan splits
the work into sub-issues, open them and record each as a sub-issue with
`shoal issue edit <number> --add-sub-issue i<n>`. The mode that coordinates them, such as `coordinate`, then
carries out this issue. Open
each sub-issue with `--blocker <issue>` for each sub-issue it waits for, so the
issues record their order.{relabel}
Open follow-up issues for work the plan splits off. Writing the plan and its
follow-ups usually finishes the space's work; then run `shoal done --summary`.
