-- The kind came with no migration: its records are log entries, as the
-- store appends them: MessagePack, uncompressed.
INSERT INTO log(at,class,kind,key,compressed,body) VALUES (1,'state','outside_memory','1795721037',0,X'83A26174CE6B08874DA76F757473696465CF0000000180000000A768696768657374CF0000000240000000');
