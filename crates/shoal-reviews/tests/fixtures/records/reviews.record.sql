-- Rows as v0.26.1, the floor, wrote them.
BEGIN;
INSERT INTO repositories(id,path,name,contribution,record) VALUES ('repo','/repo',NULL,0,'{"source":"/repo","last_used":1,"workspaces_dir":"/","shared_url":null}');
INSERT INTO workspaces(id,path,branch,state,base_commit,base_ref,git_dir,setup_finished,base_workspace_id,start_commit,made_for,setup_skipped,pending_plan,builds_on,record) VALUES ('work','/work','work','ready','abc',NULL,'/admin',0,NULL,NULL,NULL,0,NULL,NULL,'{}');
INSERT INTO spaces(id,repository_id,number,narrowing,within_id,root_dir,disposable,record,task) VALUES ('work','repo',1,NULL,NULL,NULL,0,'{"name":"work","created_at":0}',NULL);
INSERT INTO space_parents(space_id,parent_id) VALUES ('work','00000000-0000-0000-0000-000000000000');
INSERT INTO reviews(id,workspace_id,target,opener,opener_id,agent,model,state,failure,verdict,posted,record) VALUES (1,'work','{"kind":"workspace"}','shoal',NULL,'claude',NULL,'finished',NULL,NULL,NULL,'{"created_at":1}');
INSERT INTO reviews(id,workspace_id,target,opener,opener_id,agent,model,state,failure,verdict,posted,record) VALUES (2,'work','{"kind":"workspace"}','shoal',NULL,'claude',NULL,'finished',NULL,NULL,NULL,'{"created_at":1,"reviewer":"claude","head":"a1b2c3d","base":"f0e1d2c","started_at":2,"ended_at":3,"summary":"Two findings","session":"session-1"}');
INSERT INTO reviews(id,workspace_id,target,opener,opener_id,agent,model,state,failure,verdict,posted,record) VALUES (3,'work','{"kind":"workspace"}','shoal',NULL,'claude',NULL,'cancelled',NULL,NULL,NULL,'{"created_at":1,"ended_at":3,"cancelled_by":"work"}');
INSERT INTO reviews(id,workspace_id,target,opener,opener_id,agent,model,state,failure,verdict,posted,record) VALUES (4,'work','{"kind":"workspace"}','shoal',NULL,'claude',NULL,'queued',NULL,NULL,NULL,'{"created_at":1,"waits_for_recovery":true}');
COMMIT;
-- At reviews migration 6, which took reviewers' reviews and dropped the
-- one-shot reviewer's:
INSERT INTO reviews(workspace_id,target,opener,opener_id,agent,state,record)
    VALUES ('work','{"kind":"workspace"}','reviewer','reviewer','claude','pending',
        '{"created_at":1}');
INSERT INTO reviews(workspace_id,target,opener,opener_id,agent,state,record)
    VALUES ('work','{"kind":"workspace"}','reviewer','reviewer','claude','finished',
        '{"created_at":1,"head":"a1b2c3d","base":"f0e1d2c","ended_at":3,"summary":"Two findings"}');
INSERT INTO reviews(workspace_id,target,opener,opener_id,state,record)
    VALUES ('work','{"kind":"workspace"}','space','parent','cancelled',
        '{"created_at":1,"cancelled_by":"work","ended_at":3}');
INSERT INTO reviews(workspace_id,target,opener,opener_id,agent,state,record)
    VALUES ('work','{"kind":"workspace"}','reviewer','waking','claude','pending',
        '{"created_at":1,"untold":true}');
-- At reviews migration 7, after which the user vouches for a reviewer's
-- review over the influences on its reviewer:
INSERT INTO reviews(workspace_id,target,opener,opener_id,agent,state,record)
    VALUES ('work','{"kind":"workspace"}','reviewer','reviewer','claude','finished',
        '{"created_at":1,"head":"a1b2c3d","base":"f0e1d2c","ended_at":3,"vouched":2}');
-- At reviews migration 8, after which a reviewer reviews a series commit by
-- commit:
INSERT INTO reviews(workspace_id,target,opener,opener_id,agent,state,record)
    VALUES ('work','{"kind":"workspace"}','reviewer','series','claude','pending',
        '{"created_at":1,"head":"a1b2c3d","base":"f0e1d2c","part":{"series":"c3d4e5f","base":"b0b1b2b","lead":4,"position":2,"count":3,"subject":"Read the series","patch_id":"9f8e7d"}}');
