-- An owned place keeps its host, server and ID as its key, and its owner
-- and the whole place in a record.
PRAGMA legacy_alter_table=ON;

CREATE TABLE owned_places_record (
    origin_host TEXT NOT NULL,
    server TEXT NOT NULL,
    origin_place TEXT NOT NULL,
    record TEXT NOT NULL CHECK (json_valid(record)),
    PRIMARY KEY (origin_host, server, origin_place)
);
INSERT INTO owned_places_record(origin_host,server,origin_place,record)
    SELECT origin_host,server,origin_place,json_object('space',space_id,
            'origin',json_patch(json(origin),json_object('host',origin_host,
                'place',nullif(origin_place,''),'instance',origin_instance)))
        FROM owned_places ORDER BY rowid;
DROP TABLE owned_places;
ALTER TABLE owned_places_record RENAME TO owned_places;

PRAGMA legacy_alter_table=OFF;
