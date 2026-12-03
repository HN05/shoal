-- Rows as hub migration 20, which made the table, wrote them: a space's
-- kept package, with the start that continues it and the workspace it
-- runs within or without them.
INSERT INTO hub_members(id,kind,public_key,record) VALUES ('laptop','machine','key-laptop','{"name":"laptop","joined_at":1}');
INSERT INTO hub_spaces(space_id,member_id,summary,record)
    VALUES ('space-0','laptop','{"message":{}}','{"number":1,"reported_at":1}'),
        ('space-1','laptop','{"message":{}}','{"number":2,"reported_at":1}'),
        ('space-2','laptop','{"message":{}}','{"number":3,"reported_at":1}');
INSERT INTO hub_directory_operations(subject,kind,state,record)
    VALUES ('space-0','package','kept','{"member":"laptop","built_at":1700000000,"size":4096,"kept_at":1700000060}');
INSERT INTO hub_directory_operations(subject,kind,state,record)
    VALUES ('space-1','package','handed_over','{"member":"laptop","built_at":1700000000,"size":4096,"kept_at":1700000060,"within":"space-0","start":{"release":"0.22.1","message":{"name":"repo"}}}');
INSERT INTO hub_directory_operations(subject,kind,state,record)
    VALUES ('space-2','package','kept','{"member":"laptop","built_at":1700000000,"size":4096,"kept_at":1700000060,"start":{"message":{"name":"repo"}}}');
