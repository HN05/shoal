-- What the hub keeps of a cut-off job beside its run, its ID and its
-- machine moves into the row's record.
CREATE TABLE hub_ci_job_reruns_record (
    run_url TEXT NOT NULL,
    job_id INTEGER NOT NULL,
    member_id TEXT NOT NULL REFERENCES hub_members(id),
    record TEXT NOT NULL CHECK (json_valid(record)),
    PRIMARY KEY(run_url, job_id)
);
INSERT INTO hub_ci_job_reruns_record(run_url, job_id, member_id, record)
    SELECT run_url, job_id, member_id,
        json_object('name', job_name, 'cut_off_by', cut_off_by, 'stopped_at', stopped_at)
    FROM hub_ci_job_reruns;
DROP TABLE hub_ci_job_reruns;
ALTER TABLE hub_ci_job_reruns_record RENAME TO hub_ci_job_reruns;
