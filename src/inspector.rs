//! A single replaceable inspector read. Mutations use a separate reliable queue.
//! An in-flight request keeps its identity alive, so a return to the same job
//! cannot alias its old ticket even when the job, tab and payload are identical.
use std::sync::Arc;

use purr_top::client::DetailScope;
use tokio::sync::watch;

#[cfg(test)]
mod replay;

pub(crate) struct Request {
    pub(crate) id: String,
    pub(crate) scope: DetailScope,
}

type Ticket = Arc<Request>;

struct Reply<T> {
    ticket: Ticket,
    value: T,
}

pub(crate) struct Inspector<T> {
    selection: watch::Sender<Option<Ticket>>,
    latest: watch::Receiver<Option<Reply<T>>>,
}

pub(crate) struct Worker<T> {
    selection: watch::Receiver<Option<Ticket>>,
    latest: watch::Sender<Option<Reply<T>>>,
}

pub(crate) fn channel<T: Clone>() -> (Inspector<T>, Worker<T>) {
    let (selection, requests) = watch::channel(None);
    let (latest, receipts) = watch::channel(None);
    (
        Inspector {
            selection,
            latest: receipts,
        },
        Worker {
            selection: requests,
            latest,
        },
    )
}

impl<T: Clone> Inspector<T> {
    pub(crate) fn select(&self, id: Option<&str>, scope: DetailScope) {
        self.selection.send_if_modified(|current| {
            if current.as_ref().map(|t| (t.id.as_str(), t.scope)) == id.map(|id| (id, scope)) {
                return false;
            }
            *current = id.map(|id| {
                Arc::new(Request {
                    id: id.to_owned(),
                    scope,
                })
            });
            true
        });
    }

    pub(crate) fn receive(&mut self) -> Option<T> {
        if !self.latest.has_changed().unwrap_or(false) {
            return None;
        }
        let slot = self.latest.borrow_and_update();
        let reply = slot.as_ref()?;
        let selected = self.selection.borrow();
        Arc::ptr_eq(selected.as_ref()?, &reply.ticket).then(|| reply.value.clone())
    }

    #[cfg(test)]
    pub(crate) fn selected(&self) -> Option<String> {
        self.selection.borrow().as_ref().map(|t| t.id.clone())
    }
}

impl<T> Worker<T> {
    pub(crate) fn start(&mut self) -> Option<Ticket> {
        self.selection.borrow_and_update().clone()
    }

    pub(crate) async fn changed(&mut self) -> Result<(), watch::error::RecvError> {
        self.selection.changed().await
    }

    pub(crate) fn finish(&self, ticket: Ticket, value: T) {
        self.latest.send_replace(Some(Reply { ticket, value }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use DetailScope::{Logs, Overview};

    #[test]
    fn round_trip_and_section_change_reject_late_results() {
        let (mut view, mut reader) = channel();
        view.select(Some("A"), Overview);
        let original = reader.start().unwrap();
        view.select(Some("B"), Overview);
        view.select(Some("A"), Overview);
        reader.finish(original, "stale");
        assert_eq!(view.receive(), None);
        let overview = reader.start().unwrap();
        view.select(Some("A"), Logs);
        reader.finish(overview, "old section");
        assert_eq!(view.receive(), None);
        for line in ["line 1", "line 2", "line 3"] {
            let ticket = reader.start().unwrap();
            view.select(Some("A"), Logs);
            reader.finish(ticket, line);
        }
        assert_eq!(view.receive(), Some("line 3"));
        assert_eq!(view.receive(), None);
        let ticket = reader.start().unwrap();
        view.select(None, Logs);
        reader.finish(ticket, "after close");
        assert_eq!(view.receive(), None);
    }
}
