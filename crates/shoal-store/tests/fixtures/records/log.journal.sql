-- Rows as v0.21.0, the floor, wrote them:
-- agent events without their mode, which the executions give, a chat's
-- creation with its agent, and empty file and thread fields as null.
INSERT INTO executions(id,space_id,state,mode) VALUES ('run-1','work','ended','worker');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"base_ref":"refs/heads/main","base_workspace":{"branch":"main","id":"base","name":"base"},"branch":"fix","cause":"manual","error":null,"kind":"created","name":"fix","parent":{"branch":"child","id":"child","kind":"workspace","name":"child"},"path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('chat','{"cause":null,"error":"it failed","kind":"created","name":"talk","repository_id":null,"space_id":"chat","space_kind":"chat","agent":"claude"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"base_workspace":{"branch":"main","id":"base","name":"base"},"branch":"fix","cause":"manual","error":null,"kind":"base_changed","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"branch":"fix","cause":"manual","error":null,"kind":"parent_changed","name":"fix","parent":{"id":"chat","kind":"chat","name":"talk"},"path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('chat','{"cause":null,"error":"it failed","kind":"review_ready","name":"talk","repository_id":null,"review":{"kind":"pr","url":"https://forge.example/team/repo/pulls/12"},"space_id":"chat","space_kind":"chat"}');
INSERT INTO space_events(space_id,record)
    VALUES ('chat','{"cause":null,"error":"it failed","kind":"review_cleared","name":"talk","repository_id":null,"review":{"kind":"issue","url":null},"space_id":"chat","space_kind":"chat"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"branch":"fix","cause":"manual","error":null,"handoff":{"from":{"agent":"claude","integration":"claude","session":"s1"},"to":{"agent":"codex","integration":"codex"}},"kind":"converted","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"branch":"fix","cause":"manual","error":null,"kind":"converted","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"branch":"fix","cause":"manual","child":{"branch":"child","id":"child","kind":"workspace","name":"child"},"error":null,"kind":"child_created","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"branch":"fix","cause":"manual","child":{"id":"other","kind":"workspace","name":"other"},"error":null,"kind":"child_removed","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"absorb":{"space":{"id":"chat","kind":"chat","name":"talk"}},"branch":"fix","cause":"manual","error":null,"kind":"absorbed","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"absorb":{"carried":["notes.md"],"children":[{"id":"chat","kind":"chat","name":"talk"}],"files":["report.md"],"links":["https://forge.example/team/repo/issues/3"],"method":"squash","space":{"branch":"child","id":"child","kind":"workspace","name":"child"},"threads":[{"item":2,"number":"4.2","space_number":4}]},"branch":"fix","cause":"manual","error":null,"kind":"absorbed_space","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"branch":"fix","cause":"manual","error":null,"job":{"name":"rust","omitted":2,"reason":"cancelled","run":"https://forge.example/team/repo/actions/runs/3","stopped":[{"command":"cargo test","pid":42}]},"kind":"job_ended","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"branch":"fix","cause":"manual","error":null,"job":{"name":"docs","reason":"oom","run":"https://forge.example/team/repo/actions/runs/4","stopped":[]},"kind":"job_ended","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"branch":"fix","cause":"manual","command":{"command":{"named":"test"},"duration_ms":1200,"estimate":{"memory":4000,"source":"own"},"oom_killed":true,"peak":4096,"whole":true},"error":null,"kind":"command_ran","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"branch":"fix","cause":"manual","command":{"command":{"argv":["cargo","build"]},"duration_ms":900,"peak":2048,"whole":false},"error":null,"kind":"command_ran","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"branch":"fix","cause":"manual","error":null,"kind":"no_merge_runs","merge":{"commit":"abc","pr":"https://forge.example/team/repo/pulls/12"},"name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"branch":"fix","cause":"manual","error":null,"kind":"no_merge_runs","merge":{"commit":"def"},"name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"branch":"fix","cancel":{"commit":"abc","pr":"https://forge.example/team/repo/pulls/12","runs":["https://forge.example/team/repo/actions/runs/3"]},"cause":"manual","error":null,"kind":"ci_cancelled","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"branch":"fix","cause":"manual","error":null,"kind":"progress_changed","name":"fix","path":"/work/fix","progress":{"blockers":[{"kind":"issue","lookup_failed":"timed out","name":"#3","reason":"needs a fix","target":"https://forge.example/team/repo/issues/3"}],"current":1,"status":"Reproduced","steps":[{"done":true,"name":"Reproduce"},{"blockers":[{"kind":"space","name":"child","reason":"waits for it","target":"child"}],"done":false,"name":"Fix"}],"updated_at":1795912801},"repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('chat','{"cause":null,"error":"it failed","kind":"progress_changed","name":"talk","progress":{"current":null,"status":null,"steps":[],"updated_at":1795912801},"repository_id":null,"space_id":"chat","space_kind":"chat"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"alert":{"alerts":[3],"message":"done"},"branch":"fix","cause":"manual","error":null,"kind":"alert_sent","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('chat','{"alert":{"message":"hello"},"cause":null,"error":"it failed","kind":"alert_sent","name":"talk","repository_id":null,"space_id":"chat","space_kind":"chat"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"agent_state":{"state":null},"branch":"fix","cause":"manual","error":null,"kind":"agent_state","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"branch":"fix","cause":"manual","demo":{"name":"web","preset":"web","udid":null},"error":null,"kind":"demo_started","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"branch":"fix","cause":"manual","demo":{"name":"tui","preset":null,"udid":"D1"},"error":null,"kind":"demo_stopped","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"branch":"fix","cause":"manual","error":null,"kind":"simulator_acquired","name":"fix","path":"/work/fix","repository_id":"repo","simulator":{"device":"iPhone 17","name":"shoal-1","runtime":"iOS 26","udid":"D1"},"space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"branch":"fix","cause":"manual","error":null,"kind":"simulator_released","name":"fix","path":"/work/fix","repository_id":"repo","simulator":{"device":"iPhone 17","name":"shoal-1","runtime":"iOS 26","udid":null},"space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"agent":{"execution_id":"run-1","exit_code":null,"name":"claude","source":{"kind":"trigger","name":"nightly"}},"branch":"fix","cause":"manual","error":null,"kind":"agent_started","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('chat','{"agent":{"execution_id":null,"exit_code":1,"name":"codex","oom_kills":2},"cause":null,"error":"it failed","kind":"agent_exited","name":"talk","repository_id":null,"space_id":"chat","space_kind":"chat"}');
INSERT INTO space_events(space_id,record)
    VALUES ('chat','{"agent":{"execution_id":"run-3","exit_code":1,"mode":"worker","name":"claude"},"cause":null,"error":"it failed","kind":"restore_failed","name":"talk","repository_id":null,"space_id":"chat","space_kind":"chat"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"agent":{"execution_id":"run-2","exit_code":null,"name":"claude","source":{"kind":"manual"}},"branch":"fix","cause":"manual","error":null,"kind":"agent_started","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"branch":"fix","cause":"manual","error":null,"kind":"thread_opened","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace","thread":{"item":1,"name":"Question","number":"4.1","outcome":"answered","sender":"fix","space_number":4,"text":"Why?","to":"user"}}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"branch":"fix","cause":"manual","error":null,"kind":"thread_posted","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace","thread":{"item":1,"name":"Question","number":"4.1","space_number":4,"to":null}}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"branch":"fix","cause":"manual","error":null,"kind":"thread_forwarded","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace","thread":{"item":1,"name":"Question","number":"4.1","space_number":4}}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"branch":"fix","cause":"manual","error":null,"gate":{"agent":"claude","item":3,"number":"4.3","reason":"safe","rule":"pushes","session":"s1","space_number":4,"subject":"push","verdict":"allow"},"kind":"gate_decided","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"branch":"fix","cause":"manual","error":null,"gate":{"item":4,"number":"4.4","reason":"unsafe","space_number":4,"subject":"merge","verdict":"deny"},"kind":"gate_decided","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"blocker":{"cleared":"passed","kind":"ci_run","lookup_failed":"timed out","name":"run","reason":"CI is down","step":"Fix","target":"https://forge.example/team/repo/actions/runs/3"},"branch":"fix","cause":"manual","error":null,"kind":"blocker_added","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"blocker":{"kind":"pr","name":"#12","reason":"waits","target":"https://forge.example/team/repo/pulls/12"},"branch":"fix","cause":"manual","error":null,"kind":"blocker_removed","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"blocker":{"kind":"issue","name":"#9","reason":"waits","recorded":{"dependency":{"issue":"https://forge.example/team/repo/issues/3","state":"written"}},"target":"https://forge.example/team/repo/issues/9"},"branch":"fix","cause":"manual","error":null,"kind":"blocker_removed","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"branch":"fix","cause":"manual","error":null,"kind":"progress_changed","name":"fix","path":"/work/fix","progress":{"blockers":[{"kind":"issue","name":"#3","reason":"needs a fix","recorded":{"shoal_only":{"reason":{"refused":"forge"}}},"target":"https://forge.example/team/repo/issues/9"}],"current":null,"status":null,"steps":[],"updated_at":1795912802},"repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"branch":"fix","cause":"manual","error":null,"kind":"ready","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"branch":"fix","cause":"manual","error":null,"kind":"setup_failed","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"branch":"fix","cause":"manual","error":null,"kind":"completed","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"branch":"fix","cause":"manual","error":null,"kind":"undone","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"branch":"fix","cause":"manual","error":null,"kind":"removal_started","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"branch":"fix","cause":"manual","error":null,"kind":"removed","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('chat','{"cause":null,"error":"it failed","kind":"removed","name":"talk","repository_id":null,"space_id":"chat","space_kind":"chat"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"branch":"fix","cause":"manual","child":{"id":"chat","kind":"chat","name":"talk"},"error":null,"kind":"child_removed","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"branch":"fix","cause":"manual","error":null,"kind":"retained","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"branch":"fix","cause":"manual","error":null,"kind":"branch_changed","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"branch":"fix","cause":"manual","error":null,"kind":"renamed","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"branch":"fix","cause":"manual","error":null,"kind":"restored","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"branch":"fix","cause":"idle","error":null,"kind":"retained","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"branch":"fix","cause":"issue","error":null,"kind":"retained","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"branch":"fix","cause":"pr","error":null,"kind":"retained","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"branch":"fix","cause":"completion","error":null,"kind":"retained","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"branch":"fix","cause":"missing_directory","error":null,"kind":"retained","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"branch":"fix","cause":"disk_space","error":null,"kind":"retained","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"branch":"fix","cause":"merged","error":null,"kind":"retained","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"branch":"fix","cause":"removed","error":null,"kind":"retained","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"branch":"fix","cause":"parent","error":null,"kind":"retained","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"branch":"fix","cause":"repository","error":null,"kind":"retained","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"branch":"fix","cause":"parent_completion","error":null,"kind":"retained","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"branch":"fix","cause":"start_failed","error":null,"kind":"retained","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"branch":"fix","cause":"blocker","error":null,"kind":"retained","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"branch":"fix","cause":"absorbed","error":null,"kind":"retained","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"branch":"fix","cause":"manual","error":null,"kind":"linked","link":{"kind":"issue","relation":"assigned","url":"#3"},"name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"branch":"fix","cause":"manual","error":null,"kind":"linked","link":{"kind":"pr","relation":"opened","url":"#12"},"name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"branch":"fix","cause":"manual","error":null,"kind":"unlinked","link":{"kind":"ci","relation":"related","url":"run 3"},"name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"agent_state":{"state":"working"},"branch":"fix","cause":"manual","error":null,"kind":"agent_state","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"agent_state":{"state":"waiting"},"branch":"fix","cause":"manual","error":null,"kind":"agent_state","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"agent_state":{"state":"idle"},"branch":"fix","cause":"manual","error":null,"kind":"agent_state","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"branch":"fix","cause":"manual","error":null,"item":{"action":"open","kind":"pr","url":"https://forge.example/team/repo/pulls/12"},"kind":"item_changed","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"branch":"fix","cause":"manual","error":null,"item":{"action":"edit","kind":"pr","url":"https://forge.example/team/repo/pulls/12"},"kind":"item_changed","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"branch":"fix","cause":"manual","error":null,"item":{"action":"comment","kind":"pr","url":"https://forge.example/team/repo/pulls/12"},"kind":"item_changed","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"branch":"fix","cause":"manual","error":null,"item":{"action":"edit_comment","kind":"pr","url":"https://forge.example/team/repo/pulls/12"},"kind":"item_changed","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"branch":"fix","cause":"manual","error":null,"item":{"action":"close","kind":"pr","url":"https://forge.example/team/repo/pulls/12"},"kind":"item_changed","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"branch":"fix","cause":"manual","error":null,"item":{"action":"reopen","kind":"pr","url":"https://forge.example/team/repo/pulls/12"},"kind":"item_changed","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"branch":"fix","cause":"manual","error":null,"item":{"action":"merge","kind":"pr","url":"https://forge.example/team/repo/pulls/12"},"kind":"item_changed","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"branch":"fix","cause":"manual","error":null,"item":{"action":"auto_merge","kind":"pr","url":"https://forge.example/team/repo/pulls/12"},"kind":"item_changed","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"branch":"fix","cause":"manual","error":null,"item":{"action":"cancel_auto_merge","kind":"pr","url":"https://forge.example/team/repo/pulls/12"},"kind":"item_changed","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"branch":"fix","cause":"manual","error":null,"item":{"action":"update","kind":"pr","url":"https://forge.example/team/repo/pulls/12"},"kind":"item_changed","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"branch":"fix","cause":"manual","error":null,"item":{"action":"reply","kind":"pr","url":"https://forge.example/team/repo/pulls/12"},"kind":"item_changed","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"branch":"fix","cause":"manual","error":null,"item":{"action":"resolve","kind":"pr","url":"https://forge.example/team/repo/pulls/12"},"kind":"item_changed","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"branch":"fix","cause":"manual","error":null,"item":{"action":"unresolve","kind":"pr","url":"https://forge.example/team/repo/pulls/12"},"kind":"item_changed","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"branch":"fix","cause":"manual","error":null,"item":{"action":"review","kind":"pr","url":"https://forge.example/team/repo/pulls/12"},"kind":"item_changed","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"branch":"fix","cause":"manual","error":null,"item":{"action":"approve","kind":"pr","url":"https://forge.example/team/repo/pulls/12"},"kind":"item_changed","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"branch":"fix","cause":"manual","error":null,"item":{"action":"request_changes","kind":"pr","url":"https://forge.example/team/repo/pulls/12"},"kind":"item_changed","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"branch":"fix","cause":"manual","error":null,"item":{"action":"react","kind":"pr","url":"https://forge.example/team/repo/pulls/12"},"kind":"item_changed","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"branch":"fix","cause":"manual","error":null,"item":{"action":"unreact","kind":"pr","url":"https://forge.example/team/repo/pulls/12"},"kind":"item_changed","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"branch":"fix","cause":"manual","error":null,"item":{"action":"rerun","kind":"pr","url":"https://forge.example/team/repo/pulls/12"},"kind":"item_changed","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"branch":"fix","cause":"manual","error":null,"item":{"action":"cancel","kind":"pr","url":"https://forge.example/team/repo/pulls/12"},"kind":"item_changed","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"branch":"fix","cause":"manual","error":null,"item_activity":{"kind":"issue","update":{"kind":"comment","message":"it changed"},"url":"https://forge.example/team/repo/issues/3"},"kind":"item_activity","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"branch":"fix","cause":"manual","error":null,"item_activity":{"kind":"issue","update":{"kind":"ci_completed","message":"it changed"},"url":"https://forge.example/team/repo/issues/3"},"kind":"item_activity","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"branch":"fix","cause":"manual","error":null,"item_activity":{"kind":"issue","update":{"kind":"merge_conflict","message":"it changed"},"url":"https://forge.example/team/repo/issues/3"},"kind":"item_activity","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"branch":"fix","cause":"manual","error":null,"item_activity":{"kind":"issue","update":{"kind":"closed","message":"it changed"},"url":"https://forge.example/team/repo/issues/3"},"kind":"item_activity","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"branch":"fix","cause":"manual","error":null,"item_activity":{"kind":"issue","update":{"kind":"merged","message":"it changed"},"url":"https://forge.example/team/repo/issues/3"},"kind":"item_activity","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"branch":"fix","cause":"manual","error":null,"item_activity":{"kind":"issue","update":{"kind":"reopened","message":"it changed"},"url":"https://forge.example/team/repo/issues/3"},"kind":"item_activity","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"branch":"fix","cause":"manual","error":null,"item_activity":{"kind":"issue","update":{"kind":"edited","message":"it changed"},"url":"https://forge.example/team/repo/issues/3"},"kind":"item_activity","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"branch":"fix","cause":"manual","error":null,"item_activity":{"kind":"issue","update":{"kind":"lookup_failed","message":"it changed"},"url":"https://forge.example/team/repo/issues/3"},"kind":"item_activity","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"branch":"fix","cause":"manual","error":null,"item_activity":{"kind":"issue","update":{"kind":"base_merged","message":"it changed"},"url":"https://forge.example/team/repo/issues/3"},"kind":"item_activity","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"branch":"fix","cause":"manual","command":{"command":{"named":"lint"},"duration_ms":300,"estimate":{"memory":2000,"source":"family"},"peak":1024,"whole":true},"error":null,"kind":"command_ran","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"branch":"fix","cause":"manual","command":{"command":{"named":"lint"},"duration_ms":300,"estimate":{"memory":2000,"source":"repository"},"peak":1024,"whole":true},"error":null,"kind":"command_ran","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"branch":"fix","cause":"manual","demo":{"name":"demo","preset":"server","udid":null},"error":null,"kind":"demo_started","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"branch":"fix","cause":"manual","demo":{"name":"demo","preset":"simulator","udid":null},"error":null,"kind":"demo_started","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"agent":{"cause":{"kind":"idle_sleep"},"execution_id":"run-1","exit_code":null,"name":"claude"},"branch":"fix","cause":"manual","error":null,"kind":"agent_stopped","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"agent":{"cause":{"kind":"making_room"},"execution_id":"run-1","exit_code":null,"name":"claude"},"branch":"fix","cause":"manual","error":null,"kind":"agent_stopped","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"agent":{"cause":{"kind":"blocked"},"execution_id":"run-1","exit_code":null,"name":"claude"},"branch":"fix","cause":"manual","error":null,"kind":"agent_stopped","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"agent":{"cause":{"kind":"turn_retry"},"execution_id":"run-1","exit_code":null,"name":"claude"},"branch":"fix","cause":"manual","error":null,"kind":"agent_stopped","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"agent":{"cause":{"kind":"protection","reason":"critical memory pressure"},"execution_id":"run-1","exit_code":null,"name":"claude"},"branch":"fix","cause":"manual","error":null,"kind":"agent_stopped","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"agent":{"cause":{"kind":"restart"},"execution_id":"run-1","exit_code":null,"name":"claude"},"branch":"fix","cause":"manual","error":null,"kind":"agent_stopped","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"agent":{"cause":{"kind":"signal","reached":"wrapper","signal":"SIGHUP"},"execution_id":"run-1","exit_code":null,"name":"claude"},"branch":"fix","cause":"manual","error":null,"kind":"agent_stopped","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"agent":{"cause":{"kind":"signal","reached":"agent","signal":"SIGTERM"},"execution_id":"run-1","exit_code":null,"name":"claude"},"branch":"fix","cause":"manual","error":null,"kind":"agent_stopped","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"agent":{"cause":{"kind":"signal","reached":"agent","signal":"SIGKILL"},"execution_id":"run-1","exit_code":null,"name":"claude"},"branch":"fix","cause":"manual","error":null,"kind":"agent_stopped","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"agent":{"cause":{"kind":"oom_kill"},"execution_id":"run-1","exit_code":null,"name":"claude"},"branch":"fix","cause":"manual","error":null,"kind":"agent_stopped","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"agent":{"cause":{"kind":"machine_down"},"execution_id":"run-1","exit_code":null,"name":"claude"},"branch":"fix","cause":"manual","error":null,"kind":"agent_stopped","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"agent":{"cause":{"kind":"shutdown"},"execution_id":"run-1","exit_code":null,"name":"claude"},"branch":"fix","cause":"manual","error":null,"kind":"agent_stopped","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"agent":{"cause":{"kind":"user_stop"},"execution_id":"run-1","exit_code":null,"name":"claude"},"branch":"fix","cause":"manual","error":null,"kind":"agent_stopped","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"agent":{"cause":{"kind":"removal"},"execution_id":"run-1","exit_code":null,"name":"claude"},"branch":"fix","cause":"manual","error":null,"kind":"agent_stopped","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"agent":{"cause":{"kind":"requested","reason":"its space moves to another machine"},"execution_id":"run-1","exit_code":null,"name":"claude"},"branch":"fix","cause":"manual","error":null,"kind":"agent_stopped","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"branch":"fix","cause":"manual","error":null,"kind":"thread_resolved","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace","thread":{"item":1,"name":"Question","number":"4.1","outcome":"done","space_number":4}}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"branch":"fix","cause":"manual","error":null,"kind":"thread_resolved","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace","thread":{"item":1,"name":"Question","number":"4.1","outcome":"fixed","space_number":4}}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"branch":"fix","cause":"manual","error":null,"kind":"thread_resolved","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace","thread":{"item":1,"name":"Question","number":"4.1","outcome":"false-positive","space_number":4}}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"branch":"fix","cause":"manual","error":null,"kind":"thread_resolved","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace","thread":{"item":1,"name":"Question","number":"4.1","outcome":"wont-fix","space_number":4}}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"branch":"fix","cause":"manual","error":null,"kind":"thread_resolved","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace","thread":{"item":1,"name":"Question","number":"4.1","outcome":"deferred","space_number":4}}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"branch":"fix","cause":"manual","error":null,"kind":"thread_resolved","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace","thread":{"item":1,"name":"Question","number":"4.1","outcome":"duplicate","space_number":4}}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"branch":"fix","cause":"manual","error":null,"kind":"thread_resolved","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace","thread":{"item":1,"name":"Question","number":"4.1","outcome":"withdrawn","space_number":4}}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"branch":"fix","cause":"manual","error":null,"kind":"thread_resolved","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace","thread":{"item":1,"name":"Question","number":"4.1","outcome":"closed","space_number":4}}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"approval":{"item":5,"number":"4.5","space_number":4,"status":"pending","subject":"push","target":"fix"},"branch":"fix","cause":"manual","error":null,"kind":"approval_requested","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"approval":{"item":5,"number":"4.5","space_number":4,"status":"approved","subject":"push","target":"fix"},"branch":"fix","cause":"manual","error":null,"kind":"approval_decided","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"approval":{"item":5,"number":"4.5","space_number":4,"status":"denied","subject":"push","target":"fix"},"branch":"fix","cause":"manual","error":null,"kind":"approval_decided","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"approval":{"item":5,"number":"4.5","space_number":4,"status":"outdated","subject":"push","target":"fix"},"branch":"fix","cause":"manual","error":null,"kind":"approval_decided","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"approval":{"item":5,"number":"4.5","space_number":4,"status":"withdrawn","subject":"push","target":"fix"},"branch":"fix","cause":"manual","error":null,"kind":"approval_decided","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"branch":"fix","cause":"manual","error":null,"gate":{"item":6,"number":"4.6","reason":"unsure","space_number":4,"subject":"merge","verdict":"escalate"},"kind":"gate_decided","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"branch":"fix","cause":"manual","error":null,"gate":{"item":6,"number":"4.6","reason":"unsure","space_number":4,"subject":"merge","verdict":"failed"},"kind":"gate_decided","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"blocker":{"kind":"space","name":"it","reason":"waits","target":"it"},"branch":"fix","cause":"manual","error":null,"kind":"blocker_cleared","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"blocker":{"kind":"launch","name":"it","reason":"waits","target":"it"},"branch":"fix","cause":"manual","error":null,"kind":"blocker_cleared","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"blocker":{"kind":"setup","name":"it","reason":"waits","target":"it"},"branch":"fix","cause":"manual","error":null,"kind":"blocker_cleared","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"blocker":{"kind":"placement","name":"it","reason":"waits","target":"it"},"branch":"fix","cause":"manual","error":null,"kind":"blocker_cleared","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"absorb":{"method":"merge","space":{"id":"chat","kind":"chat","name":"talk"}},"branch":"fix","cause":"manual","error":null,"kind":"absorbed","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"absorb":{"method":"rebase","space":{"id":"chat","kind":"chat","name":"talk"}},"branch":"fix","cause":"manual","error":null,"kind":"absorbed","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"file":{"attached_by":{"agent":"claude","execution":"run-1","kind":"agent","session":"s1"},"bytes":120,"created_at":1795912801,"expires_at":1796912801,"id":1,"name":"session.jsonl","path":"/state/files/1","session":{"agent":"claude","file":"s1.jsonl","integration":"claude","session":"s1","transcript":true},"source":"handoff","space":{"id":"work","kind":"workspace","name":"fix"},"title":"The session"},"kind":"file_added","repository_id":"repo","space_id":"work"}');
INSERT INTO space_events(space_id,record)
    VALUES ('chat','{"file":{"attached_by":{"kind":"user"},"bytes":3,"created_at":1795912801,"id":2,"machine":"laptop","name":"notes.md","source":"message","space":{"id":"chat","kind":"chat","name":"talk"},"title":null,"session":null},"kind":"file_removed","repository_id":null,"space_id":"chat"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"file":{"attached_by":{"agent":"codex","execution":"run-2","kind":"agent"},"bytes":3,"created_at":1795912801,"id":3,"name":"out.txt","path":"/state/files/3","source":"result","space":{"id":"work","kind":"workspace","name":"fix"},"title":null,"session":null},"kind":"file_added","repository_id":"repo","space_id":"work"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"file":{"attached_by":{"kind":"user"},"bytes":1,"created_at":1795912801,"id":4,"name":"it.txt","path":"/state/files/4","session":{"agent":"pi","file":"pi.jsonl","integration":"none","session":"p1"},"source":"added","space":{"id":"work","kind":"workspace","name":"fix"},"title":null},"kind":"file_added","repository_id":"repo","space_id":"work"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"file":{"attached_by":{"kind":"user"},"bytes":1,"created_at":1795912801,"id":4,"name":"it.txt","path":"/state/files/4","session":{"agent":"pi","file":"pi.jsonl","integration":"none","session":"p1"},"source":"alert","space":{"id":"work","kind":"workspace","name":"fix"},"title":null},"kind":"file_added","repository_id":"repo","space_id":"work"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"file":{"attached_by":{"kind":"user"},"bytes":1,"created_at":1795912801,"id":4,"name":"it.txt","path":"/state/files/4","session":{"agent":"pi","file":"pi.jsonl","integration":"none","session":"p1"},"source":"question","space":{"id":"work","kind":"workspace","name":"fix"},"title":null},"kind":"file_added","repository_id":"repo","space_id":"work"}');
INSERT INTO space_events(space_id,record)
    VALUES (NULL,'{"kind":"daemon_started","version":"0.22.0"}');
INSERT INTO space_events(space_id,record)
    VALUES (NULL,'{"error":"killed","kind":"daemon_stopped"}');
INSERT INTO space_events(space_id,record)
    VALUES (NULL,'{"kind":"daemon_restarted"}');
INSERT INTO space_events(space_id,record)
    VALUES (NULL,'{"error":"invalid","kind":"config_reloaded"}');
INSERT INTO space_events(space_id,record)
    VALUES (NULL,'{"kind":"cleanup_ran","removed":["fix","talk"]}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"branch":"fix","cause":"manual","error":null,"kind":"progress_changed","name":"fix","path":"/work/fix","progress":{"blockers":[{"kind":"issue","name":"#3","reason":"needs a fix","recorded":{"dependency":{"issue":"https://forge.example/team/repo/issues/3","state":"writing"}},"target":"https://forge.example/team/repo/issues/9"},{"kind":"issue","name":"#3","reason":"needs a fix","recorded":{"dependency":{"issue":"https://forge.example/team/repo/issues/3","state":"written"}},"target":"https://forge.example/team/repo/issues/9"},{"kind":"issue","name":"#3","reason":"needs a fix","recorded":{"dependency":{"issue":"https://forge.example/team/repo/issues/3","state":"existing"}},"target":"https://forge.example/team/repo/issues/9"},{"kind":"issue","name":"#3","reason":"needs a fix","recorded":{"section":{"issue":"https://forge.example/team/repo/issues/3","state":"listing"}},"target":"https://forge.example/team/repo/issues/9"},{"kind":"issue","name":"#3","reason":"needs a fix","recorded":{"section":{"issue":"https://forge.example/team/repo/issues/3","state":"listed"}},"target":"https://forge.example/team/repo/issues/9"},{"kind":"issue","name":"#3","reason":"needs a fix","recorded":{"shoal_only":{"reason":"setting"}},"target":"https://forge.example/team/repo/issues/9"},{"kind":"issue","name":"#3","reason":"needs a fix","recorded":{"shoal_only":{"reason":"unassigned"}},"target":"https://forge.example/team/repo/issues/9"},{"kind":"issue","name":"#3","reason":"needs a fix","recorded":{"shoal_only":{"reason":"own_issue"}},"target":"https://forge.example/team/repo/issues/9"}],"current":null,"status":null,"steps":[],"updated_at":1795912803},"repository_id":"repo","space_id":"work","space_kind":"workspace"}');
    VALUES ('work','{"agent":{"cause":{"kind":"idle_sleep"},"execution_id":"run-1","exit_code":null,"name":"claude"},"branch":"fix","cause":"manual","error":null,"kind":"agent_stopped","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"agent":{"cause":{"kind":"making_room"},"execution_id":"run-1","exit_code":null,"name":"claude"},"branch":"fix","cause":"manual","error":null,"kind":"agent_stopped","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"agent":{"cause":{"kind":"blocked"},"execution_id":"run-1","exit_code":null,"name":"claude"},"branch":"fix","cause":"manual","error":null,"kind":"agent_stopped","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"agent":{"cause":{"kind":"rate_limited"},"execution_id":"run-1","exit_code":null,"name":"claude"},"branch":"fix","cause":"manual","error":null,"kind":"agent_stopped","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"agent":{"cause":{"kind":"turn_retry"},"execution_id":"run-1","exit_code":null,"name":"claude"},"branch":"fix","cause":"manual","error":null,"kind":"agent_stopped","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"agent":{"cause":{"kind":"pressure","load":"memory"},"execution_id":"run-1","exit_code":null,"name":"claude"},"branch":"fix","cause":"manual","error":null,"kind":"agent_stopped","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"agent":{"cause":{"kind":"pressure","load":"cpu"},"execution_id":"run-1","exit_code":null,"name":"claude"},"branch":"fix","cause":"manual","error":null,"kind":"agent_stopped","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"agent":{"cause":{"kind":"disk_space","path":"/home","free_bytes":1073741824,"stop_gib":2,"resume_gib":5},"execution_id":"run-1","exit_code":null,"name":"claude"},"branch":"fix","cause":"manual","error":null,"kind":"agent_stopped","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"agent":{"cause":{"kind":"restart"},"execution_id":"run-1","exit_code":null,"name":"claude"},"branch":"fix","cause":"manual","error":null,"kind":"agent_stopped","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"agent":{"cause":{"kind":"unrecorded","cause":{"kind":"pressure","load":"memory"}},"execution_id":"run-1","exit_code":null,"name":"claude"},"branch":"fix","cause":"manual","error":null,"kind":"agent_stopped","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"agent":{"cause":{"kind":"user_stop"},"execution_id":"run-1","exit_code":null,"name":"claude"},"branch":"fix","cause":"manual","error":null,"kind":"agent_stopped","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"agent":{"cause":{"kind":"restore_cancelled"},"execution_id":"run-1","exit_code":null,"name":"claude"},"branch":"fix","cause":"manual","error":null,"kind":"agent_stopped","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"agent":{"cause":{"kind":"moving"},"execution_id":"run-1","exit_code":null,"name":"claude"},"branch":"fix","cause":"manual","error":null,"kind":"agent_stopped","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"agent":{"cause":{"kind":"taken_over"},"execution_id":"run-1","exit_code":null,"name":"claude"},"branch":"fix","cause":"manual","error":null,"kind":"agent_stopped","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"agent":{"cause":{"kind":"repair"},"execution_id":"run-1","exit_code":null,"name":"claude"},"branch":"fix","cause":"manual","error":null,"kind":"agent_stopped","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"agent":{"cause":{"kind":"conversion"},"execution_id":"run-1","exit_code":null,"name":"claude"},"branch":"fix","cause":"manual","error":null,"kind":"agent_stopped","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"agent":{"cause":{"kind":"handoff"},"execution_id":"run-1","exit_code":null,"name":"claude"},"branch":"fix","cause":"manual","error":null,"kind":"agent_stopped","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"agent":{"cause":{"kind":"removal"},"execution_id":"run-1","exit_code":null,"name":"claude"},"branch":"fix","cause":"manual","error":null,"kind":"agent_stopped","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"agent":{"cause":{"kind":"shutdown"},"execution_id":"run-1","exit_code":null,"name":"claude"},"branch":"fix","cause":"manual","error":null,"kind":"agent_stopped","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"agent":{"cause":{"kind":"daemon_stop"},"execution_id":"run-1","exit_code":null,"name":"claude"},"branch":"fix","cause":"manual","error":null,"kind":"agent_stopped","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"agent":{"cause":{"kind":"walked_away"},"execution_id":"run-1","exit_code":null,"name":"claude"},"branch":"fix","cause":"manual","error":null,"kind":"agent_stopped","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"agent":{"cause":{"kind":"machine_sleep"},"execution_id":"run-1","exit_code":null,"name":"claude"},"branch":"fix","cause":"manual","error":null,"kind":"agent_stopped","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"agent":{"cause":{"kind":"machine_pause"},"execution_id":"run-1","exit_code":null,"name":"claude"},"branch":"fix","cause":"manual","error":null,"kind":"agent_stopped","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"agent":{"cause":{"kind":"machine_down"},"execution_id":"run-1","exit_code":null,"name":"claude"},"branch":"fix","cause":"manual","error":null,"kind":"agent_stopped","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"agent":{"cause":{"kind":"unreported"},"execution_id":"run-1","exit_code":null,"name":"claude"},"branch":"fix","cause":"manual","error":null,"kind":"agent_stopped","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"agent":{"cause":{"kind":"signal","signal":"SIGHUP","reached":"wrapper"},"execution_id":"run-1","exit_code":null,"name":"claude"},"branch":"fix","cause":"manual","error":null,"kind":"agent_stopped","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"agent":{"cause":{"kind":"signal","signal":"SIGTERM","reached":"agent"},"execution_id":"run-1","exit_code":null,"name":"claude"},"branch":"fix","cause":"manual","error":null,"kind":"agent_stopped","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"agent":{"cause":{"kind":"signal","signal":"SIGKILL","reached":"agent"},"execution_id":"run-1","exit_code":null,"name":"claude"},"branch":"fix","cause":"manual","error":null,"kind":"agent_stopped","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"agent":{"cause":{"kind":"oom_kill"},"execution_id":"run-1","exit_code":null,"name":"claude"},"branch":"fix","cause":"manual","error":null,"kind":"agent_stopped","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"agent":{"cause":{"kind":"refused","error":"execution run-1 is unknown"},"execution_id":"run-1","exit_code":null,"name":"claude"},"branch":"fix","cause":"manual","error":null,"kind":"agent_stopped","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"agent":{"cause":{"kind":"recovery_disabled"},"execution_id":"run-1","exit_code":null,"name":"claude"},"branch":"fix","cause":"manual","error":null,"kind":"agent_stopped","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"agent":{"cause":{"kind":"restore_failed","error":"the session is gone"},"execution_id":"run-1","exit_code":null,"name":"claude"},"branch":"fix","cause":"manual","error":null,"kind":"agent_stopped","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"agent":{"cause":{"kind":"work_done"},"execution_id":"run-1","exit_code":null,"name":"claude"},"branch":"fix","cause":"manual","error":null,"kind":"agent_stopped","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"agent":{"cause":{"kind":"restarts_elsewhere"},"execution_id":"run-1","exit_code":null,"name":"claude"},"branch":"fix","cause":"manual","error":null,"kind":"agent_stopped","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"agent":{"cause":{"kind":"demo_stop"},"execution_id":"run-1","exit_code":null,"name":"claude"},"branch":"fix","cause":"manual","error":null,"kind":"agent_stopped","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"agent":{"cause":{"kind":"demo_replaced","name":"web"},"execution_id":"run-1","exit_code":null,"name":"claude"},"branch":"fix","cause":"manual","error":null,"kind":"agent_stopped","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"agent":{"cause":{"kind":"job_run_finished"},"execution_id":"run-1","exit_code":null,"name":"claude"},"branch":"fix","cause":"manual","error":null,"kind":"agent_stopped","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"agent":{"cause":{"kind":"job_untaken"},"execution_id":"run-1","exit_code":null,"name":"claude"},"branch":"fix","cause":"manual","error":null,"kind":"agent_stopped","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"agent":{"cause":{"kind":"job_rerun","cause":{"kind":"user_stop"}},"execution_id":"run-1","exit_code":null,"name":"claude"},"branch":"fix","cause":"manual","error":null,"kind":"agent_stopped","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
INSERT INTO space_events(space_id,record)
    VALUES ('work','{"agent":{"cause":{"kind":"unknown"},"execution_id":"run-1","exit_code":null,"name":"claude"},"branch":"fix","cause":"manual","error":null,"kind":"agent_stopped","name":"fix","path":"/work/fix","repository_id":"repo","space_id":"work","space_kind":"workspace"}');
