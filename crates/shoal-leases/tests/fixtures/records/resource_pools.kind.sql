-- Rows as v0.26.1, the floor, wrote them.
BEGIN;
INSERT INTO resource_pools(scope,name,definition) VALUES ('global','devices','{"capacity":2,"reason":"Builds share the devices","resources":{"phone":{"approval_lifetime":"workspace","capacity":1,"kind":"rwlock","reason":"A phone","repo":"app","requires_approval":true},"tablet":{"approval_lifetime":"lease","capacity":1,"kind":"semaphore","reason":null,"requires_approval":false}}}');
INSERT INTO resource_pools(scope,name,definition) VALUES ('repo/repo','checkouts','{"capacity":1,"reason":null,"resources":{"app":{"approval_lifetime":"lease","capacity":1,"kind":"repo","reason":null,"repo":"app","requires_approval":false}}}');
COMMIT;
