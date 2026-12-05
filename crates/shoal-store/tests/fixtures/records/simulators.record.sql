-- Rows as v0.26.1, the floor, wrote them.
BEGIN;
INSERT INTO simulators(id,state,workspace_id,last_workspace_id,record) VALUES ('sim-0','leased','work','work','{"acquirer":{"kind":"agent","space_id":"work"},"device":"phone","error":"boot failed","installed_apps":2,"last_used":42,"lease_name":"default","reason":"first launch","runtime":"ios","udid":"U"}');
INSERT INTO simulators(id,state,workspace_id,last_workspace_id,record) VALUES ('sim-1','idle',NULL,'work','{"acquirer":{"kind":"user"},"device":"tablet","error":null,"installed_apps":null,"last_used":7,"lease_name":null,"reason":null,"runtime":"ios","udid":null}');
INSERT INTO simulators(id,state,workspace_id,last_workspace_id,record) VALUES ('sim-2','idle',NULL,'work','{"acquirer":{"execution_id":"run","kind":"demo"},"device":"phone","error":null,"installed_apps":0,"last_used":9,"lease_name":"app","reason":null,"runtime":"ios","udid":"V"}');
COMMIT;
