-- A demo's record no longer repeats the name its column holds.
UPDATE demos SET record=json_remove(record,'$.name');
