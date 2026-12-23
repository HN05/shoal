-- Every restore starts past the builds that wait for memory, so a queued one
-- no longer records that the user asked for it. The record edit drops the
-- field.
SELECT 1;
