-- Rows as v0.27.4, the floor, wrote them.
BEGIN;
PRAGMA defer_foreign_keys=ON;
INSERT INTO space_parents(space_id,parent_id,record) VALUES ('space-0','00000000-0000-0000-0000-000000000000','{}');
INSERT INTO space_parents(space_id,parent_id,record) VALUES ('space-1','00000000-0000-0000-0000-000000000000','{}');
INSERT INTO space_operations(id,subject,kind,state,record,created_at) VALUES (1,'space-0','to_workspace','creating','{"carrying":{"model":{"effort":"high","model":"opus"},"taking":{"agent":"codex","mode":"worker","model":{"model":"gpt"},"narrowing":{"agent_tool_calls":"propose","api_writes":"propose","issue_open":"gate","issue_other_repositories":"propose","notifications":"direct","push":"propose"},"note":"Carry on"}},"chat":{"id":"c","mode":"chat","narrowing":{"admin":"direct","agent_tool_calls":"gate","read_store":"propose","api_writes":"deny","ci_approve":"direct","control_any_space":"propose","daemon":"propose","decide":"direct","issue_open":"propose","issue_other_repositories":"deny","merge":"direct","notifications":"deny","pr_open":"gate","pr_review":"propose","push":"deny","read_any_space":"deny","skip_queue":"deny","triggers":"deny","user_holds":"propose"},"root_dir":"/home/user","scope_token":"token","space_completion":{"cause":"manual","error":"cleanup failed","record":{"cleanup":true,"head":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","integrated":true,"results":[{"id":3,"name":"report.md"}],"summary":"found it"}}},"execution":"e1","hook_failure":"the hook failed","mode":"worker","preparation":"op-0","restart":{"execution":"e1","origin":{"host":"tmux","place":"%1"}}}',1);
INSERT INTO moving_spaces(space_id,operation_id) VALUES ('space-0',1);
INSERT INTO moving_spaces(space_id,operation_id) VALUES ('space-1',1);
INSERT INTO spaces(id,number,disposable,record) VALUES ('space-0',1,0,'{"name":"space-0","created_at":0}');
INSERT INTO spaces(id,number,disposable,record) VALUES ('space-1',2,0,'{"name":"space-1","created_at":0}');
COMMIT;
