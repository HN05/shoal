-- A read of one class's change log entries after a cursor, without a
-- space, reads this index instead of every class's rows.
CREATE INDEX log_by_class ON log(class, sequence);
