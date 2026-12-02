-- Rows as v0.21.0, the floor, wrote them: the job's fields in columns.
INSERT INTO hub_members(id,kind,name,public_key,joined_at) VALUES ('laptop','machine','laptop','key-laptop',1);
INSERT INTO hub_ci_job_reruns(run_url,job_id,member_id,job_name,cut_off_by,stopped_at) VALUES ('https://forge.example/team/repo/actions/runs/7',12,'laptop','rust','the machine going to sleep',1700000000);
