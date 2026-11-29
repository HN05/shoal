-- What the hub keeps as a machine sent it records the release that wrote
-- it. Rows written before carry none, which every release refuses as an
-- earlier release's.
UPDATE hub_outbox SET call=json_object('message',json(call));
UPDATE hub_queue SET call=json_object('message',json(call));
UPDATE hub_packages SET start=json_object('message',json(start)) WHERE start IS NOT NULL;
UPDATE hub_repositories SET summary=json_object('message',json(summary));
UPDATE hub_spaces SET summary=json_object('message',json(summary));
UPDATE hub_space_copies SET summary=json_object('message',json(summary));
UPDATE hub_user_alerts SET alert=json_object('message',json(alert));
