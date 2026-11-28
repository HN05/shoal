-- Each alert keeps its place in the order its machine recorded alerts in,
-- which lists and follows go by, apart from its number, which a hub may
-- give again. The preparation set each place in the hub's copies of other
-- machines' alerts. A trigger gives each new alert the next place, whoever
-- writes it.
ALTER TABLE alerts ADD COLUMN seq INTEGER;
UPDATE alerts SET seq=id;
CREATE UNIQUE INDEX alerts_by_seq ON alerts(seq);
CREATE TABLE alert_sequence (
    id INTEGER PRIMARY KEY CHECK(id = 1),
    last INTEGER NOT NULL
);
INSERT INTO alert_sequence(id, last) VALUES (1, MAX(
    COALESCE((SELECT seq FROM sqlite_sequence WHERE name='alerts'), 0),
    COALESCE((SELECT MAX(id) FROM alerts), 0)));
CREATE TRIGGER alert_places AFTER INSERT ON alerts BEGIN
    UPDATE alert_sequence SET last=last+1;
    UPDATE alerts SET seq=(SELECT last FROM alert_sequence) WHERE id=NEW.id;
END;
