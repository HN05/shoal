# Devices

This file covers `shoal-devices`: the clients and devices that reach Shoal
through a gateway, their tokens, and how the daemon checks them.
[Network](../reference/network.md#devices) says what the commands do.

## Where apps connect

An app on a machine with Shoal connects to the local daemon's socket as the
user, as the CLI does. It is that machine's caller, not a device. Any other
app, such as one in a browser or on a phone, connects through a gateway. Its
install is a device.

Only machines join the hub. A pairing code admits no device, and path
forwarding takes only a machine's signature.

## Clients and devices

A **client** is a web origin, such as `https://quay.example.com`, or a native
app's ID, such as `com.example.quay`. Its record holds who approved it and
when. A client never expires. The user approves a new client in its first
sign-in, and later sign-ins from it ask nothing. Without that step, any page
could start a sign-in that sends tokens to itself.

A **device** is one app install signed in through a client. It has an ID,
but no number or selector, since the user rarely names one. Its record holds
its client, the account it signed in as, its grant, the name its app gave it
at sign-in, when it was last used and the hash of its current renewal token.
The grant is always "acts as the user" for now. It is a closed set, so a
narrower grant, an API key or OAuth's device flow can later make devices that
the same code checks.

The hub keeps the clients and devices, or the local daemon when it joined no
hub, as it keeps the app store's [shared entries](apps.md#entries-and-the-hub).
A machine that joins a hub keeps the records it held before, out of reach
while it is a member.

What Shoal keeps for one device, such as its own app store entries, is keyed
by the device's ID, and goes with the device in the transaction that removes
it. The sweep that removes expired devices also removes what is kept of any
device the records lack, such as the own entries of a device a pairing code
once joined.

## Tokens

- **An access token** lasts 15 minutes. The gateway presents it with each
  request it relays for the device. The store keeps its hash with its expiry,
  so a renewal leaves the access token before it valid until it expires.
- **A renewal token** gives the device its next tokens, and each renewal
  replaces it. A renewal token used twice revokes its device: one of the two
  users stole it.
- **A device that does not renew for 30 days** is removed, with what Shoal
  keeps for it. The daemon removes expired devices and access tokens in a
  sweep.

The lifetimes are fixed in code, since tuning them buys nothing. The store
keeps a token's hash, never the token, so its state directory signs nobody in.

A renewal token names its device and generation, and carries a tag: an HMAC
under a key the device's record keeps. The tag proves that Shoal issued the
token. So an earlier generation that comes back is a reuse, which revokes the
device, while a forged token revokes nothing, whoever knows the device's ID.

## Callers

The [gateway](gateway.md) runs as the daemon's child. It is the only caller
that vouches for a device.

- The daemon makes a credential at startup and gives it to the gateway. It
  lives only in the daemon's memory, so a restart makes a new one.
- A request may carry a gateway pass: that credential, and for a device's
  request the device's access token and the gateway's key for the
  connection. The daemon refuses a pass whose credential is not its
  gateway's, and a pass beside a scope token.
- The gateway's own requests, such as approving a client, signing a device
  in, renewing its tokens and renewing a connection, need the credential and
  no access token. Every other caller is refused them.
- A device's connection lasts until its access token expires. The gateway
  renews it under its key with the device's next access token, which the
  daemon refuses for another device's token.

A device's request acts as the user, through a `Caller` that carries the
device. A request that crosses machines carries the device in its
[vouch](hub.md#vouching-for-callers). So two devices behind one gateway are
two devices to Shoal, each with its own records.

On a machine that joined a hub, the daemon asks the hub to check a device's
access token and to answer the gateway's requests, over its link.

## Revocation

Revoking a device, or a client with its devices, removes their records at
once, so their tokens are refused. It also closes their open connections:

- Each connection of a device watches the revocations from before its token
  was checked, so none slips between the two.
- The hub tells each connected machine which devices went, and that machine
  closes their connections. A machine the hub cannot tell loses its link.
- A machine whose link to the hub drops closes the connections of the devices
  it checked through the hub. It cannot hear a revocation while the link is
  down, and the device checks its token again on its next connection.
