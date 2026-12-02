-- Rows as core migration 406, which made the table, left them:
-- each outcome holds its kind in a column and what else it says here.
INSERT INTO threads(id,space_number,number) VALUES (1,3,1), (2,3,2), (3,3,3);
INSERT INTO thread_states(id,space_id,space_number,number,kind,name,created_at,opener,holder_id,outcome,outcome_details,resolved_by,resolved_at)
    VALUES (1,'work',3,1,'review','Finding',1,'shoal','work','false-positive','{"reason":"the caller checks"}','space',2);
INSERT INTO thread_states(id,space_id,space_number,number,kind,name,created_at,opener,holder_id,outcome,outcome_details,resolved_by,resolved_at)
    VALUES (2,'work',3,2,'review','Finding',1,'shoal','work','deferred','{"issue":"#12"}','space',2);
INSERT INTO thread_states(id,space_id,space_number,number,kind,name,created_at,opener,holder_id,outcome,outcome_details,resolved_by,resolved_at)
    VALUES (3,'work',3,3,'review','Finding',1,'shoal','work','duplicate','{"of":{"item":2,"number":"3.2","space_number":3}}','space',2);
INSERT INTO threads(id,space_number,number) VALUES (4,3,4), (5,3,5);
INSERT INTO thread_states(id,space_id,space_number,number,kind,name,created_at,opener,holder_id,outcome,cause,resolved_by,resolved_at)
    VALUES (4,'work',3,4,'question','Which?',1,'space','work','closed','completion','shoal',2),
        (5,'work',3,5,'question','Which?',1,'space','work','closed','removal','shoal',2);
