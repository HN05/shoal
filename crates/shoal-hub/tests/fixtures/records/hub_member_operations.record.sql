-- Rows as hub migration 19, which made the table, wrote them: a space's
-- package sends, with changes the hub's package lacked or none.
INSERT INTO spaces(id,record) VALUES ('fix','{}'),('plan','{}');
INSERT INTO hub_member_operations(subject,kind,state,record)
    VALUES ('fix','package','changed','{"sent":"state-1","tried_at":1700000000,"unsent_since":1700000060}');
INSERT INTO hub_member_operations(subject,kind,state,record)
    VALUES ('plan','package','current','{}');
-- At hub migration 21, as a hand-over that began wrote it:
INSERT INTO spaces(id,record) VALUES ('talk','{}');
INSERT INTO hub_member_operations(subject,kind,state,record)
    VALUES ('talk','handover','unconfirmed','{"began_at":1700000000}');
