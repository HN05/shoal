-- Rows as v0.21.0, the floor, wrote them: the shape they keep.
INSERT INTO spaces(id,kind,name) VALUES ('space-0','chat','space-0'),('space-1','chat','space-1');
INSERT INTO space_progress(space_id,record,updated_at)
    VALUES ('space-0','{"status":"Reproduced","steps":[{"key":"1","name":"Read","state":"done"},{"name":"Fix","state":"active"},{"name":"Test","state":"pending"}]}',1);
INSERT INTO space_progress(space_id,record,updated_at)
    VALUES ('space-1','{}',1);
