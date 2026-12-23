# Devices

A local app uses the daemon socket as the user. A remote app signs in through
the [gateway](gateway.md). Only machines can join the hub or sign forwarded
paths. See [device commands](../reference/network.md#devices).

## Who can sign in

`shoal-devices` distinguishes the **client** (a web origin or native app ID)
from the **device** (one installation signed in through it). The user
approves each client before its first sign-in so an arbitrary page cannot
direct tokens to itself. Approval lasts until revoked. Each install gets
its own grant, currently user access, and its own app data.

The hub owns these records and checks tokens for joined machines. A standalone
daemon does both locally. Joining hides the machine's old records for the
duration of membership.

## Tokens

An access token lasts 15 minutes. Renewal leaves earlier access tokens valid
until expiry so concurrent requests can finish. A renewal token works once.
The store keeps token hashes. A per-device key authenticates the device ID
and generation in a renewal token. Verify that tag before treating an old
generation as reuse. Reuse revokes the device, so accepting a forged token
as evidence would let anyone who knew the ID disconnect it.

After 30 days without renewal the device expires. Remove device data in the
same transaction as the device. The expiry sweep also clears orphaned data
and expired access tokens.

## Callers

Only the gateway can vouch for a device. The daemon gives its child a fresh
in-memory credential on startup. Approval, sign-in and renewal require that
credential. Device requests also need an access token and connection key.
Reject a gateway pass alongside a scope token.

Keep the device identity on the caller and in its [cross-machine
vouch](hub.md#vouching-for-callers) so installations behind the same gateway
stay distinct. A connection expires with its token. Only another token for
the same device can extend it.

## Revocation

Revoking a client revokes all its devices. Deleting the records blocks new
requests, but existing connections also need to close. Subscribe to
revocations **before** checking the token to cover a concurrent revocation.
Close the connection if the subscriber falls behind.

The hub tells each connected machine which devices to disconnect or drops
the link if delivery fails. Losing the link closes all connections checked
through that hub. Reconnecting requires a fresh check.
