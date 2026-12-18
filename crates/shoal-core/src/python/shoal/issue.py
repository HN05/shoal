# Generated from Shoal's pinned commands by shoal-cli's tests: rewrite it with SHOAL_WRITE_PINS=1.
from __future__ import annotations

from typing import List, Literal, Optional, Union
from ._runtime import PathArg, Text
from . import _runtime
from .types import IssueEdited, Item2, ItemOpened


def close(
    item: Optional[Text] = None,
    *,
    space: Optional[Text] = None,
    repo: Optional[Text] = None,
    stdin: Optional[Union[str, bytes]] = None,
) -> Item2:
    return _runtime.call(
        "issue close",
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
        "issue comment",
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
    add_blocker: Optional[List[Text]] = None,
    remove_blocker: Optional[List[Text]] = None,
    add_sub_issue: Optional[List[Text]] = None,
    remove_sub_issue: Optional[List[Text]] = None,
    stdin: Optional[Union[str, bytes]] = None,
) -> IssueEdited:
    return _runtime.call(
        "issue edit",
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
            _runtime.value("--add-blocker", add_blocker),
            _runtime.value("--remove-blocker", remove_blocker),
            _runtime.value("--add-sub-issue", add_sub_issue),
            _runtime.value("--remove-sub-issue", remove_sub_issue),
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
        "issue ls",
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
    space: Optional[Text] = None,
    repo: Optional[Text] = None,
    title: Text,
    body: Optional[Text] = None,
    body_file: Optional[PathArg] = None,
    attach: Optional[List[Text]] = None,
    label: Optional[List[Text]] = None,
    assignee: Optional[List[Text]] = None,
    milestone: Optional[Text] = None,
    link: bool = False,
    blocker: Optional[List[Text]] = None,
    stdin: Optional[Union[str, bytes]] = None,
) -> ItemOpened:
    return _runtime.call(
        "issue open",
        [
            _runtime.value("--space", space),
            _runtime.value("--repo", repo),
            _runtime.value("--title", title),
            _runtime.value("--body", body),
            _runtime.value("--body-file", body_file),
            _runtime.value("--attach", attach),
            _runtime.value("--label", label),
            _runtime.value("--assignee", assignee),
            _runtime.value("--milestone", milestone),
            _runtime.switch("--link", link),
            _runtime.value("--blocker", blocker),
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
        "issue react",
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
        "issue reopen",
        [_runtime.value("--space", space), _runtime.value("--repo", repo)],
        [item],
        stdin=stdin,
    )
