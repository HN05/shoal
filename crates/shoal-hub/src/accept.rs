use std::{sync::Arc, time::Duration};

use anyhow::{Context as _, Result, bail};
use serde_json::Value;
use shoal_ids::member_ids::MemberId;
use shoal_protocol::hub::{
    ExchangeKey, Mac, Member, PublicKey, Signature,
    link::{Frame, Hello, Intent, Joining, Refusal, RefusalReason, Signer, Transcript},
};
use tokio::sync::OwnedRwLockReadGuard;

use super::{
    identity::{nonce, verify},
    links::Registration,
    members::{self, record::OpenLink},
    pairing, presence,
    sealing::Exchange,
    session::{self, End, Side},
    shown,
    transport::Channel,
};
use crate::{Hub, daemon::Daemon, log, time::UnixTime};
pub(crate) use versions::RefusalAlerts;
use versions::{ReleaseRefused, same_release};

const PROOF_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Over {
    /// The daemon's socket, which only the user's own processes reach, here
    /// or through a command such as `ssh`.
    Socket,
    /// The listener, which anyone who reaches its address does.
    Listener,
}

struct Admitted<'a> {
    member: Member,
    version: String,
    registration: Registration<'a>,
}

impl Hub {
    /// From the member's proof until its welcome or refusal is
    /// written, admission holds a daemon operation, so an update never exits
    /// partway; the handshake before it, which waits on the member, holds
    /// none, and nor does the link it then serves.
    pub(super) async fn accept_member(
        self: &Arc<Self>,
        daemon: &Arc<dyn Daemon>,
        mut channel: Channel,
        protocol: u32,
        opening: Value,
        over: Over,
    ) {
        let proven = match self
            .handshake(&**daemon, &mut channel, protocol, opening)
            .await
        {
            Ok(Ok(proven)) => proven,
            Ok(Err(Unproven::Refused(refusal))) => {
                let operation = self.gates.operation_unless_exiting().await;
                return self.refuse(channel, refusal, operation).await;
            }
            Ok(Err(Unproven::OtherRelease(refused))) => {
                return self.refuse_release(channel, refused).await;
            }
            Err(error) => return log_failed(&error),
        };
        let Some(operation) = self.gates.operation_unless_exiting().await else {
            return self.refuse(channel, restarting(), None).await;
        };
        match self.admit(&**daemon, &mut channel, proven, over).await {
            Ok(Ok(admitted)) => {
                drop(operation);
                self.serve_member(daemon, channel, admitted).await
            }
            Ok(Err(refusal)) => self.refuse(channel, refusal, Some(operation)).await,
            Err(error) => log_failed(&error),
        }
    }

    async fn refuse(
        &self,
        channel: Channel,
        refusal: Refusal,
        operation: Option<OwnedRwLockReadGuard<()>>,
    ) {
        log!("hub: refused a link: {}", refusal.message);
        channel.close_with(&Frame::Refused(refusal)).await;
        drop(operation);
    }

    async fn handshake(
        &self,
        daemon: &dyn Daemon,
        channel: &mut Channel,
        protocol: u32,
        opening: Value,
    ) -> Result<Result<Proven, Unproven>> {
        if !self.is_hub(daemon) {
            return Ok(Err(Unproven::Refused(not_hub())));
        }
        // A hub about to restart onto a rollout's release would sign the
        // release it leaves, which a member that switched first installs.
        if !same_release(protocol, &opening) && self.gates.exiting().is_some() {
            return Ok(Err(Unproven::Refused(restarting())));
        }
        if !same_release(protocol, &opening) {
            let refused = self.refuse_version(daemon, &opening, protocol).await;
            return Ok(Err(Unproven::OtherRelease(refused)));
        }
        let hello: Hello = serde_json::from_value(opening).context("unreadable hub link hello")?;
        let exchange = Exchange::new()?;
        let Some((proof, transcript)) = self.challenge(channel, &hello, &exchange.public).await?
        else {
            return Ok(Err(Unproven::Refused(refusal(
                RefusalReason::Proof,
                "no proof of the member's key",
            ))));
        };
        Ok(Ok(Proven {
            hello,
            exchange,
            proof,
            transcript,
        }))
    }

