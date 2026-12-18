# Generated from crates/shoal-rpc/openrpc.json by `shoal run generate`.
"""The events the notifications report."""
import enum


class Event(str, enum.Enum):
    """What a notification reports, such as a space's record that changed."""
    ALERT_CHANGED = "alert.changed"
    ALERT_REMOVED = "alert.removed"
    APPROVAL_CHANGED = "approval.changed"
    APPROVAL_REMOVED = "approval.removed"
    ENDED = "ended"
    LINK_CHANGED = "link.changed"
    LINK_REMOVED = "link.removed"
    LOG_ENTRY_CHANGED = "log_entry.changed"
    LOG_ENTRY_REMOVED = "log_entry.removed"
    OPEN_ITEM_CHANGED = "open_item.changed"
    OPEN_ITEM_REMOVED = "open_item.removed"
    OPEN_ITEMS_CHANGED = "open_items.changed"
    OPEN_ITEMS_REMOVED = "open_items.removed"
    REPOSITORY_CHANGED = "repository.changed"
    REPOSITORY_REMOVED = "repository.removed"
    SESSIONS_CHANGED = "sessions.changed"
    SESSIONS_REMOVED = "sessions.removed"
    SNAPSHOT = "snapshot"
    SPACE_CHANGED = "space.changed"
    SPACE_REMOVED = "space.removed"
    THREAD_CHANGED = "thread.changed"
    THREAD_REMOVED = "thread.removed"
