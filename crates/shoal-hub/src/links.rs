use std::{
    collections::{HashMap, HashSet},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
};

use shoal_ids::member_ids::MemberId;
use shoal_protocol::hub::availability::Classified;
use tokio::sync::{Notify, watch};

use crate::session::Calls;

#[derive(Default)]
pub struct Links {
    open: Mutex<HashMap<MemberId, Open>>,
    next: AtomicU64,
}

struct Open {
    instance: String,
    token: u64,
    stop: Arc<Notify>,
    calls: watch::Sender<Option<Arc<Calls>>>,
    told: Option<Classified>,
    shares: HashSet<&'static str>,
}

impl Open {
    fn serving(&self) -> Option<Arc<Calls>> {
        self.calls.borrow().clone()
    }
}

pub struct Registration<'a> {
    links: &'a Links,
    member: MemberId,
    token: u64,
    stop: Arc<Notify>,
}

impl Registration<'_> {
    pub fn token(&self) -> u64 {
        self.token
    }

    pub async fn stopped(&self) {
        self.stop.notified().await
    }

    pub fn serve_calls(&self, calls: Arc<Calls>) {
        let open = self.links.open.lock().unwrap();
        if let Some(open) = (open.get(&self.member)).filter(|open| open.token == self.token) {
            open.calls.send_replace(Some(calls));
        }
    }
}

impl Drop for Registration<'_> {
    fn drop(&mut self) {
        let mut open = self.links.open.lock().unwrap();
        if open
            .get(&self.member)
            .is_some_and(|open| open.token == self.token)
        {
            open.remove(&self.member);
        }
    }
}

impl Links {
    pub fn register(&self, member: &MemberId, instance: &str) -> Option<Registration<'_>> {
        let mut open = self.open.lock().unwrap();
        if let Some(earlier) = open.get(member) {
            if earlier.instance != instance {
                return None;
            }
            earlier.stop.notify_one();
        }
        let token = self.next.fetch_add(1, Ordering::Relaxed);
        let stop = Arc::new(Notify::new());
        let registered = Open {
            instance: instance.to_owned(),
            token,
            stop: stop.clone(),
            calls: watch::Sender::new(None),
            told: None,
            shares: HashSet::new(),
        };
        open.insert(member.clone(), registered);
        Some(Registration {
            links: self,
            member: member.clone(),
            token,
            stop,
        })
    }

    pub fn stop(&self, member: &MemberId) {
        if let Some(open) = self.open.lock().unwrap().get(member) {
            open.stop.notify_one();
        }
    }

    pub fn stop_all(&self) {
        for open in self.open.lock().unwrap().values() {
            open.stop.notify_one();
        }
    }

    pub fn calls(&self, member: &MemberId) -> Option<Arc<Calls>> {
        let open = self.open.lock().unwrap();
        open.get(member).and_then(Open::serving)
    }

    /// Waits while the member's link is registered but does not serve calls
    /// yet, on the link that replaces it too.
    pub async fn calls_once_serving(&self, member: &MemberId) -> Option<Arc<Calls>> {
        loop {
            let mut calls = self.open.lock().unwrap().get(member)?.calls.subscribe();
            if let Ok(serving) = calls.wait_for(Option::is_some).await {
                return serving.clone();
            }
        }
    }

    pub fn token(&self, member: &MemberId) -> Option<u64> {
        self.open.lock().unwrap().get(member).map(|open| open.token)
    }

    pub fn serving(&self, member: &MemberId, calls: &Calls) -> Option<u64> {
        let open = self.open.lock().unwrap();
        let open = open.get(member)?;
        let serves =
            (open.calls.borrow().as_deref()).is_some_and(|serving| std::ptr::eq(serving, calls));
        serves.then_some(open.token)
    }

    pub fn connected(&self) -> HashSet<MemberId> {
        self.open.lock().unwrap().keys().cloned().collect()
    }

    pub fn told(&self, member: &MemberId, availability: Classified) {
        if let Some(open) = self.open.lock().unwrap().get_mut(member) {
            open.told = Some(availability);
        }
    }

    pub fn share_with(&self, member: &MemberId, kind: &'static str) {
        if let Some(open) = self.open.lock().unwrap().get_mut(member) {
            open.shares.insert(kind);
        }
    }

    pub fn sharing(&self, kind: &str) -> Vec<(MemberId, Arc<Calls>)> {
        let open = self.open.lock().unwrap();
        (open.iter())
            .filter(|(_, open)| open.shares.contains(kind))
            .filter_map(|(member, open)| Some((member.clone(), open.serving()?)))
            .collect()
    }

    pub fn described(&self) -> HashMap<MemberId, (Arc<Calls>, Classified)> {
        let open = self.open.lock().unwrap();
        (open.iter())
            .filter_map(|(member, open)| Some((member.clone(), (open.serving()?, open.told?))))
            .collect()
    }
}

#[cfg(test)]
mod tests;