    /// The link is sealed once the
    /// hub knows whose key the proof checks with, so every later refusal
    /// and the welcome go sealed.
    async fn admit(
        &self,
        daemon: &dyn Daemon,
        channel: &mut Channel,
        proven: Proven,
        over: Over,
    ) -> Result<Result<Admitted<'_>, Refusal>> {
        let Proven {
            hello,
            exchange,
            proof,
            transcript,
        } = proven;
        if !self.is_hub(daemon) {
            return Ok(Err(not_hub()));
        }
        let claimant = match self.claimant(&hello.intent, &proof).await? {
            Ok(claimant) => claimant,
            Err(refusal) => return Ok(Err(refusal)),
        };
        channel
            .seal(exchange.keys(&transcript, Signer::Hub)?)
            .await?;
        let member = match self.take(claimant, &proof, over).await? {
            Ok(member) => member,
            Err(refusal) => return Ok(Err(refusal)),
        };
        let registration = match self.register_link(daemon, &member, &hello.instance).await? {
            Ok(registration) => registration,
            Err(refusal) => return Ok(Err(refusal)),
        };
        // At once, so no placement sends a space the hub keeps for it
        // elsewhere while it is connected, and before the link retires the
        // spaces taken over from it, which a takeover then sees.
        let link = self.registered_link(&registration);
        self.record_back(daemon, &member.id, Some(link.clone()))
            .await?;
        if let Err(error) = self.welcome(channel, &member).await {
            self.record_link_end(&member.id, link).await;
            return Err(error);
        }
        Ok(Ok(Admitted {
            member,
            version: hello.version,
            registration,
        }))
    }

    async fn welcome(&self, channel: &mut Channel, member: &Member) -> Result<()> {
        let welcome = Frame::Welcome {
            member: member.id.clone(),
            number: member.number,
            name: member.name.clone(),
            hub: self.own_member().await?,
        };
        channel.send_written(&welcome).await
    }

    /// The link is registered before this reads the role and the member's
    /// record again. A revocation records itself, and the end
    /// of the hub role changes the config, before either ends the links, so
    /// either shows here or ends this link.
    async fn register_link(
        &self,
        daemon: &dyn Daemon,
        member: &Member,
        instance: &str,
    ) -> Result<Result<Registration<'_>, Refusal>> {
        let Some(registration) = self.links.register(&member.id, instance) else {
            return Ok(Err(refusal(
                RefusalReason::Duplicate,
                format!(
                    "another machine holds the link of machine {}, as one with a copy of its state directory does; run shoal network join there to join as a machine of its own",
                    member.name
                ),
            )));
        };
        if !self.is_hub(daemon) {
            return Ok(Err(not_hub()));
        }
        match members::admitted(&self.store.state(), &member.id) {
            true => Ok(Ok(registration)),
            false => Ok(Err(revoked(member))),
        }
    }

    async fn challenge(
        &self,
        channel: &mut Channel,
        hello: &Hello,
        exchange: &ExchangeKey,
    ) -> Result<Option<(Proof, Transcript)>> {
        let identity = self.hub_identity().await?;
        let transcript = Transcript {
            hello: hello.clone(),
            hub_nonce: nonce(),
            hub_exchange: exchange.clone(),
        };
        let challenge = Frame::Challenge {
            key: identity.public.clone(),
            nonce: transcript.hub_nonce.clone(),
            exchange: exchange.clone(),
            signature: identity.sign(&transcript.signed(Signer::Hub)),
        };
        channel.send(&challenge).await?;
        let frame = tokio::time::timeout(PROOF_TIMEOUT, channel.expect::<Frame>()).await;
        match frame {
            Ok(Ok(Frame::Proof { signature, code })) => {
                let signed = transcript.signed(Signer::Member);
                let proof = Proof {
                    signed,
                    signature,
                    code,
                };
                Ok(Some((proof, transcript)))
            }
            Ok(Ok(frame)) => bail!(
                "expected the member's proof, not {}",
                shown(&format!("{frame:?}"))
            ),
            Ok(Err(error)) => Err(error),
            Err(_) => Ok(None),
        }
    }

    async fn claimant<'i>(
        &self,
        intent: &'i Intent,
        proof: &Proof,
    ) -> Result<Result<Claimant<'i>, Refusal>> {
        let claimant = match intent {
            Intent::Join(joining) => Claimant::New(joining),
            Intent::Connect { member } => {
                let own = self.hub_identity().await?.public.clone();
                match members::find(&self.store.state(), member, &own) {
                    Some(recorded) => Claimant::Paired(Box::new(recorded)),
                    None => {
                        return Ok(Err(refusal(
                            RefusalReason::Proof,
                            "the hub has no such member; run shoal network join to join it again",
                        )));
                    }
                }
            }
        };
        if !proof.proves(claimant.key()) {
            return Ok(Err(refusal(
                RefusalReason::Proof,
                "the member's signature does not check",
            )));
        }
        Ok(Ok(claimant))
    }

    async fn take(
        &self,
        claimant: Claimant<'_>,
        proof: &Proof,
        over: Over,
    ) -> Result<Result<Member, Refusal>> {
        let joining = match claimant {
            Claimant::Paired(recorded) if recorded.revoked_at.is_some() => {
                return Ok(Err(revoked(&recorded.member)));
            }
            Claimant::Paired(recorded) => return Ok(Ok(recorded.member)),
            Claimant::New(joining) => joining,
        };
        if let Some(why) = members::unselectable_name(&joining.name) {
            return Ok(Err(refusal(
                RefusalReason::Name,
                format!("{why}; join with another --name"),
            )));
        }
        let admitted =
            over == Over::Socket || self.codes.take_proven(|code| proof.proves_code(code));
        if !admitted {
            return Ok(Err(refusal(
                RefusalReason::Code,
                "the pairing code is unknown, used or expired; run shoal network pair for a new one",
            )));
        }
        self.join_member(joining).await.map(Ok)
    }

    pub(crate) async fn join_member(&self, joining: &Joining) -> Result<Member> {
        let own = self.hub_identity().await?.public.clone();
        let Joining { name, key } = joining.clone();
        let name = shown(&name);
        let joined = (self.store)
            .write(move |tx| {
                let id = members::join(tx, &name, &key)?;
                let recorded = members::find(&tx.state(), &id, &own);
                Ok(recorded.context("a member just recorded")?.member)
            })
            .await?;
        self.replica_changed();
        Ok(joined)
    }

    async fn serve_member(
        self: &Arc<Self>,
        daemon: &Arc<dyn Daemon>,
        channel: Channel,
        admitted: Admitted<'_>,
    ) {
        let Admitted {
            member,
            version,
            registration,
        } = admitted;
        self.member_seen(&member.id, &version).await;
        self.refusal_alerts.taken(&member.id);
        let records = match channel.into_records() {
            Ok(records) => records,
            Err(error) => return log_failed(&error),
        };
        log!("hub: machine {} connected", member.name);
        let peer = format!("machine {}", member.name);
        let (calls, served) = session::open(records, Side::Hub, peer);
        registration.serve_calls(calls.clone());
        tokio::spawn({
            let daemon = daemon.clone();
            async move { daemon.registrations().read_origins().await }
        });
        // A hand-over that waits to ask this member again can now reach it.
        self.follow_up(crate::follow_ups::FollowUps::handovers());
        tokio::spawn((self.clone()).tell_name_since_welcome(member.clone()));
        tokio::spawn((self.clone()).keep_delivering(
            daemon.clone(),
            member.id.clone(),
            calls.clone(),
        ));
        self.hear_back(&member.id).await;
        self.rollout_connected(&member.id).await;
        tokio::spawn((self.clone()).retire_taken_over(member.id.clone(), calls.clone()));
        let answer = |call, answering| {
            let (hub, daemon, member, calls) =
                (self.clone(), daemon.clone(), member.clone(), calls.clone());
            async move { (hub.answer_member(&daemon, &member, call, (&calls, answering))).await }
        };
        let stopped = registration.stopped();
        let end = session::serve(served, &calls, &self.slow_record, answer, stopped).await;
        let link = self.registered_link(&registration);
        drop(registration);
        self.withdraw_link_bids(&member.id, link.token).await;
        self.record_link_end(&member.id, link).await;
        self.member_seen(&member.id, &version).await;
        let unlinked = || !self.links.connected().contains(&member.id);
        if unlinked() {
            self.poll_relay.leave_while(&member.id, unlinked);
            self.limit_relay.forget_while(&member.id, unlinked);
            self.hear_link_end(&**daemon, &member.id, &end).await;
        }
        match end {
            End::Closed | End::Stopped => log!("hub: machine {} disconnected", member.name),
            End::Lost(error) => {
                let error = shown(&format!("{error:#}"));
                log!("hub: lost machine {}: {error}", member.name)
            }
        }
    }

    fn registered_link(&self, registration: &Registration<'_>) -> OpenLink {
        OpenLink {
            token: registration.token(),
            run: self.claims.run().as_str().to_owned(),
        }
    }

    async fn record_link_end(&self, member: &MemberId, link: OpenLink) {
        let id = member.clone();
        let ended = (self.store).write(move |tx| members::links::closed(tx, &id, &link));
        if let Err(error) = ended.await {
            log!("hub: could not record that the link of {member} ended: {error:#}");
        }
    }

    async fn member_seen(&self, member: &MemberId, version: &str) {
        let (member, version) = (member.clone(), version.to_owned());
        let seen = self.store.write(move |tx| {
            members::seen(tx, &member, &version)?;
            presence::mark(tx, &member, UnixTime::now())
        });
        if let Err(error) = seen.await {
            log!("hub: could not record a member's connection: {error:#}");
        }
    }
}

