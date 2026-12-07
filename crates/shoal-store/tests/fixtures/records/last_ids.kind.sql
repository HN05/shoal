-- The kind came with core migration 453, which a subsystem's migration
-- fills with a log entry as kind_ids::moved appends it: MessagePack,
-- uncompressed.
-- At core migration 453:
INSERT INTO log(at,class,kind,key,compressed,body) VALUES (1,'state','last_ids','hub_member_operations',0,X'82A46B696E64B56875625F6D656D6265725F6F7065726174696F6E73A269640C');
