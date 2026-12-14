BEGIN;
INSERT INTO space_events(id,created_at,space_id,kind,bulk,repository_id,record) VALUES
    (1,40,'work','removed',0,'repo','{"kind":"removed","name":"work","space_id":"work","repository_id":"repo","cause":null,"error":null}'),
    (2,50,'chat','renamed',0,NULL,'{"kind":"renamed","name":"chat","space_id":"chat","repository_id":null,"cause":null,"error":null}');
COMMIT;
