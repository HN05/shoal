-- The kind came with no migration: its records are log entries, as the
-- store appends them: MessagePack, uncompressed.
INSERT INTO log(at,class,kind,key,compressed,body) VALUES (1,'state','hub_worktree_spares','3',0,X'82A96D656D6265725F6964A66C6170746F70A66E756D62657203');
