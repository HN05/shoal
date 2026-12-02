-- The dependencies Shoal wrote for blockers that went, until the forge
-- removes them, and those Shoal is writing, until it records the forge's
-- answer.
CREATE TABLE blocker_dependency_removals (
    issue TEXT NOT NULL,
    blocker TEXT NOT NULL,
    started INTEGER NOT NULL DEFAULT 0 CHECK(started IN (0, 1)),
    PRIMARY KEY(issue, blocker)
);

CREATE TABLE blocker_dependency_writes (
    issue TEXT NOT NULL,
    blocker TEXT NOT NULL,
    PRIMARY KEY(issue, blocker)
);
