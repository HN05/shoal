-- Each repository removal becomes an operation of the repositories'
-- operations table: one that began deleting files stands there, and any
-- other removes the repository's spaces. A contribution's removal counts as
-- cleanup's, which checks the checkout for work again when it resumes,
-- since the old rows did not say who started it.
WITH removals AS (
    SELECT repository_removals.rowid AS position,
        repository_id,
        deleting_files,
        repositories.contribution AS contribution,
        CASE
            WHEN directory_id IS NULL
                THEN json_object('workspace_paths', json(workspace_paths))
            ELSE json_object('directory_id', directory_id,
                'workspace_paths', json(workspace_paths))
        END AS record
    FROM repository_removals
    JOIN repositories ON repositories.id = repository_removals.repository_id
)
INSERT INTO repository_operations(subject, kind, state, record)
    SELECT repository_id,
        'removal',
        CASE deleting_files WHEN 1 THEN 'deleting_files' ELSE 'removing_spaces' END,
        CASE contribution
            WHEN 1 THEN json_set(record, '$.unattended', json('true'))
            ELSE record
        END
    FROM removals
    ORDER BY position;

DROP TABLE repository_removals;
