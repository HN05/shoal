-- The hub holds back each number nothing holds any longer until its quiet
-- period ends. It no longer knows which numbers below its old sequence's
-- next one alerts hold, so each starts a quiet period now; a machine's
-- report takes back those its unread alerts hold.
CREATE TABLE hub_freed_alert_numbers (
    number INTEGER PRIMARY KEY,
    freed_at INTEGER NOT NULL
);
WITH RECURSIVE given(number) AS (
    SELECT 1 WHERE EXISTS (SELECT 1 FROM hub_alert_sequence WHERE next > 1)
    UNION ALL SELECT number+1 FROM given
        WHERE number+1 < (SELECT next FROM hub_alert_sequence))
INSERT INTO hub_freed_alert_numbers(number, freed_at)
    SELECT number, CAST(strftime('%s','now') AS INTEGER) FROM given
        WHERE number NOT IN (SELECT number FROM hub_alert_numbers);
DROP TABLE hub_alert_sequence;

-- A machine now takes each spare once and drops it, where it kept the
-- spares it took and passed over each at or below the highest it took.
DELETE FROM hub_alert_numbering_spares
    WHERE number <= (SELECT taken FROM hub_alert_numbering);
