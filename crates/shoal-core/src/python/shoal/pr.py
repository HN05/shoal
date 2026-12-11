# Generated from Shoal's pinned commands by shoal-cli's tests: rewrite it with SHOAL_WRITE_PINS=1.
from __future__ import annotations

from typing import List, Literal, Optional, Tuple, Union
from ._runtime import PathArg, Text
from . import _runtime
from .types import Item2, ItemOpened, Reverted, Reviewer


def close(
    item: Optional[Text] = None,
    *,
    space: Optional[Text] = None,
    repo: Optional[Text] = None,
    stdin: Optional[Union[str, bytes]] = None,
) -> Item2:
    return _runtime.call(
        "pr close",
        [_runtime.value("--space", space), _runtime.value("--repo", repo)],
        [item],
        stdin=stdin,
    )


def comment(
    item: Optional[Text] = None,
    *,
    space: Optional[Text] = None,
    repo: Optional[Text] = None,
    body: Optional[Text] = None,
    body_file: Optional[PathArg] = None,
    attach: Optional[List[Text]] = None,
    edit: Optional[Text] = None,
    stdin: Optional[Union[str, bytes]] = None,
) -> Item2:
    return _runtime.call(
        "pr comment",
        [
            _runtime.value("--space", space),
            _runtime.value("--repo", repo),
            _runtime.value("--body", body),
            _runtime.value("--body-file", body_file),
            _runtime.value("--attach", attach),
            _runtime.value("--edit", edit),
        ],
        [item],
        stdin=stdin,
    )


def edit(
    item: Optional[Text] = None,
    *,
    space: Optional[Text] = None,
    repo: Optional[Text] = None,
    title: Optional[Text] = None,
    body: Optional[Text] = None,
    body_file: Optional[PathArg] = None,
    attach: Optional[List[Text]] = None,
    add_label: Optional[List[Text]] = None,
    remove_label: Optional[List[Text]] = None,
    add_assignee: Optional[List[Text]] = None,
    remove_assignee: Optional[List[Text]] = None,
    milestone: Optional[Text] = None,
    clear_milestone: bool = False,
    base: Optional[Text] = None,
    add_reviewer: Optional[List[Text]] = None,
    remove_reviewer: Optional[List[Text]] = None,
    draft: bool = False,
    no_draft: bool = False,
    stdin: Optional[Union[str, bytes]] = None,
) -> Item2:
    return _runtime.call(
        "pr edit",
        [
            _runtime.value("--space", space),
            _runtime.value("--repo", repo),
            _runtime.value("--title", title),
            _runtime.value("--body", body),
            _runtime.value("--body-file", body_file),
            _runtime.value("--attach", attach),
            _runtime.value("--add-label", add_label),
            _runtime.value("--remove-label", remove_label),
            _runtime.value("--add-assignee", add_assignee),
            _runtime.value("--remove-assignee", remove_assignee),
            _runtime.value("--milestone", milestone),
            _runtime.switch("--clear-milestone", clear_milestone),
            _runtime.value("--base", base),
            _runtime.value("--add-reviewer", add_reviewer),
            _runtime.value("--remove-reviewer", remove_reviewer),
            _runtime.switch("--draft", draft),
            _runtime.switch("--no-draft", no_draft),
        ],
        [item],
        stdin=stdin,
    )


def ls(
    *query: Text,
    match: Optional[Literal["keyword", "meaning", "both"]] = None,
    repo: Optional[Text] = None,
    state: Optional[Literal["open", "closed", "all"]] = None,
    label: Optional[List[Text]] = None,
    author: Optional[Text] = None,
    limit: Optional[int] = None,
    stdin: Optional[Union[str, bytes]] = None,
) -> List[Item2]:
    return _runtime.call(
        "pr ls",
        [
            _runtime.value("--match", match),
            _runtime.value("--repo", repo),
            _runtime.value("--state", state),
            _runtime.value("--label", label),
            _runtime.value("--author", author),
            _runtime.value("--limit", limit),
        ],
        [*query],
        stdin=stdin,
    )


def open(
    *,
    workspace: Optional[Text] = None,
    title: Optional[Text] = None,
    body: Optional[Text] = None,
    body_file: Optional[PathArg] = None,
    attach: Optional[List[Text]] = None,
    base: Optional[Text] = None,
    draft: bool = False,
    no_draft: bool = False,
    label: Optional[List[Text]] = None,
    reviewer: Optional[List[Text]] = None,
    assignee: Optional[List[Text]] = None,
    milestone: Optional[Text] = None,
    stdin: Optional[Union[str, bytes]] = None,
) -> ItemOpened:
    return _runtime.call(
        "pr open",
        [
            _runtime.value("--workspace", workspace),
            _runtime.value("--title", title),
            _runtime.value("--body", body),
            _runtime.value("--body-file", body_file),
            _runtime.value("--attach", attach),
            _runtime.value("--base", base),
            _runtime.switch("--draft", draft),
            _runtime.switch("--no-draft", no_draft),
            _runtime.value("--label", label),
            _runtime.value("--reviewer", reviewer),
            _runtime.value("--assignee", assignee),
            _runtime.value("--milestone", milestone),
        ],
        stdin=stdin,
    )


