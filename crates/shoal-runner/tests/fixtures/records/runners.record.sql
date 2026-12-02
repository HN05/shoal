-- Rows as v0.21.0, the floor, wrote them: the registration's fields in
-- columns.
INSERT INTO repositories(id,path,source,last_used,name) VALUES ('repo','/repo','/repo',0,'repo');
INSERT INTO repositories(id,path,source,last_used,name) VALUES ('other','/other','/other',0,'other');
INSERT INTO runners(repository_id,forge_repository,forge_id,uuid,token) VALUES ('repo','https://forge.example/team/repo',5,'runner-uuid','runner-token');
INSERT INTO runners(repository_id,forge_repository) VALUES ('other','https://github.example/team/repo');
