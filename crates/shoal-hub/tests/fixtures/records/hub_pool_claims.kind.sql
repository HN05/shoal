-- Rows as v0.26.1, the floor, wrote them.
INSERT INTO repositories(id,path,name,contribution,record) VALUES ('repo','/repo',NULL,0,'{"source":"/repo","last_used":1,"workspaces_dir":"/","shared_url":null}');
-- At hub migration 24, which makes the table:
INSERT INTO hub_pool_claims(space_id,step) VALUES ('space-1','claimed');
INSERT INTO hub_pool_claims(space_id,step) VALUES ('space-2','recorded');
-- At hub migration 30, which allows a queued job's claim:
INSERT INTO hub_pool_claims(space_id,step) VALUES ('space-3','queued');
-- At hub migration 31, which allows a bid and its repository:
INSERT INTO hub_pool_claims(space_id,step,repository_id) VALUES ('space-0','bidding','repo');
-- At hub migration 49, which records what a claim holds room for, a CI
-- job's bid as the store appends it: MessagePack, uncompressed.
INSERT INTO log(at,class,kind,key,compressed,body) VALUES (1,'state','hub_pool_claims','space-4',0,X'85A873706163655F6964A773706163652D34A473746570A762696464696E67A4776F726B82A46B696E64A36A6F62A66D656D6F7279CE40000000AD7265706F7369746F72795F6964A47265706FA9646973706C61636573C3');
-- A light start's claim, which needed no migration.
INSERT INTO log(at,class,kind,key,compressed,body) VALUES (1,'state','hub_pool_claims','space-5',0,X'85A873706163655F6964A773706163652D35A473746570A7636C61696D6564A4776F726B81A46B696E64AB6C696768745F7374617274AD7265706F7369746F72795F6964A47265706FA9646973706C61636573C2');
