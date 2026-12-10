-- Rows as v0.26.1, the floor, wrote them.
BEGIN;
INSERT INTO started_launches(entry_id,record) VALUES ('entry-0','{"workspace":"work","started_at":1795721037}');
COMMIT;
-- At agents migration 24
INSERT INTO log(at,class,kind,key,compressed,body) VALUES (1,'state','started_launches','entry-1',0,X'84A8656E7472795F6964A7656E7472792D31A9776F726B7370616365A4776F726BAA737461727465645F6174CE6B08874DA6666972696E67AE6E696768746C792D666972696E67');
