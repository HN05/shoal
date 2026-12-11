-- The kind came with no migration: its records are log entries, as the
-- store appends them: MessagePack, uncompressed.
INSERT INTO log(at,class,kind,key,compressed,body) VALUES (1,'state','hub_pool_job_bounds','["https://forge.example/team/repo/actions/runs/7","rust"]',0,X'84A372756ED92E68747470733A2F2F666F7267652E6578616D706C652F7465616D2F7265706F2F616374696F6E732F72756E732F37A46E616D65A472757374A56279746573CF0000000300000000AA73746F707065645F6174CE6553F100');
