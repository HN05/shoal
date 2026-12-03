-- Space 0, which stands for the user, is hidden: lists leave it out by its
-- record, as they leave out every hidden space.
UPDATE spaces SET record=json_set(record,'$.hidden',json('true'))
    WHERE id='00000000-0000-0000-0000-000000000000';
