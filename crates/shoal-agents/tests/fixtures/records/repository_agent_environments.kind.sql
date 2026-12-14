-- Rows as v0.27.4, the floor, wrote them.
BEGIN;
PRAGMA defer_foreign_keys=ON;
INSERT INTO repository_agent_environments(repository_id,environment) VALUES ('repo','{"CLAUDE_CONFIG_DIR":"/home/user/.claude-work"}');
COMMIT;
