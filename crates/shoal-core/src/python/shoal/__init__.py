# Generated from Shoal's pinned commands by shoal-cli's tests: rewrite it with SHOAL_WRITE_PINS=1.
from __future__ import annotations

from typing import List, Literal, Optional, Union, overload
from ._runtime import (
    ApprovalDenied,
    ApprovalPending,
    Held,
    OutputMismatch,
    Passed,
    PathArg,
    ShoalError,
    Text,
)
from . import _runtime
from .types import (
    Absorbed,
    Caffeine,
    Catalogs,
    Checkpoint,
    CommandDefinition,
    ConflictCheck,
    Conversed,
    Created,
    Delivered,
    Directory,
    Done2,
    EditDiff,
    Interrupted,
    Item2,
    Linked,
    ListedSpace,
    ListingOfLeaseListing,
    ListingOfNullable_LogEntry,
    Merged,
    Move,
    Paused,
    Progress,
    QueueEntry,
    Reads,
    Refreshed,
    Removal,
    Reparented,
    Restart,
    Restored,
    Resumed,
    ReviewMark,
    Set,
    Slept,
    Space,
    Start,
    Statuses,
    Stop2,
    Unmerged,
    Unpaused,
    Update,
    Viewed,
    Watched,
)
from . import acquire, alert, branch, ci, cleanup, config, convert, daemon, demo, files, forge, history, issue, label, lua, network, pr, python, queue, release, repo, review, skill, trigger, types, worktree


def absorb(
    space: Optional[Text] = None,
    *,
    pr: Optional[Text] = None,
    issue: Optional[Text] = None,
    into: Optional[Text] = None,
    method: Optional[Literal["merge", "rebase", "squash"]] = None,
    message: Optional[Text] = None,
    discard_uncommitted: bool = False,
    force: bool = False,
    stdin: Optional[Union[str, bytes]] = None,
) -> Absorbed:
    return _runtime.call(
        "absorb",
        [
            _runtime.value("--pr", pr),
            _runtime.value("--issue", issue),
            _runtime.value("--into", into),
            _runtime.value("--method", method),
            _runtime.value("--message", message),
            _runtime.switch("--discard-uncommitted", discard_uncommitted),
            _runtime.switch("--force", force),
        ],
        [space],
        stdin=stdin,
    )


def adopt(
    path: PathArg,
    *,
    repo: Optional[Text] = None,
    copy: bool = False,
    stdin: Optional[Union[str, bytes]] = None,
) -> Space:
    return _runtime.call(
        "adopt",
        [_runtime.value("--repo", repo), _runtime.switch("--copy", copy)],
        [path],
        stdin=stdin,
    )


def amend(
    post: Text,
    new_text: Optional[Text] = None,
    *,
    body_file: Optional[PathArg] = None,
    attach: Optional[List[Text]] = None,
    space: Optional[Text] = None,
    stdin: Optional[Union[str, bytes]] = None,
) -> Conversed:
    return _runtime.call(
        "amend",
        [
            _runtime.value("--body-file", body_file),
            _runtime.value("--attach", attach),
            _runtime.value("--space", space),
        ],
        [post, new_text],
        stdin=stdin,
    )


def attach(
    workspace: Optional[Text] = None,
    *,
    pr: Optional[Text] = None,
    issue: Optional[Text] = None,
    session: Optional[Text] = None,
    stdin: Optional[Union[str, bytes]] = None,
) -> QueueEntry:
    return _runtime.call(
        "attach",
        [
            _runtime.value("--pr", pr),
            _runtime.value("--issue", issue),
            _runtime.value("--session", session),
        ],
        [workspace],
        stdin=stdin,
    )


def caffeinate(
    level: Optional[Literal["off", "handover", "finish", "on"]] = None,
    *,
    machine: Optional[Union[bool, Text]] = None,
    for_: Optional[Text] = None,
    until: Optional[Text] = None,
    stdin: Optional[Union[str, bytes]] = None,
) -> Caffeine:
    return _runtime.call(
        "caffeinate",
        [
            _runtime.optional_value("--machine", machine),
            _runtime.value("--for", for_),
            _runtime.value("--until", until),
        ],
        [level],
        stdin=stdin,
    )


def catalog(
    kind: Optional[Literal["port", "sim", "containers", "resource", "repo", "secret"]] = None,
    *,
    workspace: Optional[Text] = None,
    pr: Optional[Text] = None,
    issue: Optional[Text] = None,
    stdin: Optional[Union[str, bytes]] = None,
) -> Catalogs:
    return _runtime.call(
        "catalog",
        [
            _runtime.value("--workspace", workspace),
            _runtime.value("--pr", pr),
            _runtime.value("--issue", issue),
        ],
        [kind],
        stdin=stdin,
    )


