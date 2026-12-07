-- The last ID each record kind gave, which the kinds that replace a
-- table's AUTOINCREMENT number their records from, starts without
-- records: a migration that moves such a table appends its own.
SELECT 1;
