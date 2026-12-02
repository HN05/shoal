-- Rows as migration 391, which made the table, wrote them: each operation
-- of a conversion in the state its record allows, a prepared one still
-- saying so, which migration 392 drops.
INSERT INTO spaces(id,name)
    VALUES ('space-0','space-0'),
        ('space-1','space-1'),
        ('space-2','space-2'),
        ('space-3','space-3'),
        ('space-4','space-4'),
        ('space-5','space-5'),
        ('space-6','space-6'),
        ('space-7','space-7'),
        ('space-8','space-8'),
        ('space-9','space-9'),
        ('space-10','space-10'),
        ('space-11','space-11'),
        ('space-12','space-12'),
        ('space-13','space-13'),
        ('space-14','space-14'),
        ('space-15','space-15'),
        ('space-16','space-16'),
        ('space-17','space-17'),
        ('space-18','space-18'),
        ('space-19','space-19'),
        ('space-20','space-20'),
        ('space-21','space-21'),
        ('space-22','space-22'),
        ('space-23','space-23');
INSERT INTO space_operations(subject,kind,state,record)
    VALUES ('space-0','to_workspace','prepared','{"carrying":{"model":{"effort":"high","model":"opus"},"taking":{"agent":"codex","mode":"worker","model":{"model":"gpt"},"narrowing":{"api_writes":"propose","issue_open":"gate","issue_other_repositories":"propose","notifications":"direct","push":"propose"},"note":"Carry on"}},"chat":{"id":"c","mode":"chat","narrowing":{"admin":"direct","api_writes":"deny","ci_approve":"direct","daemon":"propose","decide":"direct","issue_open":"propose","issue_other_repositories":"deny","limits":"deny","merge":"direct","notifications":"deny","pr_open":"gate","pr_review":"propose","push":"deny","triggers":"deny","user_holds":"propose"},"root_dir":"/home/user","scope_token":"token","space_completion":{"cause":"manual","error":"cleanup failed","record":{"cleanup":true,"head":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","integrated":true,"results":[{"id":3,"name":"report.md"}],"summary":"found it"}},"within_id":"w"},"execution":"e1","hook_failure":"the hook failed","mode":"worker","preparation":"op-0","prepared":true}');
INSERT INTO space_operations(subject,kind,state,record)
    VALUES ('space-1','to_workspace','creating','{"chat":{"id":"c","mode":"chat"},"execution":"e2","mode":"worker"}');
INSERT INTO space_operations(subject,kind,state,record)
    VALUES ('space-2','to_workspace','prepared','{"chat":{"id":"c","mode":"chat"},"execution":"e9","mode":"worker","past_setup":true,"preparation":"op-9","prepared":true}');
INSERT INTO space_operations(subject,kind,state,record)
    VALUES ('space-3','to_chat','waiting','{"carrying":{"model":{"effort":"low"}},"chat":{"agent":"claude","execution":"e3","mode":"chat","narrowing":{"api_writes":"direct","issue_open":"direct","issue_other_repositories":"gate","push":"gate"},"origin":{"data":{"bin_dir":"/usr/bin"},"group":"session:01a1","host":"rex","instance":"2","nested":{"host":"zmx","nested":{"host":"herdr"},"place":"chat-1"},"owned":true,"place":"block:1"}},"held":true}');
INSERT INTO space_operations(subject,kind,state,record)
    VALUES ('space-4','to_chat','waiting','{"carrying":{"taking":{"agent":"claude","mode":"chat","model":{},"narrowing":{"issue_other_repositories":"direct","push":"direct"}}},"chat":{"agent":"claude","execution":"e4","mode":"chat","narrowing":{},"origin":null}}');
INSERT INTO space_operations(subject,kind,state,record)
    VALUES ('space-5','to_agent','waiting','{"execution":"e5","held":true,"taking":{"agent":"codex","mode":"worker","model":{"effort":"low","model":"gpt"},"narrowing":{}}}');
INSERT INTO space_operations(subject,kind,state,record)
    VALUES ('space-6','to_agent','waiting','{"execution":"e6","taking":{"agent":"codex","mode":"worker","model":{},"narrowing":{"merge":"propose"}}}');
INSERT INTO space_operations(subject,kind,state,record)
    VALUES ('space-7','to_chat','waiting','{"chat":{"agent":"claude","execution":"e7","mode":"chat","narrowing":{},"origin":{"host":"tmux"}}}');
INSERT INTO space_operations(subject,kind,state,record)
    VALUES ('space-8','to_chat','waiting','{"chat":{"agent":"claude","execution":"e7","mode":"chat","narrowing":{},"origin":{"host":"terminal"}}}');
