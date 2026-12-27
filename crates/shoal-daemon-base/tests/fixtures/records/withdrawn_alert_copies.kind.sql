-- At daemon-base migration 23, from which a machine keeps the copies withdrawn
-- there, as a log entry the store appends: MessagePack, uncompressed.
INSERT INTO log(at,class,kind,key,compressed,body) VALUES (1,'state','withdrawn_alert_copies','laptop:7',0,X'82A864656C6976657279A86C6170746F703A37AC77697468647261776E5F617405');
