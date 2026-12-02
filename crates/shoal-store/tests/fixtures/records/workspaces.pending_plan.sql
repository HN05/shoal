-- Rows as v0.21.0, the floor, wrote them: each plan's source holds its kind and the
-- checkpoint it names, which columns held until they moved back.
INSERT INTO repositories(id,path,source,last_used)
    VALUES ('repo','/repo','/repo',1);
INSERT INTO spaces(id,kind,repository_id,name,number)
    VALUES ('work-0','workspace','repo','work-0',1);
INSERT INTO workspaces(id,path,branch,state,pending_plan)
    VALUES ('work-0','/work/0','topic-0','preparing','{"git_profile":"work","mode":"worker","source":{"kind":"new","base":"main","files":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"}}');
INSERT INTO spaces(id,kind,repository_id,name,number)
    VALUES ('work-1','workspace','repo','work-1',2);
INSERT INTO workspaces(id,path,branch,state,pending_plan)
    VALUES ('work-1','/work/1','topic-1','preparing','{"source":{"kind":"existing","base":"main","branch":{"name":"topic","remote":"origin"}}}');
INSERT INTO spaces(id,kind,repository_id,name,number)
    VALUES ('work-2','workspace','repo','work-2',3);
INSERT INTO workspaces(id,path,branch,state,pending_plan)
    VALUES ('work-2','/work/2','topic-2','preparing','{"source":{"kind":"existing","branch":{"name":"topic","remote":null}}}');
INSERT INTO spaces(id,kind,repository_id,name,number)
    VALUES ('work-3','workspace','repo','work-3',4);
INSERT INTO workspaces(id,path,branch,state,pending_plan)
    VALUES ('work-3','/work/3','topic-3','preparing','{"source":{"kind":"commit","head":"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"}}');
INSERT INTO spaces(id,kind,repository_id,name,number)
    VALUES ('work-4','workspace','repo','work-4',5);
INSERT INTO workspaces(id,path,branch,state,pending_plan)
    VALUES ('work-4','/work/4','topic-4','preparing','{"git_profile":"work","source":{"kind":"copy","workspace":"source","checkpoint":3}}');
INSERT INTO spaces(id,kind,repository_id,name,number)
    VALUES ('work-5','workspace','repo','work-5',6);
INSERT INTO workspaces(id,path,branch,state,pending_plan)
    VALUES ('work-5','/work/5','topic-5','preparing','{"mode":"chat","source":{"kind":"restore","checkpoint":2}}');
INSERT INTO spaces(id,kind,repository_id,name,number)
    VALUES ('work-6','workspace','repo','work-6',7);
INSERT INTO workspaces(id,path,branch,state,pending_plan)
    VALUES ('work-6','/work/6','topic-6','preparing','{"source":{"kind":"outside","path":"/elsewhere/topic"}}');
