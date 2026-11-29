-- A command's runs keep its family, the JSON array of its program and the
-- words before its first option, which the estimate of a command without
-- runs of its own reads. Other runs have none. The migration fills it for
-- the commands' runs kept before.
ALTER TABLE run_usage ADD COLUMN family TEXT;
CREATE INDEX run_usage_families ON run_usage(repository_id, family, ended_at);