def cd(
    workspace: Optional[Text] = None,
    *,
    pr: Optional[Text] = None,
    issue: Optional[Text] = None,
    stdin: Optional[Union[str, bytes]] = None,
) -> Directory:
    return _runtime.call(
        "cd",
        [_runtime.value("--pr", pr), _runtime.value("--issue", issue)],
        [workspace],
        stdin=stdin,
    )


def checkpoint(
    workspace: Optional[Text] = None,
    *,
    pr: Optional[Text] = None,
    issue: Optional[Text] = None,
    name: Optional[Text] = None,
    stdin: Optional[Union[str, bytes]] = None,
) -> Checkpoint:
    return _runtime.call(
        "checkpoint",
        [
            _runtime.value("--pr", pr),
            _runtime.value("--issue", issue),
            _runtime.value("--name", name),
        ],
        [workspace],
        stdin=stdin,
    )


def conflicts(
    target: Optional[Text] = None,
    *,
    workspace: Optional[Text] = None,
    pr: Optional[Text] = None,
    issue: Optional[Text] = None,
    stdin: Optional[Union[str, bytes]] = None,
) -> ConflictCheck:
    return _runtime.call(
        "conflicts",
        [
            _runtime.value("--workspace", workspace),
            _runtime.value("--pr", pr),
            _runtime.value("--issue", issue),
        ],
        [target],
        stdin=stdin,
    )


def contribute(
    target: Text,
    *,
    here: bool = False,
    focus: bool = False,
    wait: bool = False,
    branch: Optional[Text] = None,
    agent: Optional[Text] = None,
    now: bool = False,
    model: Optional[Text] = None,
    effort: Optional[Text] = None,
    args: Optional[List[Text]] = None,
    stdin: Optional[Union[str, bytes]] = None,
) -> Start:
    return _runtime.call(
        "contribute",
        [
            _runtime.switch("--here", here),
            _runtime.switch("--focus", focus),
            _runtime.switch("--wait", wait),
            _runtime.value("--branch", branch),
            _runtime.value("--agent", agent),
            _runtime.switch("--now", now),
            _runtime.value("--model", model),
            _runtime.value("--effort", effort),
        ],
        [target],
        trailing=args,
        separated=False,
        stdin=stdin,
    )


def create(
    repository: Optional[Text] = None,
    *,
    repo: Optional[Text] = None,
    branch: Optional[Text] = None,
    issue: Optional[Text] = None,
    no_branch: bool = False,
    path: Optional[PathArg] = None,
    base: Optional[Text] = None,
    git_profile: Optional[Text] = None,
    parent: Optional[Text] = None,
    name: Optional[Text] = None,
    priority: Optional[Text] = None,
    copy: Optional[Union[bool, Text]] = None,
    checkpoint: Optional[Text] = None,
    skip_setup: bool = False,
    disposable: bool = False,
    yes: bool = False,
    stdin: Optional[Union[str, bytes]] = None,
) -> Created:
    return _runtime.call(
        "create",
        [
            _runtime.value("--repo", repo),
            _runtime.value("--branch", branch),
            _runtime.value("--issue", issue),
            _runtime.switch("--no-branch", no_branch),
            _runtime.value("--path", path),
            _runtime.value("--base", base),
            _runtime.value("--git-profile", git_profile),
            _runtime.value("--parent", parent),
            _runtime.value("--name", name),
            _runtime.value("--priority", priority),
            _runtime.optional_value("--copy", copy),
            _runtime.value("--checkpoint", checkpoint),
            _runtime.switch("--skip-setup", skip_setup),
            _runtime.switch("--disposable", disposable),
            _runtime.switch("--yes", yes),
        ],
        [repository],
        stdin=stdin,
    )


def diff(
    target: Optional[Text] = None,
    *,
    issue: Optional[Text] = None,
    thread: Optional[Text] = None,
    since: Optional[int] = None,
    stdin: Optional[Union[str, bytes]] = None,
) -> List[EditDiff]:
    return _runtime.call(
        "diff",
        [
            _runtime.value("--issue", issue),
            _runtime.value("--thread", thread),
            _runtime.value("--since", since),
        ],
        [target],
        stdin=stdin,
    )