def react(
    reaction: Text,
    item: Optional[Text] = None,
    *,
    comment: Optional[Text] = None,
    remove: bool = False,
    space: Optional[Text] = None,
    repo: Optional[Text] = None,
    stdin: Optional[Union[str, bytes]] = None,
) -> Item2:
    return _runtime.call(
        "pr react",
        [
            _runtime.value("--comment", comment),
            _runtime.switch("--remove", remove),
            _runtime.value("--space", space),
            _runtime.value("--repo", repo),
        ],
        [reaction, item],
        stdin=stdin,
    )


def reopen(
    item: Optional[Text] = None,
    *,
    space: Optional[Text] = None,
    repo: Optional[Text] = None,
    stdin: Optional[Union[str, bytes]] = None,
) -> Item2:
    return _runtime.call(
        "pr reopen",
        [_runtime.value("--space", space), _runtime.value("--repo", repo)],
        [item],
        stdin=stdin,
    )


def reply(
    comment: Text,
    item: Optional[Text] = None,
    *,
    space: Optional[Text] = None,
    repo: Optional[Text] = None,
    body: Optional[Text] = None,
    body_file: Optional[PathArg] = None,
    stdin: Optional[Union[str, bytes]] = None,
) -> Item2:
    return _runtime.call(
        "pr reply",
        [
            _runtime.value("--space", space),
            _runtime.value("--repo", repo),
            _runtime.value("--body", body),
            _runtime.value("--body-file", body_file),
        ],
        [comment, item],
        stdin=stdin,
    )


def resolve(
    comment: Text,
    item: Optional[Text] = None,
    *,
    space: Optional[Text] = None,
    repo: Optional[Text] = None,
    body: Optional[Text] = None,
    body_file: Optional[PathArg] = None,
    yes: bool = False,
    stdin: Optional[Union[str, bytes]] = None,
) -> Item2:
    return _runtime.call(
        "pr resolve",
        [
            _runtime.value("--space", space),
            _runtime.value("--repo", repo),
            _runtime.value("--body", body),
            _runtime.value("--body-file", body_file),
            _runtime.switch("--yes", yes),
        ],
        [comment, item],
        stdin=stdin,
    )


def revert(
    item: Optional[Text] = None,
    *,
    space: Optional[Text] = None,
    title: Optional[Text] = None,
    body: Optional[Text] = None,
    body_file: Optional[PathArg] = None,
    attach: Optional[List[Text]] = None,
    draft: bool = False,
    no_draft: bool = False,
    label: Optional[List[Text]] = None,
    reviewer: Optional[List[Text]] = None,
    stdin: Optional[Union[str, bytes]] = None,
) -> Reverted:
    return _runtime.call(
        "pr revert",
        [
            _runtime.value("--space", space),
            _runtime.value("--title", title),
            _runtime.value("--body", body),
            _runtime.value("--body-file", body_file),
            _runtime.value("--attach", attach),
            _runtime.switch("--draft", draft),
            _runtime.switch("--no-draft", no_draft),
            _runtime.value("--label", label),
            _runtime.value("--reviewer", reviewer),
        ],
        [item],
        stdin=stdin,
    )


def review(
    item: Optional[Text] = None,
    *,
    space: Optional[Text] = None,
    repo: Optional[Text] = None,
    comment: bool = False,
    approve: bool = False,
    request_changes: bool = False,
    body: Optional[Text] = None,
    body_file: Optional[PathArg] = None,
    line: Optional[List[Tuple[Text, Text]]] = None,
    old_line: Optional[List[Tuple[Text, Text]]] = None,
    comments_file: Optional[PathArg] = None,
    stdin: Optional[Union[str, bytes]] = None,
) -> Item2:
    return _runtime.call(
        "pr review",
        [
            _runtime.value("--space", space),
            _runtime.value("--repo", repo),
            _runtime.switch("--comment", comment),
            _runtime.switch("--approve", approve),
            _runtime.switch("--request-changes", request_changes),
            _runtime.value("--body", body),
            _runtime.value("--body-file", body_file),
            _runtime.values("--line", line, 2),
            _runtime.values("--old-line", old_line, 2),
            _runtime.value("--comments-file", comments_file),
        ],
        [item],
        stdin=stdin,
    )


def reviewers(
    item: Optional[Text] = None,
    *,
    space: Optional[Text] = None,
    repo: Optional[Text] = None,
    stdin: Optional[Union[str, bytes]] = None,
) -> List[Reviewer]:
    return _runtime.call(
        "pr reviewers",
        [_runtime.value("--space", space), _runtime.value("--repo", repo)],
        [item],
        stdin=stdin,
    )


def unresolve(
    comment: Text,
    item: Optional[Text] = None,
    *,
    space: Optional[Text] = None,
    repo: Optional[Text] = None,
    stdin: Optional[Union[str, bytes]] = None,
) -> Item2:
    return _runtime.call(
        "pr unresolve",
        [_runtime.value("--space", space), _runtime.value("--repo", repo)],
        [comment, item],
        stdin=stdin,
    )


def update(
    item: Optional[Text] = None,
    *,
    space: Optional[Text] = None,
    repo: Optional[Text] = None,
    method: Optional[Literal["merge", "rebase"]] = None,
    stdin: Optional[Union[str, bytes]] = None,
) -> Item2:
    return _runtime.call(
        "pr update",
        [
            _runtime.value("--space", space),
            _runtime.value("--repo", repo),
            _runtime.value("--method", method),
        ],
        [item],
        stdin=stdin,
    )
