-- The system space, below space 0, holds the work the machine starts by
-- itself. It has no number, repository or agent, and lists leave it out.
INSERT INTO spaces(id,number,record)
    VALUES ('00000000-0000-0000-0000-000000000001',NULL,
        '{"name":"system","mode":"system","created_at":0,"hidden":true}');
INSERT INTO space_parents(space_id,parent_id)
    VALUES ('00000000-0000-0000-0000-000000000001','00000000-0000-0000-0000-000000000000');