def done(
    space: Optional[Text] = None,
    *,
    pr: Optional[Text] = None,
    issue: Optional[Text] = None,
    cleanup: bool = False,
    integrated: bool = False,
    undo: bool = False,
    keep_demos: bool = False,
    attach: Optional[List[Text]] = None,
    summary: Optional[Text] = None,
    stdin: Optional[Union[str, bytes]] = None,
) -> Done2:
    return _runtime.call(
        "done",
        [
            _runtime.value("--pr", pr),
            _runtime.value("--issue", issue),
            _runtime.switch("--cleanup", cleanup),
            _runtime.switch("--integrated", integrated),
            _runtime.switch("--undo", undo),
            _runtime.switch("--keep-demos", keep_demos),
            _runtime.value("--attach", attach),
            _runtime.value("--summary", summary),
        ],
        [space],
        stdin=stdin,
    )


def inbox(
    *,
    repo: Optional[Text] = None,
    print: bool = False,
    stdin: Optional[Union[str, bytes]] = None,
) -> List[Item2]:
    return _runtime.call(
        "inbox",
        [_runtime.value("--repo", repo), _runtime.switch("--print", print)],
        stdin=stdin,
    )


def interrupt(
    *space: Text,
    pr: Optional[Text] = None,
    issue: Optional[Text] = None,
    stdin: Optional[Union[str, bytes]] = None,
) -> Interrupted:
    return _runtime.call(
        "interrupt",
        [_runtime.value("--pr", pr), _runtime.value("--issue", issue)],
        [*space],
        stdin=stdin,
    )


def leases(
    kind: Optional[Literal["hold", "port", "sim", "containers", "resource", "repo"]] = None,
    *,
    machine: Optional[Union[bool, Text]] = None,
    space: Optional[Text] = None,
    pr: Optional[Text] = None,
    issue: Optional[Text] = None,
    all: bool = False,
    stdin: Optional[Union[str, bytes]] = None,
) -> ListingOfLeaseListing:
    return _runtime.call(
        "leases",
        [
            _runtime.optional_value("--machine", machine),
            _runtime.value("--space", space),
            _runtime.value("--pr", pr),
            _runtime.value("--issue", issue),
            _runtime.switch("--all", all),
        ],
        [kind],
        stdin=stdin,
    )


def link(
    *args: Text,
    space: Optional[Text] = None,
    yes: bool = False,
    stdin: Optional[Union[str, bytes]] = None,
) -> Linked:
    return _runtime.call(
        "link",
        [_runtime.value("--space", space), _runtime.switch("--yes", yes)],
        [*args],
        stdin=stdin,
    )


def list(
    *,
    chats: bool = False,
    repo: Optional[Text] = None,
    status: Optional[List[Literal["working", "process-running", "parent-working", "needs-input", "ready", "stopped", "failed", "starting", "preparing", "restoring", "updating", "reconciling", "stopping", "removing", "moving", "queued", "blocked", "preparation-blocked", "waiting", "asleep", "inactive", "finished"]]] = None,
    print: bool = False,
    hidden: bool = False,
    machine: Optional[Union[bool, Text]] = None,
    stdin: Optional[Union[str, bytes]] = None,
) -> List[ListedSpace]:
    return _runtime.call(
        "list",
        [
            _runtime.switch("--chats", chats),
            _runtime.value("--repo", repo),
            _runtime.delimited("--status", status, ","),
            _runtime.switch("--print", print),
            _runtime.switch("--hidden", hidden),
            _runtime.optional_value("--machine", machine),
        ],
        stdin=stdin,
    )


@overload
def log(
    space: Optional[Text] = None,
    *,
    machine: Optional[Union[bool, Text]] = None,
    pr: Optional[Text] = None,
    issue: Optional[Text] = None,
    all: bool = False,
    limit: Optional[int] = None,
    follow: Literal[False] = False,
    stdin: Optional[Union[str, bytes]] = None,
) -> List[ListingOfNullable_LogEntry]: ...


@overload
def log(
    space: Optional[Text] = None,
    *,
    machine: Optional[Union[bool, Text]] = None,
    pr: Optional[Text] = None,
    issue: Optional[Text] = None,
    all: bool = False,
    limit: Optional[int] = None,
    follow: Literal[True],
    stdin: Optional[Union[str, bytes]] = None,
) -> _runtime.Stream[ListingOfNullable_LogEntry]: ...


