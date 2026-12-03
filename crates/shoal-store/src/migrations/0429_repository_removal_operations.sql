-- Each repository removal becomes an operation of the repositories'
-- operations table: one that began deleting files stands there, and any
-- other removes the repository's spaces.
INSERT INTO repository_operations(subject, kind, state, record)
    SELECT repository_id,
        'removal',
        CASE deleting_files WHEN 1 THEN 'deleting_files' ELSE 'removing_spaces' END,
        CASE
            WHEN directory_id IS NULL
                THEN json_object('workspace_paths', json(workspace_paths))
            ELSE json_object('directory_id', directory_id,
                'workspace_paths', json(workspace_paths))
        END
    FROM repository_removals
    ORDER BY rowid;

DROP TABLE repository_removals;
