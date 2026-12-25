-- The kind came with no migration: its records are log entries, as the
-- store appends them: MessagePack, uncompressed.
INSERT INTO log(at,class,kind,key,space,compressed,body) VALUES (1,'state','demo_stops','execution-0','work',0,X'82AC657865637574696F6E5F6964AB657865637574696F6E2D30AC776F726B73706163655F6964A4776F726B');
