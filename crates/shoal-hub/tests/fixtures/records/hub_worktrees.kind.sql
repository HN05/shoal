-- The kind came with no migration: its records are log entries, as the
-- store appends them: MessagePack, uncompressed.
INSERT INTO log(at,class,kind,key,compressed,body) VALUES (1,'state','hub_worktrees','["laptop","tree-0"]',0,X'84A96D656D6265725F6964A66C6170746F70A66E756D62657201A66F726967696EB6666F7267652E6578616D706C652F7465616D2F617070AB776F726B747265655F6964A6747265652D30');
INSERT INTO log(at,class,kind,key,compressed,body) VALUES (2,'state','hub_worktrees','["laptop","tree-1"]',0,X'84A96D656D6265725F6964A66C6170746F70A66E756D62657202A772656D6F766564C3AB776F726B747265655F6964A6747265652D31');
