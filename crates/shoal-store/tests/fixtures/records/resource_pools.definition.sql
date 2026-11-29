-- Rows as v0.21.0, the floor, wrote them:
-- definitions in the shape they have now.
INSERT INTO resource_pools(scope,name,definition) VALUES ('global','pool-0','{"capacity":2,"reason":"Builds share the devices","resources":{"phone":{"approval_lifetime":"workspace","capacity":1,"kind":"rwlock","reason":"A phone","repo":"app","requires_approval":true},"tablet":{"approval_lifetime":"lease","capacity":1,"kind":"semaphore","reason":null,"requires_approval":false}}}');
INSERT INTO resource_pools(scope,name,definition) VALUES ('global','pool-1','{"capacity":1,"reason":null,"resources":{"main-broken":{"approval_lifetime":"lease","capacity":1,"kind":"semaphore","reason":null,"requires_approval":false}}}');
INSERT INTO resource_pools(scope,name,definition) VALUES ('global','pool-2','{"capacity":1,"reason":null,"resources":{"checkout":{"approval_lifetime":"lease","capacity":1,"kind":"repo","reason":null,"requires_approval":false}}}');
