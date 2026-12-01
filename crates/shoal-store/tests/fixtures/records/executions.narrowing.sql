-- Rows as v0.21.0, the floor, wrote them:
-- narrowings in the shape they have now.
INSERT INTO spaces(id,kind,name) VALUES ('work','chat','work');
INSERT INTO executions(id,space_id,state,narrowing) VALUES ('run-0','work','running','{"merge":"gate","push":"propose"}');
