-- The kind came with no migration: its records are log entries, as the
-- store appends them: MessagePack, uncompressed.
INSERT INTO log(at,class,kind,key,space,compressed,body) VALUES (1,'state','agent_settle_requests','fix','fix',0,X'81A57370616365A3666978');
