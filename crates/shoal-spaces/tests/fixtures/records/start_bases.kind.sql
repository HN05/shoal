-- The kind came with no migration: its records are log entries, as the
-- store appends them: MessagePack, uncompressed.
INSERT INTO log(at,class,kind,key,space,compressed,body) VALUES (1,'state','start_bases','space-0','space-0',0,X'82A462617365A772656C65617365A873706163655F6964A773706163652D30');
INSERT INTO log(at,class,kind,key,space,compressed,body) VALUES (1,'state','start_bases','space-1','space-1',0,X'82A462617365A773706163652D30A873706163655F6964A773706163652D31');