@overload
def log(
    space: Optional[Text] = None,
    *,
    machine: Optional[Union[bool, Text]] = None,
    pr: Optional[Text] = None,
    issue: Optional[Text] = None,
    all: bool = False,
    limit: Optional[int] = None,
    follow: bool,
    stdin: Optional[Union[str, bytes]] = None,
) -> Union[List[ListingOfNullable_LogEntry], _runtime.Stream[ListingOfNullable_LogEntry]]: ...


def log(
    space: Optional[Text] = None,
    *,
    machine: Optional[Union[bool, Text]] = None,
    pr: Optional[Text] = None,
    issue: Optional[Text] = None,
    all: bool = False,
    limit: Optional[int] = None,
    follow: bool = False,
    stdin: Optional[Union[str, bytes]] = None,
) -> Union[List[ListingOfNullable_LogEntry], _runtime.Stream[ListingOfNullable_LogEntry]]:
    return _runtime.call(
        "log",
        [
            _runtime.optional_value("--machine", machine),
            _runtime.value("--pr", pr),
            _runtime.value("--issue", issue),
            _runtime.switch("--all", all),
            _runtime.value("--limit", limit),
            _runtime.switch("--follow", follow),
        ],
        [space],
        stdin=stdin,
        stream_item=ListingOfNullable_LogEntry if follow else None,
    )


def merge(
    pr: Optional[Text] = None,
    *,
    space: Optional[Text] = None,
    repo: Optional[Text] = None,
    method: Optional[Literal["merge", "rebase", "squash"]] = None,
    message: Optional[Text] = None,
    delete_branch: bool = False,
    auto: bool = False,
    cancel_auto: bool = False,
    push: bool = False,
    no_push: bool = False,
    yes: bool = False,
    stdin: Optional[Union[str, bytes]] = None,
) -> Merged:
    return _runtime.call(
        "merge",
        [
            _runtime.value("--space", space),
            _runtime.value("--repo", repo),
            _runtime.value("--method", method),
            _runtime.value("--message", message),
            _runtime.switch("--delete-branch", delete_branch),
            _runtime.switch("--auto", auto),
            _runtime.switch("--cancel-auto", cancel_auto),
            _runtime.switch("--push", push),
            _runtime.switch("--no-push", no_push),
            _runtime.switch("--yes", yes),
        ],
        [pr],
        stdin=stdin,
    )


def move(
    *space: Text,
    pr: Optional[Text] = None,
    issue: Optional[Text] = None,
    all: bool = False,
    repo: Optional[Text] = None,
    ssh: Optional[Text] = None,
    machine: Optional[Union[bool, Text]] = None,
    output: Optional[PathArg] = None,
    keep: bool = False,
    checkpoint: Optional[Text] = None,
    recursive: bool = False,
    no_recursive: bool = False,
    no_resume: bool = False,
    shoal: Optional[Text] = None,
    yes: bool = False,
    stdin: Optional[Union[str, bytes]] = None,
) -> Move:
    return _runtime.call(
        "move",
        [
            _runtime.value("--pr", pr),
            _runtime.value("--issue", issue),
            _runtime.switch("--all", all),
            _runtime.value("--repo", repo),
            _runtime.value("--ssh", ssh),
            _runtime.optional_value("--machine", machine),
            _runtime.value("--output", output),
            _runtime.switch("--keep", keep),
            _runtime.value("--checkpoint", checkpoint),
            _runtime.switch("--recursive", recursive),
            _runtime.switch("--no-recursive", no_recursive),
            _runtime.switch("--no-resume", no_resume),
            _runtime.value("--shoal", shoal),
            _runtime.switch("--yes", yes),
        ],
        [*space],
        stdin=stdin,
    )


def pause(
    *,
    machine: Optional[Union[bool, Text]] = None,
    stdin: Optional[Union[str, bytes]] = None,
) -> Paused:
    return _runtime.call("pause", [_runtime.optional_value("--machine", machine)], stdin=stdin)


def progress(
    status: Optional[Text] = None,
    *,
    steps: bool = False,
    add_blocker: Optional[Text] = None,
    reason: Optional[Text] = None,
    remove_blocker: Optional[Text] = None,
    step: Optional[Text] = None,
    space: Optional[Text] = None,
    stdin: Optional[Union[str, bytes]] = None,
) -> Optional[Progress]:
    return _runtime.call(
        "progress",
        [
            _runtime.switch("--steps", steps),
            _runtime.value("--add-blocker", add_blocker),
            _runtime.value("--reason", reason),
            _runtime.value("--remove-blocker", remove_blocker),
            _runtime.value("--step", step),
            _runtime.value("--space", space),
        ],
        [status],
        stdin=stdin,
    )


