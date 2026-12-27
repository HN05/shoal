-- The kind came with no migration: its records are log entries, as the
-- store appends them: MessagePack, uncompressed.
INSERT INTO log(at,class,kind,key,compressed,body) VALUES (1,'state','hub_worktree_replicas','["laptop","tree-2"]',0,X'83A4686F6D65A46465736BA96D656D6265725F6964A66C6170746F70AB776F726B747265655F6964A6747265652D32');
