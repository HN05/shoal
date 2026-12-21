-- The kind came with no migration: its records are log entries, as the
-- store appends them: MessagePack, uncompressed.
INSERT INTO log(at,class,kind,key,compressed,body) VALUES (1,'state','machine_use','1797818400',0,X'84A26174CE6B288820B06370755F627573795F70657263656E7455B36D656D6F72795F757365645F70657263656E743EB36D656D6F72795F7065616B5F70657263656E7447');