def read(
    *reads: Text,
    space: Optional[Text] = None,
    stdin: Optional[Union[str, bytes]] = None,
) -> Reads:
    return _runtime.call("read", [_runtime.value("--space", space)], [*reads], stdin=stdin)


def ready(
    item: Optional[Text] = None,
    *,
    space: Optional[Text] = None,
    undo: bool = False,
    draft: bool = False,
    no_draft: bool = False,
    stdin: Optional[Union[str, bytes]] = None,
) -> List[ReviewMark]:
    return _runtime.call(
        "ready",
        [
            _runtime.value("--space", space),
            _runtime.switch("--undo", undo),
            _runtime.switch("--draft", draft),
            _runtime.switch("--no-draft", no_draft),
        ],
        [item],
        stdin=stdin,
    )


def refresh(
    workspace: Optional[Text] = None,
    *,
    pr: Optional[Text] = None,
    issue: Optional[Text] = None,
    stdin: Optional[Union[str, bytes]] = None,
) -> Refreshed:
    return _runtime.call(
        "refresh",
        [_runtime.value("--pr", pr), _runtime.value("--issue", issue)],
        [workspace],
        stdin=stdin,
    )


def reparent(
    space: Text,
    parent: Text,
    *,
    stdin: Optional[Union[str, bytes]] = None,
) -> Reparented:
    return _runtime.call("reparent", [], [space, parent], stdin=stdin)


def resolve(
    conversation: Text,
    outcome: Optional[Literal["answered", "done", "fixed", "false-positive", "wont-fix", "deferred", "duplicate", "withdrawn", "closed", "dismissed"]] = None,
    *,
    space: Optional[Text] = None,
    of: Optional[Text] = None,
    reason: Optional[Text] = None,
    issue: Optional[Text] = None,
    undo: bool = False,
    yes: bool = False,
    stdin: Optional[Union[str, bytes]] = None,
) -> Conversed:
    return _runtime.call(
        "resolve",
        [
            _runtime.value("--space", space),
            _runtime.value("--of", of),
            _runtime.value("--reason", reason),
            _runtime.value("--issue", issue),
            _runtime.switch("--undo", undo),
            _runtime.switch("--yes", yes),
        ],
        [conversation, outcome],
        stdin=stdin,
    )


def restart(
    *space: Text,
    pr: Optional[Text] = None,
    issue: Optional[Text] = None,
    all: bool = False,
    machine: Optional[List[Union[bool, Text]]] = None,
    agent: Optional[Text] = None,
    wait: bool = False,
    sequential: bool = False,
    in_place: bool = False,
    permission: Optional[List[Text]] = None,
    cancel: bool = False,
    stdin: Optional[Union[str, bytes]] = None,
) -> Restart:
    return _runtime.call(
        "restart",
        [
            _runtime.value("--pr", pr),
            _runtime.value("--issue", issue),
            _runtime.switch("--all", all),
            _runtime.optional_value("--machine", machine),
            _runtime.value("--agent", agent),
            _runtime.switch("--wait", wait),
            _runtime.switch("--sequential", sequential),
            _runtime.switch("--in-place", in_place),
            _runtime.value("--permission", permission),
            _runtime.switch("--cancel", cancel),
        ],
        [*space],
        stdin=stdin,
    )


def restore(
    *space: Text,
    pr: Optional[Text] = None,
    issue: Optional[Text] = None,
    all: bool = False,
    machine: Optional[List[Union[bool, Text]]] = None,
    from_: Optional[List[PathArg]] = None,
    repo: Optional[Text] = None,
    keep_sessions: bool = False,
    new_sessions: bool = False,
    parent: Optional[Text] = None,
    checkpoint: Optional[Union[bool, Text]] = None,
    discard_agent: bool = False,
    execution: Optional[Text] = None,
    no_resume: bool = False,
    now: bool = False,
    focus: bool = False,
    permission: Optional[List[Text]] = None,
    stdin: Optional[Union[str, bytes]] = None,
) -> Restored:
    return _runtime.call(
        "restore",
        [
            _runtime.value("--pr", pr),
            _runtime.value("--issue", issue),
            _runtime.switch("--all", all),
            _runtime.optional_value("--machine", machine),
            _runtime.value("--from", from_),
            _runtime.value("--repo", repo),
            _runtime.switch("--keep-sessions", keep_sessions),
            _runtime.switch("--new-sessions", new_sessions),
            _runtime.value("--parent", parent),
            _runtime.optional_value("--checkpoint", checkpoint),
            _runtime.switch("--discard-agent", discard_agent),
            _runtime.value("--execution", execution),
            _runtime.switch("--no-resume", no_resume),
            _runtime.switch("--now", now),
            _runtime.switch("--focus", focus),
            _runtime.value("--permission", permission),
        ],
        [*space],
        stdin=stdin,
    )


