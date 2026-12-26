-- The kind came with no migration: its records are log entries, as the
-- store appends them: MessagePack, uncompressed.
INSERT INTO log(at,class,kind,key,compressed,body) VALUES (1,'state','replicas_elsewhere','["work","laptop"]',0,X'82A76D616368696E65A66C6170746F70AB776F726B747265655F6964A4776F726B');
