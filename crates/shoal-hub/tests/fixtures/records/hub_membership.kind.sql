-- Rows as v0.26.1, the floor, wrote them.
BEGIN;
INSERT INTO hub_membership(id,url,connect,revoked,record) VALUES (1,'https://hub.example.com',NULL,0,'{"member":"laptop","number":2,"name":"laptop","joined_at":1,"key":"305102","hub_key":"AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA","name_link":4,"name_revision":3}');
COMMIT;
-- In another database:
BEGIN;
INSERT INTO hub_membership(id,url,connect,revoked,record) VALUES (1,NULL,'["ssh","hub","shoal","hub","relay"]',1,'{"member":"desk","number":0,"name":"desk","joined_at":1,"key":"00","hub_key":"AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA","name_link":null,"name_revision":0}');
COMMIT;
-- In another database:
BEGIN;
INSERT INTO hub_membership(id,url,connect,revoked,record) VALUES (1,'https://hub.example.com',NULL,0,'{"member":"studio","number":2,"name":"laptop","joined_at":1,"key":"305102","hub_key":"AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA","name_link":4,"name_revision":3,"hub_restarting_since":5}');
COMMIT;
