// One device connection the gateway relays to its daemon, as
// docs/design/gateway.md (Relay) and docs/design/devices.md (Callers)
// describe it. The gateway writes the device's request with its opening
// access token and the connection's key, then renews the connection under
// that key over connections of its own, with each newer token the app
// sends. The daemon opens the connection once it reads the request, ends it
// once its latest token expires or the device is revoked, and answers each
// renewal: renewed, unknown for a connection it has not opened, has ended
// or another device opened, or refused for a token it does not accept.
//
// The gateway asks one renewal at a time, of the latest token, and asks it
// again after an unknown answer until a newer token replaces it.
module connections {
  // The device's tokens, by the order the app received them; the first
  // opens the connection.
  pure val OWN = Set(1, 2, 3)
  // A token of another device, which an app may send by mistake.
  pure val OTHER = 0
  // The ticks a token lasts.
  pure val LIFETIME = 3
  // The last tick the model reaches.
  pure val HORIZON = 10

  type Ending =
    | AppClosed
    | BinaryAfterUpload
    | DaemonClosed
    // The daemon refused the renewal with this token.
    | RenewalRefused(int)

  type Gateway =
    // The app's WebSocket opened; the gateway has not written its request.
    | Opening
    | Relaying
    | UploadEnded
    | Closed(Ending)

  type Why = Expired | Revoked | HungUp | Replied

  type Daemon =
    // It has not read the request yet.
    | Unopened
    | Open({ deadline: int })
    | Ended(Why)

  type Answer = Renewed | Unknown | Refused

  var now: int
  // The device's tokens the app received so far, each with when it expires.
  var issued: int -> int
  var revoked: bool
  var gateway: Gateway
  // The request is on its way to the daemon.
  var requested: bool
  var daemon: Daemon
  // The newest token the app sent, which the gateway renews with until the
  // daemon renews the connection with it.
  var latest: Set[int]
  // The renewal the gateway asked and has no answer to yet.
  var asked: Set[int]
  // The daemon's answers on their way back.
  var answers: Set[(int, Answer)]

  pure def expiry(tokens: int -> int, token: int, now: int): int =
    if (token == OTHER) now + LIFETIME else tokens.get(token)

  // Whether the daemon accepts `token` as a device's at `now`.
  def accepted(token: int): bool =
    token == OTHER or (issued.keys().contains(token) and now < issued.get(token) and not(revoked))

  action init = all {
    now' = 0,
    issued' = Map(1 -> LIFETIME),
    revoked' = false,
    gateway' = Opening,
    requested' = false,
    daemon' = Unopened,
    latest' = Set(),
    asked' = Set(),
    answers' = Set(),
  }

  action keepRenewals = all { latest' = latest, asked' = asked, answers' = answers }
  action keepTokens = all { now' = now, issued' = issued, revoked' = revoked }

  // The gateway writes the request with the opening token and starts
  // relaying.
  action relay: bool = all {
    gateway == Opening,
    gateway' = Relaying,
    requested' = true,
    daemon' = daemon,
    keepRenewals,
    keepTokens,
  }

  val active = gateway == Relaying or gateway == UploadEnded

  action endUpload: bool = all {
    gateway == Relaying,
    gateway' = UploadEnded,
    requested' = requested,
    daemon' = daemon,
    keepRenewals,
    keepTokens,
  }

  action binaryAfterUpload: bool = all {
    gateway == UploadEnded,
    gateway' = Closed(BinaryAfterUpload),
    requested' = requested,
    daemon' = daemon,
    keepRenewals,
    keepTokens,
  }

  action replyToUpload: bool = all {
    gateway == UploadEnded,
    match daemon {
      | Open(_) => true
      | _ => false
    },
    daemon' = Ended(Replied),
    gateway' = gateway,
    requested' = requested,
    keepRenewals,
    keepTokens,
  }

  // The daemon reads the request: it opens the connection until the opening
  // token expires, or refuses a token it does not accept.
  action daemonOpens: bool = all {
    requested,
    daemon == Unopened,
    daemon' = if (accepted(1)) Open({ deadline: issued.get(1) }) else Ended(Expired),
    requested' = false,
    gateway' = gateway,
    keepRenewals,
    keepTokens,
  }

  // The app renews its tokens and sends the next one on the WebSocket.
  action appRenews: bool = all {
    active,
    not(revoked),
    val received = issued.keys().size() + 1
    all {
      OWN.contains(received),
      issued' = issued.put(received, now + LIFETIME),
      latest' = Set(received),
    },
    now' = now,
    revoked' = revoked,
    gateway' = gateway,
    requested' = requested,
    daemon' = daemon,
    asked' = asked,
    answers' = answers,
  }

  // The app sends another device's token.
  action appSendsOther: bool = all {
    active,
    latest' = Set(OTHER),
    asked' = asked,
    answers' = answers,
    gateway' = gateway,
    requested' = requested,
    daemon' = daemon,
    keepTokens,
  }

  // The gateway asks the daemon to renew with the latest token, when it has
  // no renewal on its way.
  action gatewayAsks: bool = all {
    active,
    asked == Set(),
    answers == Set(),
    latest != Set(),
    asked' = latest,
    latest' = latest,
    answers' = answers,
    gateway' = gateway,
    requested' = requested,
    daemon' = daemon,
    keepTokens,
  }

  // The daemon answers the renewal with `token`.
  action daemonAnswers(token: int): bool = all {
    asked.contains(token),
    val answer = if (not(accepted(token))) Refused
      else if (token == OTHER) Unknown
      else match daemon {
        | Open(_) => Renewed
        | _ => Unknown
      }
    all {
      answers' = answers.union(Set((token, answer))),
      daemon' = match daemon {
        | Open(_) => if (answer == Renewed) Open({ deadline: issued.get(token) }) else daemon
        | _ => daemon
      },
    },
    asked' = Set(),
    latest' = latest,
    gateway' = gateway,
    requested' = requested,
    keepTokens,
  }

  // The gateway hears the daemon's answer: a renewal of its latest token
  // settles it, an unknown one leaves it to ask again, and a refusal ends
  // the relay.
  action gatewayHears(token: int, answer: Answer): bool = all {
    answers.contains((token, answer)),
    answers' = Set(),
    asked' = asked,
    latest' = if (answer == Renewed and latest == Set(token)) Set() else latest,
    gateway' = if (active and answer == Refused) Closed(RenewalRefused(token)) else gateway,
    requested' = requested,
    daemon' = daemon,
    keepTokens,
  }

  // Time passes. The daemon ends a connection whose latest token expired.
  action tick: bool = all {
    now < HORIZON,
    now' = now + 1,
    daemon' = match daemon {
      | Open(open) => if (now + 1 >= open.deadline) Ended(Expired) else daemon
      | _ => daemon
    },
    issued' = issued,
    revoked' = revoked,
    gateway' = gateway,
    requested' = requested,
    keepRenewals,
  }

