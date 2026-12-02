-- Rows as core migration 406, which made the table, left them:
-- each value in a column of its own.
INSERT INTO threads(id,space_number,number) VALUES (1,3,1), (2,3,2), (3,3,3);
INSERT INTO thread_states(id,space_id,space_number,number,kind,name,created_at,opener,holder_id)
    VALUES (1,'work',3,1,'question','Which database?',1795721037,'space','work'),
        (2,'work',3,2,'request','Which database?',1795721037,'space','work');
INSERT INTO thread_states(id,space_id,space_number,number,kind,name,created_at,opener,holder_id,
        holder_name,holder_number,opener_id,opener_name,opener_number,resolver_id)
    VALUES (3,'work',3,3,'review','Which database?',1795721037,'space','fix','worker',3,'lead',
        'lead',2,'work');
