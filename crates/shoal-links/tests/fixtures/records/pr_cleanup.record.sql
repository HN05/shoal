-- Rows as v0.21.0, the floor, wrote them:
-- registrations in the shape they have now.
INSERT INTO spaces(id,kind,name)
    VALUES ('space-0','chat','space-0'),
        ('space-1','chat','space-1'),
        ('space-2','chat','space-2');
INSERT INTO pr_cleanup(space_id,record) VALUES ('space-0','{"error":"the forge could not be reached","head":null,"merged_head":"0123456789abcdef0123456789abcdef01234567","urls":["https://forge.example/team/repo/pulls/12"]}');
INSERT INTO pr_cleanup(space_id,record) VALUES ('space-1','{"error":null,"head":null,"urls":["https://forge.example/team/repo/pulls/13"]}');
INSERT INTO pr_cleanup(space_id,record) VALUES ('space-2','{"error":null,"head":"0123456789abcdef0123456789abcdef01234567"}');
