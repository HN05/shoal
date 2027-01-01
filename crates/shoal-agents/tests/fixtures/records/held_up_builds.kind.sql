-- The kind came with no migration: its records are log entries, as the
-- store appends them: MessagePack, uncompressed.
INSERT INTO log(at,class,kind,key,compressed,body) VALUES (1,'state','held_up_builds','waits',0,X'82A772657175657374A57761697473A77365636F6E64733C');
INSERT INTO log(at,class,kind,key,compressed,body) VALUES (1,'state','held_up_builds','overdue',0,X'84A772657175657374A76F766572647565A77365636F6E6473CD0384AD6F7665726475655F73696E6365CE6B2B4FD8A3647565CE6B2B5230');
