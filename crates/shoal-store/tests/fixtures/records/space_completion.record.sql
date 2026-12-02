-- Rows as v0.21.0, the floor, wrote them: each record also holds its
-- cleanup error, which a column held until it moved back.
INSERT INTO spaces(id,kind,name) VALUES ('space-0','chat','space-0'),('space-1','chat','space-1');
INSERT INTO space_completion(space_id,record,cause)
    VALUES ('space-0','{"head":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","cleanup":true,"integrated":false,"results":[{"id":3,"name":"report.md"}],"summary":"found it","error":"cleanup failed"}','manual');
INSERT INTO space_completion(space_id,record,cause)
    VALUES ('space-1','{"head":"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb","cleanup":false,"integrated":true,"error":null}','pr');
INSERT INTO spaces(id,kind,name) VALUES ('space-2','chat','space-2');
INSERT INTO space_completion(space_id,record,cause)
    VALUES ('space-2','{"head":"cccccccccccccccccccccccccccccccccccccccc","cleanup":false,"integrated":false}','idle');
INSERT INTO spaces(id,kind,name) VALUES ('space-3','chat','space-3');
INSERT INTO space_completion(space_id,record,cause)
    VALUES ('space-3','{"head":"cccccccccccccccccccccccccccccccccccccccc","cleanup":false,"integrated":false}','issue');
INSERT INTO spaces(id,kind,name) VALUES ('space-4','chat','space-4');
INSERT INTO space_completion(space_id,record,cause)
    VALUES ('space-4','{"head":"cccccccccccccccccccccccccccccccccccccccc","cleanup":false,"integrated":false}','completion');
INSERT INTO spaces(id,kind,name) VALUES ('space-5','chat','space-5');
INSERT INTO space_completion(space_id,record,cause)
    VALUES ('space-5','{"head":"cccccccccccccccccccccccccccccccccccccccc","cleanup":false,"integrated":false}','missing_directory');
INSERT INTO spaces(id,kind,name) VALUES ('space-6','chat','space-6');
INSERT INTO space_completion(space_id,record,cause)
    VALUES ('space-6','{"head":"cccccccccccccccccccccccccccccccccccccccc","cleanup":false,"integrated":false}','disk_space');
INSERT INTO spaces(id,kind,name) VALUES ('space-7','chat','space-7');
INSERT INTO space_completion(space_id,record,cause)
    VALUES ('space-7','{"head":"cccccccccccccccccccccccccccccccccccccccc","cleanup":false,"integrated":false}','merged');
INSERT INTO spaces(id,kind,name) VALUES ('space-8','chat','space-8');
INSERT INTO space_completion(space_id,record,cause)
    VALUES ('space-8','{"head":"cccccccccccccccccccccccccccccccccccccccc","cleanup":false,"integrated":false}','removed');
INSERT INTO spaces(id,kind,name) VALUES ('space-9','chat','space-9');
INSERT INTO space_completion(space_id,record,cause)
    VALUES ('space-9','{"head":"cccccccccccccccccccccccccccccccccccccccc","cleanup":false,"integrated":false}','parent');
INSERT INTO spaces(id,kind,name) VALUES ('space-10','chat','space-10');
INSERT INTO space_completion(space_id,record,cause)
    VALUES ('space-10','{"head":"cccccccccccccccccccccccccccccccccccccccc","cleanup":false,"integrated":false}','repository');
INSERT INTO spaces(id,kind,name) VALUES ('space-11','chat','space-11');
INSERT INTO space_completion(space_id,record,cause)
    VALUES ('space-11','{"head":"cccccccccccccccccccccccccccccccccccccccc","cleanup":false,"integrated":false}','parent_completion');
INSERT INTO spaces(id,kind,name) VALUES ('space-12','chat','space-12');
INSERT INTO space_completion(space_id,record,cause)
    VALUES ('space-12','{"head":"cccccccccccccccccccccccccccccccccccccccc","cleanup":false,"integrated":false}','start_failed');
INSERT INTO spaces(id,kind,name) VALUES ('space-13','chat','space-13');
INSERT INTO space_completion(space_id,record,cause)
    VALUES ('space-13','{"head":"cccccccccccccccccccccccccccccccccccccccc","cleanup":false,"integrated":false}','blocker');
INSERT INTO spaces(id,kind,name) VALUES ('space-14','chat','space-14');
INSERT INTO space_completion(space_id,record,cause)
    VALUES ('space-14','{"head":"cccccccccccccccccccccccccccccccccccccccc","cleanup":false,"integrated":false}','absorbed');
