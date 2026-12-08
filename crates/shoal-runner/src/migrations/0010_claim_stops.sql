-- A claim keeps what Shoal stopped its job's run for, in place of whether
-- something cut the run short. Shoal kept no cause before, so a run cut
-- short stopped for another reason than protection, as far as it knows.
UPDATE ci_job_claims
    SET record = json_set(record, '$.stop', iif(json_extract(record, '$.stop'), 'other', NULL));
