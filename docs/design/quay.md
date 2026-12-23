# Quay

The `quay` binary runs the ratatui terminal client against the local
daemon. The [web client](../../crates/quay-web/src/client.rs) is a Leptos
prototype. It answers requests from sample records, refuses writes and
has no live terminal or persistent replica.

## Where a change belongs

- Put new Shoal capabilities in `shoal-protocol` and `shoal-client` so
  other apps can use them. Quay has no server of its own.
- Put decisions in `quay-core`. Its update function takes a message,
  changes the model and returns effects. Keeping I/O outside the core
  lets tests drive messages in either order and lets the same model
  build for WebAssembly.
- Run daemon effects in `quay-native` with Tokio and `shoal-client`.
  Report results as messages so the model can reconcile them with
  subscription updates.
- Run platform actions such as opening a URL in the shell. Render the
  core's view models and send back the messages their actions carry.
  This keeps sorting, filtering and available actions consistent across
  screen sizes and input methods.

## What the user is answering

Group spaces by repository, with a separate group for spaces without
one. Keep the agent session and each Shoal thread in separate tabs.
A question stays visible even when the session keeps scrolling, and
the selected tab tells the user where an answer will go. Give pending
approvals a distinct choice so ordinary typing cannot approve work.

Treat agent output as untrusted. In the browser, render embedded HTML
as text, suppress remote images and limit links to web and mail targets.
Start a removal dialog on the safe choice and let Escape cancel it.

Pass the unsaved work listed in the removal preview back with the
confirmed request. The daemon can then refuse if new work appeared
while the dialog was open. A blanket confirmation would lose that work.

## Pending writes

Show local input immediately and mark the write pending. For a change
that remains observable, wait for both daemon acceptance and the matching
subscription update. Either can arrive first. A matching update alone
could come from another client.

Use acceptance alone when waiting for an update could leave a write
pending forever. An agent may read an alert immediately, another client
may rename a space again, and an accepted removal may later fail.
Keep the latest rename when several are pending.

On refusal, show the reason and recover the input. Restore text ahead
of newer edits to the same draft. If its destination disappeared or the
user switched tasks, keep the rejected text in a notice. Never overwrite
an unrelated draft.

## Replicas

Key records by source as well as by record key. Replacing a snapshot or
processing a removal from one machine must leave other copies intact.
Prefer a reachable source. When a source disconnects, retain its last
records and show when they became stale until its next snapshot.
Route writes through Shoal even when a local replica can answer reads.

## Planned clients

The design calls for gateway access as a device for browsers and mobile
apps, with IndexedDB or SQLite behind the core's storage interface.
Apply each batch atomically so a restart cannot expose half an update.
Native Apple and Linux shells are planned. The layout reference is
[T3 Code](https://github.com/pingdotgg/t3code). Keep its MIT notice
with ported code and use Quay's own branding.
