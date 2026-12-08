-- Rows as v0.26.1, the floor, wrote them.
INSERT INTO threads(id,space_number,number) VALUES (1,3,1);
-- At coordination migration 9
INSERT INTO edit_entries(sequence,space_id,repository_id,first,last,thread_id,made_at,record)
    VALUES (1,'work','repo',1,3,1,1795721037,
        '{"blobs":["e69de29bb2d1d6434b8b29ae775ad8c2e48c5391","5716ca5987cbf97d6bb54920bea6adde242d87e6"]}'),
        (2,'work','repo',4,4,NULL,1795721100,'{}');
