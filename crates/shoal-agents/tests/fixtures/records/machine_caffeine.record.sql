-- Rows as core migration 351, which created the table, wrote them.
INSERT INTO machine_caffeine(id,since,level) VALUES (1,1795721037,'on');
-- In another database:
INSERT INTO machine_caffeine(id,since,level,until) VALUES (1,1795721037,'finish',1795724637);