  // The user revokes the device, which ends its connection.
  action revoke: bool = all {
    not(revoked),
    revoked' = true,
    daemon' = match daemon {
      | Open(_) => Ended(Revoked)
      | _ => daemon
    },
    now' = now,
    issued' = issued,
    gateway' = gateway,
    requested' = requested,
    keepRenewals,
  }

  // The gateway sees the daemon end the connection and closes the relay.
  action gatewaySeesEnd: bool = all {
    active,
    match daemon {
      | Ended(_) => true
      | _ => false
    },
    gateway' = Closed(DaemonClosed),
    requested' = requested,
    daemon' = daemon,
    keepRenewals,
    keepTokens,
  }

  // The app closes its WebSocket.
  action appCloses: bool = all {
    active,
    gateway' = Closed(AppClosed),
    requested' = requested,
    daemon' = daemon,
    keepRenewals,
    keepTokens,
  }

  // The daemon hears the gateway hang up on an open connection.
  action daemonHearsHangUp: bool = all {
    match gateway {
      | Closed(_) => true
      | _ => false
    },
    match daemon {
      | Open(_) => true
      | _ => false
    },
    daemon' = Ended(HungUp),
    gateway' = gateway,
    requested' = requested,
    keepRenewals,
    keepTokens,
  }

  action step = any {
    relay,
    endUpload,
    binaryAfterUpload,
    replyToUpload,
    daemonOpens,
    appRenews,
    appSendsOther,
    gatewayAsks,
    nondet token = oneOf(OWN.union(Set(OTHER)))
    daemonAnswers(token),
    nondet heard = oneOf(answers.union(Set((OTHER, Unknown))))
    gatewayHears(heard._1, heard._2),
    tick,
    revoke,
    gatewaySeesEnd,
    appCloses,
    daemonHearsHangUp,
  }

  // An open connection's latest token has not expired.
  val expiresOnTime = match daemon {
    | Open(open) => now < open.deadline
    | _ => true
  }

  // An open connection lasts until one of its own device's tokens expires,
  // never another device's.
  val ownTokensOnly = match daemon {
    | Open(open) => issued.keys().exists(token => issued.get(token) == open.deadline)
    | _ => true
  }

  // A revoked device has no open connection.
  val revokedIsClosed = match daemon {
    | Open(_) => not(revoked)
    | _ => true
  }

  // A renewal ends the relay only for a token the daemon does not accept:
  // never because it arrived before the daemon opened the connection, or
  // because it was another device's.
  val refusalsOnlyForBadTokens = match gateway {
    | Closed(ending) => match ending {
        | RenewalRefused(token) => token != OTHER and (revoked or now >= issued.get(token))
        | _ => true
      }
    | _ => true
  }

  val invariants = all {
    expiresOnTime,
    ownTokensOnly,
    revokedIsClosed,
    refusalsOnlyForBadTokens,
  }

  run renewalAfterUploadTest = init
    .then(relay)
    .then(daemonOpens)
    .then(endUpload)
    .then(tick)
    .then(appRenews)
    .then(gatewayAsks)
    .then(daemonAnswers(2))
    .then(gatewayHears(2, Renewed))
    .then(tick)
    .then(tick)
    .then(replyToUpload)
    .then(gatewaySeesEnd)
    .expect(all { gateway == Closed(DaemonClosed), daemon == Ended(Replied) })

  // A renewal that reaches the daemon before the request is asked again,
  // and keeps the connection open past the opening token's expiry.
  run renewalBeforeOpeningTest = init
    .then(relay)
    .then(tick)
    .then(appRenews)
    .then(gatewayAsks)
    .then(daemonAnswers(2))
    .then(gatewayHears(2, Unknown))
    .then(daemonOpens)
    .then(gatewayAsks)
    .then(daemonAnswers(2))
    .then(gatewayHears(2, Renewed))
    .then(tick)
    .then(tick)
    .expect(all { now == LIFETIME, gateway == Relaying, daemon == Open({ deadline: LIFETIME + 1 }) })

  // Another device's token renews nothing, and the connection ends when its
  // own token expires.
  run otherDevicesTokenTest = init
    .then(relay)
    .then(daemonOpens)
    .then(appSendsOther)
    .then(gatewayAsks)
    .then(daemonAnswers(OTHER))
    .then(gatewayHears(OTHER, Unknown))
    .then(tick)
    .then(tick)
    .then(tick)
    .expect(all { gateway == Relaying, daemon == Ended(Expired) })
}
