-- Rows as v0.21.0, the floor, wrote them: each record also holds its
-- kind and preparation, which columns hold, and a conversion to a workspace
-- keeps the chat's columns as their SQL values, its completion as the JSON
-- text of the completion with its error, and null for what it lacks.
INSERT INTO spaces(id,kind,name)
    VALUES ('space-0','chat','space-0'),
        ('space-1','chat','space-1'),
        ('space-10','chat','space-10'),
        ('space-11','chat','space-11'),
        ('space-12','chat','space-12'),
        ('space-13','chat','space-13'),
        ('space-14','chat','space-14'),
        ('space-15','chat','space-15'),
        ('space-16','chat','space-16'),
        ('space-17','chat','space-17'),
        ('space-18','chat','space-18'),
        ('space-19','chat','space-19'),
        ('space-2','chat','space-2'),
        ('space-20','chat','space-20'),
        ('space-21','chat','space-21'),
        ('space-22','chat','space-22'),
        ('space-3','chat','space-3'),
        ('space-4','chat','space-4'),
        ('space-5','chat','space-5'),
        ('space-6','chat','space-6'),
        ('space-7','chat','space-7'),
        ('space-8','chat','space-8'),
        ('space-9','chat','space-9');
INSERT INTO space_conversions(space_id,record)
    VALUES ('space-0','{"to":"workspace","carrying":{"model":{"effort":"high","model":"opus"},"taking":{"agent":"codex","mode":"worker","model":{"model":"gpt"},"narrowing":{"api_writes":"propose","issue_open":"gate","issue_other_repositories":"propose","notifications":"direct","push":"propose"},"note":"Carry on"}},"chat":{"scope_token":"token","id":"c","workspace_id":"w","root_dir":"/home/user","repository_id":null,"name":"chat","number":3,"mode":"chat","narrowing":"{\"admin\":\"direct\",\"api_writes\":\"deny\",\"ci_approve\":\"direct\",\"daemon\":\"propose\",\"decide\":\"direct\",\"issue_open\":\"propose\",\"issue_other_repositories\":\"deny\",\"limits\":\"deny\",\"merge\":\"direct\",\"notifications\":\"deny\",\"pr_open\":\"gate\",\"pr_review\":\"propose\",\"push\":\"deny\",\"triggers\":\"deny\",\"user_holds\":\"propose\"}","space_completion":{"record":"{\"cleanup\":true,\"head\":\"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\",\"integrated\":true,\"results\":[{\"id\":3,\"name\":\"report.md\"}],\"summary\":\"found it\",\"error\":\"cleanup failed\"}","cause":"manual"}},"execution":"e1","hook_failure":"the hook failed","mode":"worker","prepared":true,"preparation":"op-0"}');
INSERT INTO space_conversions(space_id,record)
    VALUES ('space-1','{"to":"workspace","chat":{"scope_token":null,"id":"c","workspace_id":null,"root_dir":null,"repository_id":"repo","name":"chat","number":3,"mode":"chat","narrowing":null},"execution":"e2","mode":"worker"}');
INSERT INTO space_conversions(space_id,record)
    VALUES ('space-2','{"to":"chat","carrying":{"model":{"effort":"low"}},"chat":{"agent":"claude","execution":"e3","mode":"chat","narrowing":{"api_writes":"direct","issue_open":"direct","issue_other_repositories":"gate","push":"gate"},"origin":{"data":{"bin_dir":"/usr/bin"},"group":"session:01a1","host":"rex","instance":"2","nested":{"host":"zmx","nested":{"host":"herdr"},"place":"chat-1"},"owned":true,"place":"block:1"}},"held":true}');
INSERT INTO space_conversions(space_id,record)
    VALUES ('space-3','{"to":"chat","carrying":{"taking":{"agent":"claude","mode":"chat","model":{},"narrowing":{"issue_other_repositories":"direct","push":"direct"}}},"chat":{"agent":"claude","execution":"e4","mode":"chat","narrowing":{},"origin":null}}');
