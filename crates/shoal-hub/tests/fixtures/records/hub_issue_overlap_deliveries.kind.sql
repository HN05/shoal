-- Rows as v0.26.1, the floor, wrote them.
BEGIN;
INSERT INTO hub_issue_overlaps(url,first_id,second_id,told,record) VALUES ('https://forge.example/team/repo/issues/4','space-a','space-b',0,'{"attempt":2,"attempted_at":1700000000}');
INSERT INTO hub_issue_overlap_deliveries(url,first_id,second_id,recipient) VALUES ('https://forge.example/team/repo/issues/4','space-a','space-b','laptop');
COMMIT;
