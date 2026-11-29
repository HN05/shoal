-- Rows as v0.21.0, the floor, wrote them:
-- files in the shape they have now.
INSERT INTO alerts(created_at,kind,sender,message,relayed_files)
    VALUES (1,'message','shoal','Report attached','[{"id":3,"machine":"laptop","name":"report.md","space":"work","title":"Findings"},{"id":4,"name":"chart.png","path":"/state/files/4","space":"work"}]');
INSERT INTO alerts(created_at,kind,sender,message,relayed_files)
    VALUES (1,'message','shoal','Report attached','[]');
