-- Rows as v0.21.0, the floor, wrote them: each record also holds its
-- cleanup error, which a column holds.
INSERT INTO spaces(id,kind,name) VALUES ('space-0','chat','space-0'),('space-1','chat','space-1');
INSERT INTO space_completion(space_id,record,cause)
    VALUES ('space-0','{"head":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","cleanup":true,"integrated":false,"results":[{"id":3,"name":"report.md"}],"summary":"found it","error":"cleanup failed"}','manual');
INSERT INTO space_completion(space_id,record,cause)
    VALUES ('space-1','{"head":"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb","cleanup":false,"integrated":true,"error":null}','pr');
