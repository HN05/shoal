-- A pull_request trigger that consumes its label keeps each PR it fired for
-- until a pass sees the label gone.
CREATE TABLE trigger_consumptions (
    scope TEXT NOT NULL,
    name TEXT NOT NULL,
    url TEXT NOT NULL,
    record TEXT NOT NULL CHECK (json_valid(record)),
    PRIMARY KEY(scope, name, url)
);
