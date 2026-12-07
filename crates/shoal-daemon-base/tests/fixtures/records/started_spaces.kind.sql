-- At daemon-base migration 4, which makes the table:
BEGIN;
INSERT INTO started_spaces(space_id) VALUES ('0b6f7a52-2c41-4f0e-9a43-7d1c5e2b8f10');
COMMIT;
