-- Rows as v0.26.1, the floor, wrote them.
BEGIN;
INSERT INTO hub_members(id,kind,public_key,number,battery,availability,record) VALUES ('laptop','machine','AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQE',1,NULL,'auto','{"name":"laptop","joined_at":1}');
INSERT INTO hub_ci_job_reruns(run_url,job_id,member_id,record) VALUES ('https://forge.example/team/repo/actions/runs/7',12,'laptop','{"name":"rust","cut_off_by":"the machine going to sleep","stopped_at":1700000000}');
COMMIT;