def resume(
    *space: Text,
    pr: Optional[Text] = None,
    issue: Optional[Text] = None,
    all: bool = False,
    machine: Optional[List[Union[bool, Text]]] = None,
    execution: Optional[Text] = None,
    now: bool = False,
    focus: bool = False,
    permission: Optional[List[Text]] = None,
    stdin: Optional[Union[str, bytes]] = None,
) -> Resumed:
    return _runtime.call(
        "resume",
        [
            _runtime.value("--pr", pr),
            _runtime.value("--issue", issue),
            _runtime.switch("--all", all),
            _runtime.optional_value("--machine", machine),
            _runtime.value("--execution", execution),
            _runtime.switch("--now", now),
            _runtime.switch("--focus", focus),
            _runtime.value("--permission", permission),
        ],
        [*space],
        stdin=stdin,
    )


def rm(
    *space: Text,
    pr: Optional[Text] = None,
    issue: Optional[Text] = None,
    yes: bool = False,
    wait: bool = False,
    stdin: Optional[Union[str, bytes]] = None,
) -> Removal:
    return _runtime.call(
        "rm",
        [
            _runtime.value("--pr", pr),
            _runtime.value("--issue", issue),
            _runtime.switch("--yes", yes),
            _runtime.switch("--wait", wait),
        ],
        [*space],
        stdin=stdin,
    )


def run(
    name: Optional[Text] = None,
    *,
    workspace: Optional[Text] = None,
    pr: Optional[Text] = None,
    issue: Optional[Text] = None,
    now: bool = False,
    attached: bool = False,
    args: Optional[List[Text]] = None,
    stdin: Optional[Union[str, bytes]] = None,
) -> Union[List[CommandDefinition], Passed]:
    return _runtime.call(
        "run",
        [
            _runtime.value("--workspace", workspace),
            _runtime.value("--pr", pr),
            _runtime.value("--issue", issue),
            _runtime.switch("--now", now),
            _runtime.switch("--attached", attached),
        ],
        [name],
        trailing=args,
        separated=False,
        stdin=stdin,
        passthrough=_runtime.given(name) or _runtime.given(args),
    )


def send(
    *args: Text,
    body_file: Optional[PathArg] = None,
    in_chat: bool = False,
    attach: Optional[List[Text]] = None,
    wake: bool = False,
    space: Optional[Text] = None,
    pr: Optional[Text] = None,
    issue: Optional[Text] = None,
    all: bool = False,
    repo: Optional[Union[bool, Text]] = None,
    ui: Optional[PathArg] = None,
    choice: Optional[List[Text]] = None,
    recommend: Optional[Text] = None,
    reason: Optional[Text] = None,
    action: Optional[Text] = None,
    value: Optional[List[Text]] = None,
    code: Optional[List[Text]] = None,
    edits: Optional[List[Text]] = None,
    wait: bool = False,
    stdin: Optional[Union[str, bytes]] = None,
) -> Delivered:
    return _runtime.call(
        "send",
        [
            _runtime.value("--body-file", body_file),
            _runtime.switch("--in-chat", in_chat),
            _runtime.value("--attach", attach),
            _runtime.switch("--wake", wake),
            _runtime.value("--space", space),
            _runtime.value("--pr", pr),
            _runtime.value("--issue", issue),
            _runtime.switch("--all", all),
            _runtime.optional_value("--repo", repo),
            _runtime.value("--ui", ui),
            _runtime.value("--choice", choice),
            _runtime.value("--recommend", recommend),
            _runtime.value("--reason", reason),
            _runtime.value("--action", action),
            _runtime.value("--value", value),
            _runtime.value("--code", code),
            _runtime.delimited("--edits", edits, ","),
            _runtime.switch("--wait", wait),
        ],
        [*args],
        stdin=stdin,
    )


