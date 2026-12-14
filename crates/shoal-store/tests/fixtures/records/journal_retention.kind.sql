-- Rows as v0.27.4, the floor, wrote them.
BEGIN;
PRAGMA defer_foreign_keys=ON;
INSERT INTO log_blocks(id,space,class,first_sequence,last_sequence,first_at,last_at,dictionary,body) VALUES (1,'work','journal',1,1,40,40,2,X'28B52FFD20736501007301054508520616E91B0E5C98CDE0581923C29624EA2206FCF05A3DA0FAB1A619792B306048B0C7A2396E01');
INSERT INTO log_blocks(id,space,class,first_sequence,last_sequence,first_at,last_at,dictionary,body) VALUES (2,'chat','journal',2,2,50,50,2,X'28B52FFD2067950100D3010659B4A00C2CD2379A640A2BCA85190D8E9531226C49A22E0208FC07D8067CD5BFBBC040CDC8052C18707FF690BE9539');
INSERT INTO log_block_kinds(block,kind,entries) VALUES (1,'removed',1);
INSERT INTO log_block_kinds(block,kind,entries) VALUES (2,'renamed',1);
UPDATE sqlite_sequence SET seq=2 WHERE name='log';
COMMIT;
