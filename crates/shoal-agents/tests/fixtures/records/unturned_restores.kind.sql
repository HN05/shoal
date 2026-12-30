-- The kind came with no migration: its records are log entries, as the
-- store appends them: MessagePack, uncompressed.
INSERT INTO log(at,class,kind,key,space,compressed,body) VALUES (1,'state','unturned_restores','space-0','space-0',0,X'82A873706163655F6964A773706163652D30A86578706563746564C3');
