-- Rows as v0.21.0, the floor, wrote them:
-- processes in the shape they have now.
INSERT INTO spaces(id,kind,name) VALUES ('work','chat','work');
INSERT INTO executions(id,space_id,state,wrapper)
    VALUES ('run-0','work','running','{"birth":"Sat Nov 28 10:00:00 2026","pid":123}');
INSERT INTO executions(id,space_id,state,wrapper)
    VALUES ('run-1','work','running','{"birth":"Sat Nov 28 10:00:01 2026","pid":456,"unique":{"boot":"b1","id":9}}');
