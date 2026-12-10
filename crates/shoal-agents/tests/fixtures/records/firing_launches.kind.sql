-- The kind came with no migration: its records are log entries, as the
-- store appends them: MessagePack, uncompressed.
INSERT INTO log(at,class,kind,key,compressed,body) VALUES (1,'state','firing_launches','nightly-firing',0,X'83A6666972696E67AE6E696768746C792D666972696E67A57370616365A4776F726BA97175657565645F6174CE6B08874D');