def set(
    space: Optional[Text] = None,
    *,
    pr: Optional[Text] = None,
    issue: Optional[Text] = None,
    name: Optional[Text] = None,
    request_name: bool = False,
    priority: Optional[Text] = None,
    add_blocker: Optional[List[Text]] = None,
    remove_blocker: Optional[List[Text]] = None,
    reason: Optional[Text] = None,
    recursive: bool = False,
    stdin: Optional[Union[str, bytes]] = None,
) -> Set:
    return _runtime.call(
        "set",
        [
            _runtime.value("--pr", pr),
            _runtime.value("--issue", issue),
            _runtime.value("--name", name),
            _runtime.switch("--request-name", request_name),
            _runtime.value("--priority", priority),
            _runtime.value("--add-blocker", add_blocker),
            _runtime.value("--remove-blocker", remove_blocker),
            _runtime.value("--reason", reason),
            _runtime.switch("--recursive", recursive),
        ],
        [space],
        stdin=stdin,
    )


def setup(
    workspace: Optional[Text] = None,
    *,
    pr: Optional[Text] = None,
    issue: Optional[Text] = None,
    skip: bool = False,
    machine: Optional[Union[bool, Text]] = None,
    stdin: Optional[Union[str, bytes]] = None,
) -> Space:
    return _runtime.call(
        "setup",
        [
            _runtime.value("--pr", pr),
            _runtime.value("--issue", issue),
            _runtime.switch("--skip", skip),
            _runtime.optional_value("--machine", machine),
        ],
        [workspace],
        stdin=stdin,
    )


def sleep(
    space: Optional[Text] = None,
    *,
    pr: Optional[Text] = None,
    issue: Optional[Text] = None,
    after_each_turn: bool = False,
    manual: bool = False,
    interrupt: bool = False,
    undo: bool = False,
    for_: Optional[Text] = None,
    until: Optional[Text] = None,
    message: Optional[List[Text]] = None,
    stdin: Optional[Union[str, bytes]] = None,
) -> Slept:
    return _runtime.call(
        "sleep",
        [
            _runtime.value("--pr", pr),
            _runtime.value("--issue", issue),
            _runtime.switch("--after-each-turn", after_each_turn),
            _runtime.switch("--manual", manual),
            _runtime.switch("--interrupt", interrupt),
            _runtime.switch("--undo", undo),
            _runtime.value("--for", for_),
            _runtime.value("--until", until),
        ],
        [space],
        trailing=message,
        separated=False,
        stdin=stdin,
    )


def start(
    repository: Optional[Text] = None,
    *,
    mode: Optional[Text] = None,
    permission: Optional[List[Text]] = None,
    priority: Optional[Text] = None,
    in_: Optional[Union[bool, Text]] = None,
    read: Optional[List[Text]] = None,
    replace: bool = False,
    parent: Optional[Text] = None,
    machine: Optional[Union[bool, Text]] = None,
    here: bool = False,
    focus: bool = False,
    wait: bool = False,
    repo: Optional[Text] = None,
    branch: Optional[Text] = None,
    issue: Optional[Union[bool, Text]] = None,
    pr: Optional[Union[bool, Text]] = None,
    ci: Optional[Union[bool, Text]] = None,
    path: Optional[PathArg] = None,
    base: Optional[Text] = None,
    git_profile: Optional[Text] = None,
    agent: Optional[Text] = None,
    fork: bool = False,
    now: bool = False,
    add_blocker: Optional[List[Text]] = None,
    yes: bool = False,
    name: Optional[Text] = None,
    copy: Optional[Union[bool, Text]] = None,
    checkpoint: Optional[Text] = None,
    skip_setup: bool = False,
    disposable: bool = False,
    model: Optional[Text] = None,
    effort: Optional[Text] = None,
    prompt: Optional[Text] = None,
    args: Optional[List[Text]] = None,
    stdin: Optional[Union[str, bytes]] = None,
) -> Start:
    return _runtime.call(
        "start",
        [
            _runtime.value("--mode", mode),
            _runtime.value("--permission", permission),
            _runtime.value("--priority", priority),
            _runtime.optional_value("--in", in_),
            _runtime.value("--read", read),
            _runtime.switch("--replace", replace),
            _runtime.value("--parent", parent),
            _runtime.optional_value("--machine", machine),
            _runtime.switch("--here", here),
            _runtime.switch("--focus", focus),
            _runtime.switch("--wait", wait),
            _runtime.value("--repo", repo),
            _runtime.value("--branch", branch),
            _runtime.optional_value("--issue", issue),
            _runtime.optional_value("--pr", pr),
            _runtime.optional_value("--ci", ci),
            _runtime.value("--path", path),
            _runtime.value("--base", base),
            _runtime.value("--git-profile", git_profile),
            _runtime.value("--agent", agent),
            _runtime.switch("--fork", fork),
            _runtime.switch("--now", now),
            _runtime.value("--add-blocker", add_blocker),
            _runtime.switch("--yes", yes),
            _runtime.value("--name", name),
            _runtime.optional_value("--copy", copy),
            _runtime.value("--checkpoint", checkpoint),
            _runtime.switch("--skip-setup", skip_setup),
            _runtime.switch("--disposable", disposable),
            _runtime.value("--model", model),
            _runtime.value("--effort", effort),
            _runtime.value("--prompt", prompt),
        ],
        [repository],
        trailing=args,
        separated=False,
        stdin=stdin,
    )