INSERT INTO space_conversions(space_id,record)
    VALUES ('space-4','{"to":"agent","execution":"e5","held":true,"taking":{"agent":"codex","mode":"worker","model":{"effort":"low","model":"gpt"},"narrowing":{}}}');
INSERT INTO space_conversions(space_id,record)
    VALUES ('space-5','{"to":"agent","execution":"e6","taking":{"agent":"codex","mode":"worker","model":{},"narrowing":{"merge":"propose"}}}');
INSERT INTO space_conversions(space_id,record)
    VALUES ('space-6','{"to":"chat","chat":{"agent":"claude","execution":"e7","mode":"chat","narrowing":{},"origin":{"host":"tmux"}}}');
INSERT INTO space_conversions(space_id,record)
    VALUES ('space-7','{"to":"chat","chat":{"agent":"claude","execution":"e7","mode":"chat","narrowing":{},"origin":{"host":"terminal"}}}');
INSERT INTO space_conversions(space_id,record)
    VALUES ('space-8','{"to":"chat","chat":{"agent":"claude","execution":"e7","mode":"chat","narrowing":{},"origin":{"host":"zellij"}}}');
INSERT INTO space_conversions(space_id,record)
    VALUES ('space-9','{"to":"workspace","chat":{"scope_token":null,"id":"c","workspace_id":null,"root_dir":null,"repository_id":"repo","name":"chat","number":3,"mode":"chat","narrowing":null,"space_completion":{"record":"{\"cleanup\":true,\"head\":\"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\",\"integrated\":false,\"error\":null}","cause":"idle"}},"execution":"e8","mode":"worker"}');
INSERT INTO space_conversions(space_id,record)
    VALUES ('space-10','{"to":"workspace","chat":{"scope_token":null,"id":"c","workspace_id":null,"root_dir":null,"repository_id":null,"name":"chat","number":3,"mode":"chat","narrowing":null,"space_completion":{"record":"{\"cleanup\":true,\"head\":\"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\",\"integrated\":false,\"error\":null}","cause":"issue"}},"execution":"e8","mode":"worker"}');
INSERT INTO space_conversions(space_id,record)
    VALUES ('space-11','{"to":"workspace","chat":{"scope_token":null,"id":"c","workspace_id":null,"root_dir":null,"repository_id":"repo","name":"chat","number":3,"mode":"chat","narrowing":null,"space_completion":{"record":"{\"cleanup\":true,\"head\":\"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\",\"integrated\":false,\"error\":null}","cause":"pr"}},"execution":"e8","mode":"worker"}');
INSERT INTO space_conversions(space_id,record)
    VALUES ('space-12','{"to":"workspace","chat":{"scope_token":null,"id":"c","workspace_id":null,"root_dir":null,"repository_id":null,"name":"chat","number":3,"mode":"chat","narrowing":null,"space_completion":{"record":"{\"cleanup\":true,\"head\":\"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\",\"integrated\":false,\"error\":null}","cause":"completion"}},"execution":"e8","mode":"worker"}');
INSERT INTO space_conversions(space_id,record)
    VALUES ('space-13','{"to":"workspace","chat":{"scope_token":null,"id":"c","workspace_id":null,"root_dir":null,"repository_id":"repo","name":"chat","number":3,"mode":"chat","narrowing":null,"space_completion":{"record":"{\"cleanup\":true,\"head\":\"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\",\"integrated\":false,\"error\":null}","cause":"missing_directory"}},"execution":"e8","mode":"worker"}');
INSERT INTO space_conversions(space_id,record)
    VALUES ('space-14','{"to":"workspace","chat":{"scope_token":null,"id":"c","workspace_id":null,"root_dir":null,"repository_id":null,"name":"chat","number":3,"mode":"chat","narrowing":null,"space_completion":{"record":"{\"cleanup\":true,\"head\":\"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\",\"integrated\":false,\"error\":null}","cause":"disk_space"}},"execution":"e8","mode":"worker"}');
