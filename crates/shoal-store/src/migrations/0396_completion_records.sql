-- A completion's cause and cleanup error move into its record. Its one
-- writer journals the completion, so the triggers that read them go.
DROP TRIGGER space_completed;

DROP TRIGGER space_completed_again;

UPDATE space_completion
    SET record=json_patch(record, json_object('cause', cause, 'error', error));

ALTER TABLE space_completion DROP COLUMN cause;

ALTER TABLE space_completion DROP COLUMN error;
