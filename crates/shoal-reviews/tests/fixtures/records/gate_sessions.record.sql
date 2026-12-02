-- Rows as v0.21.0, the floor, wrote them: the agent, session, last commit
-- and time in columns, and the rules repeating the agent, then listing the
-- instructions and cases.
INSERT INTO spaces(id,kind,name) VALUES ('work','chat','work');
INSERT INTO gate_sessions(space_id,subject,agent,rules,session,seen,updated_at)
    VALUES ('work','subject-0','claude','["claude",["Allow pushes to topic branches"],["A force push"]]','session-0','a1',1);
INSERT INTO gate_sessions(space_id,subject,agent,rules,session,updated_at)
    VALUES ('work','subject-1','claude','["claude",[],[]]','session-1',1);
