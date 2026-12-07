-- Rows as v0.26.1, the floor, wrote them.
INSERT INTO repositories(id,path,name,contribution,record) VALUES ('repo','/repo',NULL,0,'{"source":"/repo","last_used":1,"workspaces_dir":null,"shared_url":null}');
-- At hub migration 24, which makes the table:
INSERT INTO hub_pool_claims(space_id,step) VALUES ('space-1','claimed');
INSERT INTO hub_pool_claims(space_id,step) VALUES ('space-2','recorded');
-- At hub migration 30, which allows a queued job's claim:
INSERT INTO hub_pool_claims(space_id,step) VALUES ('space-3','queued');
-- At hub migration 31, which allows a bid and its repository:
INSERT INTO hub_pool_claims(space_id,step,repository_id) VALUES ('space-0','bidding','repo');
