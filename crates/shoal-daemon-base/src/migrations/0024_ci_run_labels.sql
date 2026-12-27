-- A CI job's runs are kept apart by the labels it asked its runner for. The
-- runs kept before may mix several sets of labels, so the record edit
-- discards them, and each set starts without runs.
SELECT 1;
