-- The kind came with no migration: its records are log entries, as the
-- store appends them: MessagePack, uncompressed.
INSERT INTO log(at,class,kind,key,space,compressed,body) VALUES (1,'state','moved_requests','space-0','space-0',0,X'82A76D6F76655F6964A66D6F76652D30A873706163655F6964A773706163652D30');