def status(
    space: Optional[Text] = None,
    item: Optional[Text] = None,
    *,
    limit: Optional[int] = None,
    after: Optional[Text] = None,
    stdin: Optional[Union[str, bytes]] = None,
) -> Statuses:
    return _runtime.call(
        "status",
        [_runtime.value("--limit", limit), _runtime.value("--after", after)],
        [space, item],
        stdin=stdin,
    )


def stop(
    *space: Text,
    pr: Optional[Text] = None,
    issue: Optional[Text] = None,
    all: bool = False,
    machine: Optional[List[Union[bool, Text]]] = None,
    yes: bool = False,
    skip_children: bool = False,
    processes: bool = False,
    leftovers: bool = False,
    stdin: Optional[Union[str, bytes]] = None,
) -> Stop2:
    return _runtime.call(
        "stop",
        [
            _runtime.value("--pr", pr),
            _runtime.value("--issue", issue),
            _runtime.switch("--all", all),
            _runtime.optional_value("--machine", machine),
            _runtime.switch("--yes", yes),
            _runtime.switch("--skip-children", skip_children),
            _runtime.switch("--processes", processes),
            _runtime.switch("--leftovers", leftovers),
        ],
        [*space],
        stdin=stdin,
    )


def unlink(
    *args: Text,
    space: Optional[Text] = None,
    stdin: Optional[Union[str, bytes]] = None,
) -> Linked:
    return _runtime.call("unlink", [_runtime.value("--space", space)], [*args], stdin=stdin)


def unmerge(
    *,
    space: Optional[Text] = None,
    pr: Optional[Text] = None,
    issue: Optional[Text] = None,
    stdin: Optional[Union[str, bytes]] = None,
) -> Unmerged:
    return _runtime.call(
        "unmerge",
        [
            _runtime.value("--space", space),
            _runtime.value("--pr", pr),
            _runtime.value("--issue", issue),
        ],
        stdin=stdin,
    )


def unpause(
    *,
    machine: Optional[Union[bool, Text]] = None,
    stdin: Optional[Union[str, bytes]] = None,
) -> Unpaused:
    return _runtime.call(
        "unpause",
        [_runtime.optional_value("--machine", machine)],
        stdin=stdin,
    )


def unread(
    *reads: Text,
    space: Optional[Text] = None,
    stdin: Optional[Union[str, bytes]] = None,
) -> Reads:
    return _runtime.call("unread", [_runtime.value("--space", space)], [*reads], stdin=stdin)


def update(*, version: Optional[Text] = None, stdin: Optional[Union[str, bytes]] = None) -> Update:
    return _runtime.call("update", [_runtime.value("--version", version)], stdin=stdin)


def view(
    item: Optional[Text] = None,
    *,
    space: Optional[Text] = None,
    repo: Optional[Text] = None,
    no_comments: bool = False,
    check: Optional[Text] = None,
    job: Optional[Text] = None,
    web: bool = False,
    limit: Optional[int] = None,
    after: Optional[Text] = None,
    stdin: Optional[Union[str, bytes]] = None,
) -> Viewed:
    return _runtime.call(
        "view",
        [
            _runtime.value("--space", space),
            _runtime.value("--repo", repo),
            _runtime.switch("--no-comments", no_comments),
            _runtime.value("--check", check),
            _runtime.value("--job", job),
            _runtime.switch("--web", web),
            _runtime.value("--limit", limit),
            _runtime.value("--after", after),
        ],
        [item],
        stdin=stdin,
    )


def watch(
    item: Optional[Text] = None,
    *,
    space: Optional[Text] = None,
    repo: Optional[Text] = None,
    timeout: Optional[int] = None,
    stdin: Optional[Union[str, bytes]] = None,
) -> Watched:
    return _runtime.call(
        "watch",
        [
            _runtime.value("--space", space),
            _runtime.value("--repo", repo),
            _runtime.value("--timeout", timeout),
        ],
        [item],
        stdin=stdin,
    )
