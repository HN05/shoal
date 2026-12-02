-- Rows as v0.21.0, the floor, wrote them: without a revision, which core
-- migration 348 gave each copy as its ID.
INSERT INTO hub_user_alerts(member_id,id,alert) VALUES ('laptop',1,'{"name":"repo"}');
-- At core migration 348, which keeps the revision in a column:
INSERT INTO hub_user_alerts(member_id,id,alert,seq) VALUES ('laptop',2,'{"name":"repo"}',5);
