-- Rows as migration 16, which made the table, would write them: an
-- import's claim and a removed record's move.
INSERT INTO removed_spaces(space_id,chat,expires_at,record)
    VALUES ('space-0',1,4102444800,'{}'),('space-1',1,4102444800,'{}');
INSERT INTO removed_space_operations(subject,kind,state,record)
    VALUES ('space-0','import','claiming','{"ticket":"ticket-0"}'),
        ('space-1','move','settling','{"machine":"laptop","member":"machine-1","ticket":"ticket-1"}');
