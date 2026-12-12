-- The kind came with no migration of rows: its records are log entries, as
-- the store appends them: MessagePack, uncompressed.
INSERT INTO log(at,class,kind,key,compressed,body) VALUES (1,'state','usage_summarized','summaries',0,X'81A77468726F756768CDBC53');