INSERT INTO space_operations(subject,kind,state,record)
    VALUES ('space-9','to_chat','waiting','{"chat":{"agent":"claude","execution":"e7","mode":"chat","narrowing":{},"origin":{"host":"zellij"}}}');
INSERT INTO space_operations(subject,kind,state,record)
    VALUES ('space-10','to_workspace','creating','{"chat":{"id":"c","mode":"chat","space_completion":{"cause":"idle","record":{"cleanup":true,"head":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","integrated":false}}},"execution":"e8","mode":"worker"}');
INSERT INTO space_operations(subject,kind,state,record)
    VALUES ('space-11','to_workspace','creating','{"chat":{"id":"c","mode":"chat","space_completion":{"cause":"issue","record":{"cleanup":true,"head":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","integrated":false}}},"execution":"e8","mode":"worker"}');
INSERT INTO space_operations(subject,kind,state,record)
    VALUES ('space-12','to_workspace','creating','{"chat":{"id":"c","mode":"chat","space_completion":{"cause":"pr","record":{"cleanup":true,"head":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","integrated":false}}},"execution":"e8","mode":"worker"}');
INSERT INTO space_operations(subject,kind,state,record)
    VALUES ('space-13','to_workspace','creating','{"chat":{"id":"c","mode":"chat","space_completion":{"cause":"completion","record":{"cleanup":true,"head":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","integrated":false}}},"execution":"e8","mode":"worker"}');
INSERT INTO space_operations(subject,kind,state,record)
    VALUES ('space-14','to_workspace','creating','{"chat":{"id":"c","mode":"chat","space_completion":{"cause":"missing_directory","record":{"cleanup":true,"head":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","integrated":false}}},"execution":"e8","mode":"worker"}');
INSERT INTO space_operations(subject,kind,state,record)
    VALUES ('space-15','to_workspace','creating','{"chat":{"id":"c","mode":"chat","space_completion":{"cause":"disk_space","record":{"cleanup":true,"head":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","integrated":false}}},"execution":"e8","mode":"worker"}');
INSERT INTO space_operations(subject,kind,state,record)
    VALUES ('space-16','to_workspace','creating','{"chat":{"id":"c","mode":"chat","space_completion":{"cause":"merged","record":{"cleanup":true,"head":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","integrated":false}}},"execution":"e8","mode":"worker"}');
INSERT INTO space_operations(subject,kind,state,record)
    VALUES ('space-17','to_workspace','creating','{"chat":{"id":"c","mode":"chat","space_completion":{"cause":"removed","record":{"cleanup":true,"head":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","integrated":false}}},"execution":"e8","mode":"worker"}');
INSERT INTO space_operations(subject,kind,state,record)
    VALUES ('space-18','to_workspace','creating','{"chat":{"id":"c","mode":"chat","space_completion":{"cause":"parent","record":{"cleanup":true,"head":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","integrated":false}}},"execution":"e8","mode":"worker"}');
INSERT INTO space_operations(subject,kind,state,record)
    VALUES ('space-19','to_workspace','creating','{"chat":{"id":"c","mode":"chat","space_completion":{"cause":"repository","record":{"cleanup":true,"head":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","integrated":false}}},"execution":"e8","mode":"worker"}');
INSERT INTO space_operations(subject,kind,state,record)
    VALUES ('space-20','to_workspace','creating','{"chat":{"id":"c","mode":"chat","space_completion":{"cause":"parent_completion","record":{"cleanup":true,"head":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","integrated":false}}},"execution":"e8","mode":"worker"}');
INSERT INTO space_operations(subject,kind,state,record)
    VALUES ('space-21','to_workspace','creating','{"chat":{"id":"c","mode":"chat","space_completion":{"cause":"start_failed","record":{"cleanup":true,"head":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","integrated":false}}},"execution":"e8","mode":"worker"}');
INSERT INTO space_operations(subject,kind,state,record)
    VALUES ('space-22','to_workspace','creating','{"chat":{"id":"c","mode":"chat","space_completion":{"cause":"blocker","record":{"cleanup":true,"head":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","integrated":false}}},"execution":"e8","mode":"worker"}');
INSERT INTO space_operations(subject,kind,state,record)
    VALUES ('space-23','to_workspace','creating','{"chat":{"id":"c","mode":"chat","space_completion":{"cause":"absorbed","record":{"cleanup":true,"head":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","integrated":false}}},"execution":"e8","mode":"worker"}');
