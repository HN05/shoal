-- Rows as v0.21.0, the floor, wrote them: the membership's fields in
-- columns.
INSERT INTO hub_membership(id,member_id,name,private_key,hub_key,url,joined_at) VALUES (1,'laptop','laptop',x'305102','AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA','https://hub.example.com',1);
-- At core migration 378, which keeps the link and revision of its name:
UPDATE hub_membership SET number=2, name_link=4, name_revision=3 WHERE id=1;
