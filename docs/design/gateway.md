# Gateway

This file covers `shoal-gateway`: the process through which apps without a
daemon, such as a web app or a phone's, sign in and reach Shoal.
[Devices](devices.md) covers the clients and devices it signs in and their
tokens. The [configuration reference](../../crates/shoal-cli/src/cli/commands/configuration/reference.md#gateway)
describes `[machine.gateway]`.

## The process

The gateway faces the internet, so it never runs inside the daemon. The
daemon starts it as a child process, `shoal internal gateway`, while
`[machine.gateway]` enables it.

- The daemon writes the gateway's startup to its standard input as one
  frame: the credential of this daemon run and the settings, with the
  client secret read. It keeps the input open, and the gateway exits once it
  closes. So a gateway never outlives the daemon run whose credential it
  holds.
- The daemon restarts a gateway that exits: at once after a run of a minute
  or more, and otherwise after a delay that grows with each quick exit.
- A `shoal config reload` that changes the gateway's settings stops it and
  starts it with the new ones. A reload that leaves them as they were leaves
  the gateway running. Restarting the gateway touches no agent.
- The issuer defaults to the web origin of the forge the registered
  repositories share. Repositories the user contributes to do not count.
  Without one such forge, the daemon starts no gateway and alerts the user.

The gateway is a client of its own daemon's socket, through `shoal-client`.
It never pairs with the hub. A daemon sees every machine's records and
forwards requests to them, so any machine's gateway serves the whole network.
A server that only faces the internet runs a daemon joined as a machine,
which registers no repository and so gets no starts.

A gateway keeps nothing: a restart loses only the sign-ins under way, which
the app starts again. A machine runs at most one gateway, and a network any
number.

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

An app opens a WebSocket at `/relay` for each connection it would open to
the local socket.

- The app sends its access token first, as text. Nonempty binary messages
  carry the socket bytes in order in each direction. Their boundaries need
  not match the socket's [frames](daemon.md#frames). A terminal attachment
  or a demo's stream can switch to raw bytes after the first reply.
- The gateway reads the app's first frame, its request, and passes it to
  the daemon with its pass: its credential, the device's access token and a
  key it gives the connection. It drops any scope token or pass the app
  wrote. It then passes the bytes on both ways, as they come.
- An empty binary message from the app ends its upload. The gateway shuts
  down the socket's write half after forwarding all preceding bytes. The
  daemon can then read EOF and reply, as it does for a streamed package
  import. The WebSocket stays open for replies and token renewals. The
  gateway closes it if the upload ends before the request is complete or
  the app sends another binary message after ending the upload.
- The daemon closes the connection once the access token expires. The app
  renews its tokens and sends the new access token as text on the same
  WebSocket. The gateway asks the daemon to renew the connection's key with
  it, which the daemon refuses for another device's token.
- The daemon also closes the connection once the device or its client is
  revoked, as [Revocation](devices.md#revocation) says.

### The spec

`crates/shoal-gateway/specs/connections.qnt` models one relayed connection
across the gateway and the daemon. It covers the request, upload completion,
the daemon's reply, the app's newer tokens and another device's, renewals
and their answers, expiry, revocation and hang-ups. The invariants require
an open connection to have an unexpired token from its own device.
Revoking the device closes the connection. A renewal can end the relay
only if the daemon rejects the token.

## The client side

An app reaches the gateway through `shoal-client`, with the interface it uses
on the local socket. A caller of `shoal-client` names where its connections go:
the socket of the daemon on its machine, or a gateway with a device's tokens.
The requests, the pages of a listing and the handles that follow a stream are
the same over both. What needs the daemon's own machine, such as an
execution's socket, a demo's forwarded port or a contribution's hold, stays
with the socket.

- **Tokens stay on the client.** A web app's host serves only static files and
  never sees a token. The app keeps its device's tokens through a callback: a
  browser in its origin's IndexedDB, an Apple app in the Keychain. Instances
  of the app, such as a browser's tabs, share the device. The keeper runs each
  renewal while no other instance renews, as a Web Lock does in a browser,
  since a renewal token presented twice revokes the device. Inside it, the
  client reads the kept tokens again and takes newer ones another instance
  kept, unless they hold a renewal token it spent itself and could not keep
  the tokens after. Tokens an instance could not keep reach no other
  instance, so a keeper that fails can still sign the app out.
- **Renewal.** The client renews the access token two minutes before it
  expires and keeps the new renewal token at once. A renewal runs to its end
  in a task of its own, and the tokens it got serve even when keeping them
  failed, since the renewal token before them no longer works. A connection
  that outlives its token gets each new access token sent on its WebSocket,
  so the daemon keeps it open. A renewal that fails without signing the
  device out is asked again after growing delays, and a token endpoint that
  does not answer within 30 seconds fails it. A connection that cannot reach
  the gateway fails as one that cannot reach the local daemon does, so a
  follower waits for the gateway as it waits for a restarting daemon.
- **Sign-out.** When the token endpoint refuses the renewal token, or the
  daemon refuses a request's token and a renewal then fails, the device is
  gone: the client forgets its tokens and tells the app, which signs in
  again. An app's own sign-out revokes its device the same way.
- **Sign-in.** The client's helper runs the flow above. It draws the PKCE
  verifier and `state`, starts the sign-in, checks that the sign-in returned
  to the app's redirect with the same `state`, and exchanges the code.
  Callbacks show the pages: a popup that posts its final address back in a
  browser, the system's web authentication session, which returns through a
  universal link, on Apple platforms.
- **wasm32.** The gateway transport and the helper build for
  `wasm32-unknown-unknown`, over the browser's `fetch` and WebSocket, for the
  web client. A native app uses the HTTP client and the TLS settings every
  Shoal process uses. The relay follows the same proxy settings and
  exemptions as the token endpoint. The HTTP client keeps a separate
  HTTP/1.1 pool for upgrades so TLS cannot negotiate HTTP/2 for them.

### The client's spec

`crates/shoal-client/specs/renewal.qnt` models the renewals of one device by
the instances of an app that share it: the keeper's exclusion, its loads,
the gateway's rotation of the renewal token, keeps that fail and instances
that restart. Its invariants keep one instance renewing at a time, and
revoke the device only for a spent token that its instance could not know
of: one another instance could not keep, or one lost in a restart.

## Origins

The token endpoint and the relay allow the origins of approved clients, and
refuse a request from any other origin. A native app sends no origin. The
sign-in pages take any origin, since a client is approved there.

The gateway serves content only through the relay, so none of its own
responses carries caching headers.
