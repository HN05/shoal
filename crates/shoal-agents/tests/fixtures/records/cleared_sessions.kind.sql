-- The kind came with no migration: its records are log entries, as the
-- store appends them: MessagePack, uncompressed.
INSERT INTO log(at,class,kind,key,compressed,body) VALUES (1,'state','cleared_sessions','execution',0,X'85AC657865637574696F6E5F6964A9657865637574696F6EA873706163655F6964A57370616365A56167656E74A6636C61756465A773657373696F6EA773657373696F6EA66E756D62657201');
