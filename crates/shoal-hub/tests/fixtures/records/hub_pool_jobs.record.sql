-- The table came with hub migration 29, beside the pool row it keys.
-- At hub migration 29, which makes the table:
INSERT INTO hub_pool(space_id,number,record,task) VALUES ('space-0',1,'{"pooled_at":1700000000}','{"message":{}}');
INSERT INTO hub_pool(space_id,number,record,task) VALUES ('space-1',2,'{"pooled_at":1700000000}','{"message":{}}');
INSERT INTO hub_pool(space_id,number,record,task) VALUES ('space-2',3,'{"pooled_at":1700000000}','{"message":{}}');
INSERT INTO hub_pool_jobs(space_id,origin,handle,record) VALUES ('space-0','forge.example/team/repo','h0','{"seen_in":1,"links":{"laptop":{}}}');
INSERT INTO hub_pool_jobs(space_id,origin,handle,record) VALUES ('space-1','forge.example/team/repo','h1','{"seen_in":2,"recorded_in":3,"links":{"desk":{"polled_after":2,"spaces":["work"]}}}');
INSERT INTO hub_pool_jobs(space_id,origin,handle,record) VALUES ('space-2','forge.example/team/repo','h2','{"seen_in":1}');
