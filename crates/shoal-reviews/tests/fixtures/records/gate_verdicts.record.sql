-- Rows as v0.21.0, the floor, wrote them: the reason and time in columns.
INSERT INTO spaces(id,kind,name) VALUES ('work','chat','work');
INSERT INTO gate_verdicts(space_id,action,verdict,reason,created_at)
    VALUES ('work','push a1','deny','A force push needs the user',1);
