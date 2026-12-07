-- The table came with hub migration 29, beside the pool row it keys.
-- At hub migration 29, which makes the table:
INSERT INTO hub_pool(space_id,number,record,task) VALUES ('space-0',1,'{"pooled_at":1700000000}','{"message":{}}');
INSERT INTO hub_pool(space_id,number,record,task) VALUES ('space-1',2,'{"pooled_at":1700000000}','{"message":{}}');
INSERT INTO hub_pool(space_id,number,record,task) VALUES ('space-2',3,'{"pooled_at":1700000000}','{"message":{}}');
INSERT INTO hub_pool_jobs(space_id,origin,handle,record) VALUES ('space-0','forge.example/team/repo','h0','{"last_seen":1700000000,"links":{"laptop":{"polled_at":1700000000}}}');
INSERT INTO hub_pool_jobs(space_id,origin,handle,record) VALUES ('space-1','forge.example/team/repo','h1','{"last_seen":1700000000,"recorded_at":1700000010,"links":{"desk":{"polled_at":1700000005,"spaces":["work"]}}}');
INSERT INTO hub_pool_jobs(space_id,origin,handle,record) VALUES ('space-2','forge.example/team/repo','h2','{"last_seen":1700000000}');
