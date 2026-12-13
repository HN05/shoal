use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::Duration,
};

use shoal_protocol::{
    hub::placement::{Asked, Unanswered},
    placement::{Placement, snapshot::Snapshot},
};
use tokio::sync::{mpsc, oneshot};

pub(crate) const WAIT: Duration = Duration::from_secs(2);

#[derive(Default)]
pub(crate) struct Placers(Arc<Mutex<State>>);

#[derive(Default)]
struct State {
    serving: Option<(u64, mpsc::UnboundedSender<Asked>)>,
    next: u64,
    waiting: HashMap<u64, oneshot::Sender<Placement>>,
}

pub struct Registration {
    state: Arc<Mutex<State>>,
    number: u64,
    pub asked: mpsc::UnboundedReceiver<Asked>,
}

impl Drop for Registration {
    fn drop(&mut self) {
        let mut state = self.state.lock().unwrap();
        if state
            .serving
            .as_ref()
            .is_some_and(|(number, _)| *number == self.number)
        {
            state.serving = None;
            state.waiting.clear();
        }
    }
}

impl Placers {
    pub fn register(&self) -> Registration {
        let (sender, asked) = mpsc::unbounded_channel();
        let mut state = self.0.lock().unwrap();
        let number = state.take_number();
        state.serving = Some((number, sender));
        Registration {
            state: self.0.clone(),
            number,
            asked,
        }
    }

    pub async fn ask(&self, snapshot: &Snapshot, wait: Duration) -> Result<Placement, Unanswered> {
        let (number, answer) = self.send(snapshot)?;
        let answered = tokio::time::timeout(wait, answer).await;
        self.0.lock().unwrap().waiting.remove(&number);
        match answered {
            Ok(Ok(placement)) => Ok(placement),
            Ok(Err(_)) => Err(Unanswered::NoPlacer),
            Err(_) => Err(Unanswered::Late),
        }
    }

    pub fn answer(&self, number: u64, placement: Placement) -> bool {
        let waiting = self.0.lock().unwrap().waiting.remove(&number);
        waiting.is_some_and(|answer| answer.send(placement).is_ok())
    }

    fn send(&self, snapshot: &Snapshot) -> Result<(u64, oneshot::Receiver<Placement>), Unanswered> {
        let mut state = self.0.lock().unwrap();
        let number = state.take_number();
        let (answer, answered) = oneshot::channel();
        let asked = Asked {
            number,
            snapshot: snapshot.clone(),
        };
        let sent = (state.serving.as_ref()).is_some_and(|(_, serving)| serving.send(asked).is_ok());
        if !sent {
            return Err(Unanswered::NoPlacer);
        }
        state.waiting.insert(number, answer);
        Ok((number, answered))
    }
}

impl State {
    fn take_number(&mut self) -> u64 {
        self.next += 1;
        self.next
    }
}

#[cfg(test)]
mod tests;
