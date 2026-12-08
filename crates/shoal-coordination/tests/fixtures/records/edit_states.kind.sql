-- Rows as v0.26.1, the floor, wrote them.
INSERT INTO threads(id,space_number,number) VALUES (1,3,1);
-- At coordination migration 9
INSERT INTO edit_states(space_id,number,thread_id,record)
    VALUES ('work',1,1,'{"author":"agent","latest":{"path":"src/main.rs","lines":{"start":7,"end":9},"blob":"5716ca5987cbf97d6bb54920bea6adde242d87e6"},"state":"changed"}'),
        ('work',2,NULL,'{"author":"mixed","latest":{"path":"src/lib.rs","lines":{"start":10,"end":10},"blob":"e69de29bb2d1d6434b8b29ae775ad8c2e48c5391"},"state":"unchanged"}'),
        ('work',3,NULL,'{"author":"others","latest":{"path":"logo.png"},"state":"outdated"}');
