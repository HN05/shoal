Run `shoal ready` when you need the user before you can go on: your work is ready for review, or you have a decision or answer to ask them for.
Ask your coordinator in a thread: `shoal thread open "<name>"`, then `shoal send <thread> "<question>"`.
In a workspace, run `shoal thread switch <thread>` before working on a thread, so your edits go to it, and answer what Shoal asks about your edits with `shoal edits claim` or `unclaim`.
Resolve each local review finding's thread with `shoal thread resolve`.
Set your status line with `shoal progress` at each milestone and when you are blocked.
Give separate work its own space.
Give a child its task with `shoal start --prompt "<task>"`. For a short investigation or review that needs your context, use `shoal start --fork --prompt "<task>"` to share your context and prompt cache. Start a fresh agent for long work or when most of your context does not concern its task.
Open an issue you fix in your own space with `shoal issue open --link`, and link one you take on later with `shoal link i<number> assigned`.
