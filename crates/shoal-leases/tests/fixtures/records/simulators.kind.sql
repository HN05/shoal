-- Rows as v0.26.1, the floor, wrote them.
BEGIN;
INSERT INTO simulators(id,state,workspace_id,last_workspace_id,record) VALUES ('sim-0','leased','work',NULL,'{"udid":"U","device":"phone","runtime":"ios","lease_name":"default","reason":"first launch","last_used":42,"error":"boot failed","installed_apps":2,"acquirer":{"kind":"agent","space_id":"work"}}');
INSERT INTO simulators(id,state,workspace_id,last_workspace_id,record) VALUES ('sim-1','idle',NULL,'work','{"udid":null,"device":"tablet","runtime":"ios","lease_name":null,"reason":null,"last_used":7,"error":null,"installed_apps":null,"acquirer":{"kind":"user"}}');
INSERT INTO simulators(id,state,workspace_id,last_workspace_id,record) VALUES ('sim-2','booting','work',NULL,'{"udid":"V","device":"phone","runtime":"ios","lease_name":"app","reason":null,"last_used":9,"error":null,"installed_apps":0,"acquirer":{"kind":"demo","execution_id":"run"}}');
INSERT INTO simulators(id,state,workspace_id,last_workspace_id,record) VALUES ('sim-3','creating','work',NULL,'{"udid":null,"device":"phone","runtime":"ios","lease_name":"default","reason":null,"last_used":10,"error":null,"installed_apps":null,"acquirer":{"kind":"user"}}');
INSERT INTO simulators(id,state,workspace_id,last_workspace_id,record) VALUES ('sim-4','failed','work',NULL,'{"udid":"W","device":"phone","runtime":"ios","lease_name":"default","reason":null,"last_used":11,"error":"boot failed","installed_apps":null,"acquirer":{"kind":"user"}}');
COMMIT;