enum Claimant<'i> {
    New(&'i Joining),
    Paired(Box<members::Recorded>),
}

impl Claimant<'_> {
    fn key(&self) -> &PublicKey {
        match self {
            Self::New(joining) => &joining.key,
            Self::Paired(recorded) => &recorded.key,
        }
    }
}

enum Unproven {
    Refused(Refusal),
    OtherRelease(ReleaseRefused),
}

struct Proven {
    hello: Hello,
    exchange: Exchange,
    proof: Proof,
    transcript: Transcript,
}

struct Proof {
    signed: Vec<u8>,
    signature: Signature,
    code: Option<Mac>,
}

impl Proof {
    fn proves(&self, key: &PublicKey) -> bool {
        verify(key, &self.signed, &self.signature)
    }

    fn proves_code(&self, code: &str) -> bool {
        (self.code.as_ref()).is_some_and(|proof| pairing::proves_code(code, &self.signed, proof))
    }
}

fn revoked(member: &Member) -> Refusal {
    refusal(
        RefusalReason::Revoked,
        format!(
            "the hub revoked the credential of machine {}; run shoal network join to join it again",
            member.name
        ),
    )
}

fn not_hub() -> Refusal {
    refusal(
        RefusalReason::NotHub,
        "this daemon is not the hub; set [machine.hub] enabled there",
    )
}

fn restarting() -> Refusal {
    refusal(
        RefusalReason::Restarting,
        "the hub's daemon is restarting; connect again once it is back",
    )
}

fn log_failed(error: &anyhow::Error) {
    log!(
        "hub: a link failed to open: {}",
        shown(&format!("{error:#}"))
    );
}

fn refusal(reason: RefusalReason, message: impl Into<String>) -> Refusal {
    Refusal {
        reason,
        message: message.into(),
        version: None,
        challenge: None,
    }
}

pub(crate) mod versions;

#[cfg(test)]
mod tests;
