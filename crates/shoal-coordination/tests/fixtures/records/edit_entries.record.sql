-- Rows as coordination migration 9, which made the table, left them.
INSERT INTO edit_entries(sequence,space_id,repository_id,first,last,made_at,record)
    VALUES (1,'work','repo',1,3,1795721037,
        '{"blobs":["e69de29bb2d1d6434b8b29ae775ad8c2e48c5391","5716ca5987cbf97d6bb54920bea6adde242d87e6"]}'),
        (2,'work','repo',4,4,1795721100,'{}');
