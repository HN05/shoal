-- Rows as core migration 416, which created the table, wrote them.
INSERT INTO spaces(id,record) VALUES ('work','{"name":"work","created_at":0}');
INSERT INTO agent_queue(id,kind,state) VALUES ('entry-0','launch','queued');
INSERT INTO queue_entries(entry_id,record)
    VALUES ('entry-0','{"entry":{"agent":"claude","created_at":1795721037,"name":"fix-login"},"env":{},"kind":"launch","plan":{"launch":{"args":["--fast"],"env":{"TERM":"xterm"},"fork":"parent-session","here":true,"issue":"https://forge.example/team/repo/issues/7","model":{"effort":"high","model":"opus"},"now":true,"prompt":"Fix the login","replace":true,"run":"https://forge.example/team/repo/actions/runs/3"},"pr":"12"}}');
INSERT INTO agent_queue(id,kind,state) VALUES ('entry-1','launch','queued');
INSERT INTO queue_entries(entry_id,record)
    VALUES ('entry-1','{"entry":{"agent":"claude","created_at":1795721037,"name":"fix-login"},"env":{},"kind":"launch","plan":{"launch":{"model":{"model":"sonnet"}}}}');
INSERT INTO agent_queue(id,kind,state) VALUES ('entry-2','launch','queued');
INSERT INTO queue_entries(entry_id,record)
    VALUES ('entry-2','{"entry":{"agent":"claude","created_at":1795721037,"name":"fix-login"},"env":{},"kind":"launch","plan":{"launch":{"model":{"effort":"low"}}}}');
INSERT INTO agent_queue(id,kind,state) VALUES ('entry-3','launch','queued');
INSERT INTO queue_entries(entry_id,record)
    VALUES ('entry-3','{"entry":{"agent":"claude","created_at":1795721037,"name":"fix-login"},"env":{},"kind":"launch","plan":{"launch":{}}}');
INSERT INTO agent_queue(id,kind,state) VALUES ('entry-4','launch','queued');
INSERT INTO queue_entries(entry_id,record)
    VALUES ('entry-4','{"entry":{"agent":"claude","base_branch":"main","created_at":1795721037,"issue_title":"Fix the login","mode":"worker","name":"fix-login","seen_at":1795721040,"starts_at_once":true,"stop_reason":"memory is low","wakes_when":"memory is free"},"env":{"TERM":"xterm"},"issue_labels":["bug"],"kind":"launch","narrowing":{"merge":"direct"},"plan":{"launch":{"args":["--fast"],"env":{"TERM":"xterm"},"fork":"parent-session","here":true,"issue":"https://forge.example/team/repo/issues/7","model":{"effort":"high","model":"opus"},"now":true,"prompt":"Fix the login","replace":true,"run":"https://forge.example/team/repo/actions/runs/3"},"pr":"12"},"priority":75,"source":{"kind":"trigger","name":"nightly"}}');
INSERT INTO agent_queue(id,kind,state) VALUES ('entry-5','launch','queued');
INSERT INTO queue_entries(entry_id,record)
    VALUES ('entry-5','{"entry":{"agent":"claude","created_at":1795721037,"name":"fix-login"},"env":{},"kind":"launch","plan":{"launch":{"args":["--fast"],"env":{"TERM":"xterm"},"fork":"parent-session","here":true,"issue":"https://forge.example/team/repo/issues/7","model":{"effort":"high","model":"opus"},"now":true,"prompt":"Fix the login","replace":true,"run":"https://forge.example/team/repo/actions/runs/3"},"pr":"12"},"source":{"kind":"manual"}}');
INSERT INTO agent_queue(id,kind,state,space_id,execution_id)
    VALUES ('entry-6','restore','queued','work','run-6');
INSERT INTO queue_entries(entry_id,record)
    VALUES ('entry-6','{"automatic":true,"entry":{"agent":"claude","base_branch":"main","created_at":1795721037,"issue_title":"Fix the login","mode":"worker","name":"fix-login","seen_at":1795721040,"starts_at_once":true,"stop_reason":"memory is low","wakes_when":"memory is free"},"env":{"TERM":"xterm"},"kind":"restore"}');
INSERT INTO agent_queue(id,kind,state,space_id,execution_id)
    VALUES ('entry-7','restore','queued','work','run-7');
INSERT INTO queue_entries(entry_id,record)
    VALUES ('entry-7','{"entry":{"agent":"claude","created_at":1795721037,"name":"fix-login"},"kind":"restore"}');
INSERT INTO agent_queue(id,kind,state,job,handle)
    VALUES ('entry-8','job','queued','{"default_branch":true,"job":{"id":7,"labels":["shoal"],"name":"rust","run":3},"run":{"commit":"abc","reference":"refs/pull/12/head","trigger":{"pull":{"number":12}},"url":"https://forge.example/team/repo/actions/runs/3","workflow":"ci.yml"},"space_ids":["work"]}','attempt-8');
INSERT INTO queue_entries(entry_id,record)
    VALUES ('entry-8','{"entry":{"agent":"claude","created_at":1795721037,"name":"fix-login"},"kind":"job"}');
