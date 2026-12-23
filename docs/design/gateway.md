# Gateway

An app without a local daemon connects through `shoal-gateway`. The
gateway authenticates the app and relays requests to its own daemon.
That daemon already routes requests across the network, so the gateway
needs neither hub membership nor a second routing implementation.
[Devices](devices.md) describes the credentials the daemon owns.

## The process

Keep the public listener in a child process. The daemon passes the
[settings](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#gateway),
resolved client secret and a credential scoped to this daemon run over
standard input. EOF ends the child so it cannot outlive that credential.

Without an explicit issuer, the registered repositories must share one
forge origin. Contributed repositories do not count. If the daemon cannot
infer an issuer it alerts the user and leaves the gateway down.

A settings change replaces just the gateway. Repeated quick exits delay
relaunch. A restart interrupts connections and loses sign-ins in progress,
but approved clients and devices survive.

## Sign-in

An app signs in with OAuth's authorization code flow with PKCE. The gateway
signs the person in with its OpenID Connect provider meanwhile.

1. The app opens `/authorize` in a popup or a web authentication session,
   naming its client, where to return, its `S256` challenge, its `state` and
   its device's name.
2. The gateway sends the browser to the provider, as a confidential client
   with its own state and PKCE. It reads the account from the provider's
   userinfo, as `preferred_username`.
3. The gateway refuses an account outside `accounts`.
4. A client the daemon has not recorded gets one more page: "Allow
   `quay.example.com` to act as you in Shoal?". Approval records the client,
   and later sign-ins from it ask nothing. A denial ends the sign-in and
   records nothing.
5. The gateway returns a code to the app, which lasts a minute and works
   once. The app exchanges it at `/token` with its verifier for its device's
   access and renewal tokens. The daemon creates the device then. The app
   renews its tokens at `/token` with its renewal token.

A sign-in returns only to an address its client owns: a URL of the web
client's origin, or a URL whose scheme is the native app's ID. Otherwise a
page could start a sign-in that names an approved client and receive its
code. A failure before the gateway trusts the return address shows a page.
Any later one returns to the app with OAuth's error. The approval page
refuses to be framed, so no other page can trick a click on it.

## Relay

Each `/relay` WebSocket replaces one local socket. The app sends an access
token as text, then the request in binary messages. The gateway reads the
first [frame](daemon.md#frames), strips any supplied scope token or pass
and adds its own credential, the access token and a connection key.
Otherwise an app could choose its own authority.

Forward subsequent bytes in order. WebSocket boundaries need not match
frames and an attach can switch to raw bytes. An empty binary message
ends the upload. Drain preceding bytes and close only the socket's write
half so an import can see EOF and still reply. Reject premature EOF and
any further binary upload.

The app can still send fresh access tokens as text. The daemon checks
the connection key and device on renewal and closes on expiry or
[revocation](devices.md#revocation). See
[connections.qnt](../../crates/shoal-gateway/specs/connections.qnt) for
the races between renewal, upload completion and disconnect.

## The client side

`shoal-client` offers the same requests, listings and streams over either
transport. Operations tied to the local host, such as forwarding a demo
port, still require the local socket.

The client generates the verifier and state, checks the redirect and
returned state, then exchanges the code. Tokens stay on the device.
Browser tabs share them through IndexedDB and Apple apps use the Keychain.

**Serialize renewal across instances of the app.** Reusing a renewal
token revokes the device. Take the keeper's lock, reread stored tokens
and use any newer pair before attempting a renewal. Run renewal to
completion even if the requesting task exits. Save the rotated pair
immediately and send the new access token to open relays.

If saving fails, the renewing instance can still use its new tokens.
It must remember which token it spent so it never loads that old pair
again. Another instance or a restart can lose this knowledge and force
a new sign-in. [renewal.qnt](../../crates/shoal-client/specs/renewal.qnt)
models this failure.

Retry transient failures with increasing delays. Forget the tokens and
notify the app when the endpoint rejects renewal or a refused request
cannot renew. Explicit sign-out revokes the device.

## Origins

The relay and token endpoint accept browser requests only from approved
origins. Native clients may omit the origin. Sign-in pages must allow
new origins so the user can approve them.
