-- The kind came with no migration: its records are log entries, as the
-- store appends them: MessagePack, uncompressed.
INSERT INTO log(at,class,kind,key,compressed,body) VALUES (1,'state','device_clients','https://quay.example.com',0,X'83A26964B868747470733A2F2F717561792E6578616D706C652E636F6DAB617070726F7665645F6279A4484E3035AB617070726F7665645F617401');
INSERT INTO log(at,class,kind,key,compressed,body) VALUES (1,'state','device_clients','com.example.quay',0,X'83A26964B0636F6D2E6578616D706C652E71756179AB617070726F7665645F6279A4484E3035AB617070726F7665645F617402');
