# Usage

This file covers `shoal-usage`: the record of the tokens each model response
used, where it comes from and how long it stays.

Shoal records each response's tokens on every machine, whether or not anyone
follows the session. Reports read the records to show token use over months,
by space, repository, model and machine.

## The record

A usage record stands for one model response. It holds:

- its time, machine, space, execution and agent session;
- whether the session's main agent made it, or which subagent;
- the turn it answered;
- the agent tool and its version, the model and the service tier, as the tool
  names them;
- the space's mode and its repository's origin, copied in, since spaces go and
  modes change;
- the account as an opaque hash, never the email or a key, with how the tool
  signed in: a subscription, an API key or a gateway;
- its tokens: the input the cache did not hold, the cache's reads, its writes
  for 5 minutes and for an hour, the output, and the part of the output that
  was reasoning.

A machine no hub has paired records no machine.

## Where records come from

Records come from the events the daemon's parser makes of an agent's session
files, as [agent sessions](agent-sessions.md#usage) describes. A reading of a
session, a pure function of its events, turns them into responses. Its caller
parses the files and adds what a session's records share, such as the
execution, the tool and the account.

- **One response, one record.** A tool may report a response's usage on each
  of its content blocks. The latest report of a response replaces the earlier
  ones. A response is complete once its file reports another response, or once
  its turn ends.
- **Counted once across the space.** A response's ID counts once in its space,
  its forks included. A fork's session copies its parent's records with their
  IDs, so the copies count no more. Codex's usage records name the response
  too. A report without an ID counts each time.
- **The turn.** A response of the main agent answers the turn its session's
  prompts before it make. A subagent's responses answer the turn of the tool
  call that started it. A call a subagent makes takes the subagent's turn, so
  a subagent it starts answers that turn too. While a subagent's file is read
  before its start, its responses wait. A subagent whose start its session
  never tells counts once its agent exits, without a turn.
- **Independent of reads.** The records do not depend on how the files' bytes
  are split into reads, or the order in which the files are read.

## Where records are kept

The records are the `usage` class of the store's
[change log](daemon.md#change-log). Each is an entry whose header names its
space and time, and whose body holds the rest. The sweep packs a day's
records into blocks against the class's dictionary, as it packs the journal.

The store keeps every record. Neither a space's removal nor
[journal retention](daemon.md#journal-retention) drops them, since a day's
records take little room once packed.
