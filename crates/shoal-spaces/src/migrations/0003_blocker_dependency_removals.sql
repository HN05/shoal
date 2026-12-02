-- The dependencies Shoal wrote for blockers that went, until the forge
-- removes them.
CREATE TABLE blocker_dependency_removals (
    issue TEXT NOT NULL,
    blocker TEXT NOT NULL,
    PRIMARY KEY(issue, blocker)
);
