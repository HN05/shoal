-- Rows as core migration 407, which handed the table over, wrote them: the
-- details in columns beside the core row.
INSERT INTO spaces(id,name,number) VALUES ('work','worker',3);
INSERT INTO space_items(space_id,relation,kind,url) VALUES ('work','opened','issue','https://forge.example/team/repo/issues/2');
INSERT INTO space_items(space_id,relation,kind,url) VALUES ('work','related','ci','https://forge.example/team/repo/actions/runs/3');
INSERT INTO space_item_details(space_id,relation,kind,url,title,created_at)
    VALUES ('work','opened','issue','https://forge.example/team/repo/issues/2','Follow-up',1700000000);
INSERT INTO space_item_details(space_id,relation,kind,url,created_at)
    VALUES ('work','related','ci','https://forge.example/team/repo/actions/runs/3',1700000100);
