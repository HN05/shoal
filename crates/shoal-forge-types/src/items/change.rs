use shoal_states::states;

states!(
    ItemChange {
        Open => "open",
        Edit => "edit",
        Comment => "comment",
        EditComment => "edit_comment",
        Close => "close",
        Reopen => "reopen",
        Merge => "merge",
        AutoMerge => "auto_merge",
        CancelAutoMerge => "cancel_auto_merge",
        Update => "update",
        Reply => "reply",
        Resolve => "resolve",
        Unresolve => "unresolve",
        Review => "review",
        Approve => "approve",
        RequestChanges => "request_changes",
        React => "react",
        Unreact => "unreact",
        Rerun => "rerun",
        Cancel => "cancel",
    }
);

impl ItemChange {
    pub fn verb(self) -> String {
        self.as_str().replace('_', " ")
    }
}

#[cfg(test)]
mod tests;