INSERT INTO space_conversions(space_id,record)
    VALUES ('space-15','{"to":"workspace","chat":{"scope_token":null,"id":"c","workspace_id":null,"root_dir":null,"repository_id":"repo","name":"chat","number":3,"mode":"chat","narrowing":null,"space_completion":{"record":"{\"cleanup\":true,\"head\":\"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\",\"integrated\":false,\"error\":null}","cause":"merged"}},"execution":"e8","mode":"worker"}');
INSERT INTO space_conversions(space_id,record)
    VALUES ('space-16','{"to":"workspace","chat":{"scope_token":null,"id":"c","workspace_id":null,"root_dir":null,"repository_id":null,"name":"chat","number":3,"mode":"chat","narrowing":null,"space_completion":{"record":"{\"cleanup\":true,\"head\":\"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\",\"integrated\":false,\"error\":null}","cause":"removed"}},"execution":"e8","mode":"worker"}');
INSERT INTO space_conversions(space_id,record)
    VALUES ('space-17','{"to":"workspace","chat":{"scope_token":null,"id":"c","workspace_id":null,"root_dir":null,"repository_id":"repo","name":"chat","number":3,"mode":"chat","narrowing":null,"space_completion":{"record":"{\"cleanup\":true,\"head\":\"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\",\"integrated\":false,\"error\":null}","cause":"parent"}},"execution":"e8","mode":"worker"}');
INSERT INTO space_conversions(space_id,record)
    VALUES ('space-18','{"to":"workspace","chat":{"scope_token":null,"id":"c","workspace_id":null,"root_dir":null,"repository_id":null,"name":"chat","number":3,"mode":"chat","narrowing":null,"space_completion":{"record":"{\"cleanup\":true,\"head\":\"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\",\"integrated\":false,\"error\":null}","cause":"repository"}},"execution":"e8","mode":"worker"}');
INSERT INTO space_conversions(space_id,record)
    VALUES ('space-19','{"to":"workspace","chat":{"scope_token":null,"id":"c","workspace_id":null,"root_dir":null,"repository_id":"repo","name":"chat","number":3,"mode":"chat","narrowing":null,"space_completion":{"record":"{\"cleanup\":true,\"head\":\"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\",\"integrated\":false,\"error\":null}","cause":"parent_completion"}},"execution":"e8","mode":"worker"}');
INSERT INTO space_conversions(space_id,record)
    VALUES ('space-20','{"to":"workspace","chat":{"scope_token":null,"id":"c","workspace_id":null,"root_dir":null,"repository_id":null,"name":"chat","number":3,"mode":"chat","narrowing":null,"space_completion":{"record":"{\"cleanup\":true,\"head\":\"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\",\"integrated\":false,\"error\":null}","cause":"start_failed"}},"execution":"e8","mode":"worker"}');
INSERT INTO space_conversions(space_id,record)
    VALUES ('space-21','{"to":"workspace","chat":{"scope_token":null,"id":"c","workspace_id":null,"root_dir":null,"repository_id":"repo","name":"chat","number":3,"mode":"chat","narrowing":null,"space_completion":{"record":"{\"cleanup\":true,\"head\":\"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\",\"integrated\":false,\"error\":null}","cause":"blocker"}},"execution":"e8","mode":"worker"}');
INSERT INTO space_conversions(space_id,record)
    VALUES ('space-22','{"to":"workspace","chat":{"scope_token":null,"id":"c","workspace_id":null,"root_dir":null,"repository_id":null,"name":"chat","number":3,"mode":"chat","narrowing":null,"space_completion":{"record":"{\"cleanup\":true,\"head\":\"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\",\"integrated\":false,\"error\":null}","cause":"absorbed"}},"execution":"e8","mode":"worker"}');
