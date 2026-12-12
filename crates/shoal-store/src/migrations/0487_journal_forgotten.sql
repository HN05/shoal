-- The last journal entry retention removed joins the log's other classes'
-- in log_forgotten.
INSERT INTO log_forgotten(class,through)
    SELECT 'journal',id FROM journal_pruned WHERE id>0;
DROP TABLE journal_pruned;
