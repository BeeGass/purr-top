//! Replay every bounded TLC edge through the production inspector channels.
//! The harness assigns generation numbers to the allocation identities it
//! observes. The published value carries its tag for subsequent assertions.
use std::{
    collections::{BTreeMap, HashSet},
    env,
    fs::File,
    io::{BufRead, BufReader},
};

use anyhow::{Context, Result, ensure};
use futures_util::FutureExt;
use serde::Deserialize;

use super::*;

type TaggedRead = (u32, String);
type TaggedReply = (u32, String, String);

#[derive(Clone, Debug, Deserialize, Eq, Hash, PartialEq)]
#[serde(deny_unknown_fields)]
struct State {
    generation: u32,
    job: String,
    worker: TaggedRead,
    slot: TaggedReply,
    unread: bool,
    rendered: TaggedReply,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, PartialEq)]
enum Action {
    Select,
    StartRead,
    AbortRead,
    FinishRead,
    Consume,
    WaitClosed,
}

#[derive(Debug, Deserialize, Eq, Hash, PartialEq)]
#[serde(deny_unknown_fields)]
struct Edge {
    action: Action,
    from: State,
    to: State,
}

struct Replay {
    inspector: Inspector<TaggedReply>,
    worker: Worker<TaggedReply>,
    tickets: BTreeMap<u32, Ticket>,
    generation: u32,
    in_flight: Option<Ticket>,
    rendered: TaggedReply,
}

impl Replay {
    fn hydrate(state: &State) -> Self {
        let (inspector, worker) = channel();
        let mut replay = Self {
            inspector,
            worker,
            tickets: BTreeMap::new(),
            generation: state.generation,
            in_flight: None,
            rendered: state.rendered.clone(),
        };
        let selected = replay.ticket(state.generation, &state.job);
        let reading = replay.ticket(state.worker.0, &state.worker.1);
        replay.inspector.selection.send_replace(reading.clone());
        if reading.is_some() {
            replay.in_flight = replay.worker.start();
        }

        // A live worker is already watching its captured request. If the
        // current request differs, leave the watch notification pending.
        if selected
            .as_ref()
            .zip(reading.as_ref())
            .is_none_or(|(a, b)| !Arc::ptr_eq(a, b))
        {
            replay.inspector.selection.send_replace(selected);
        }

        if let Some(ticket) = replay.ticket(state.slot.0, &state.slot.1) {
            replay.worker.finish(ticket, state.slot.clone());
        }
        if !state.unread {
            replay.inspector.latest.mark_unchanged();
        }
        replay
    }

    fn ticket(&mut self, generation: u32, id: &str) -> Option<Ticket> {
        if id.is_empty() {
            return None;
        }
        let ticket = self.tickets.entry(generation).or_insert_with(|| {
            Arc::new(Request {
                id: id.to_owned(),
                scope: DetailScope::Overview,
            })
        });
        assert_eq!(ticket.id, id, "generation changed its job");
        Some(Arc::clone(ticket))
    }

    fn identity(&self, ticket: &Ticket) -> u32 {
        self.tickets
            .iter()
            .find_map(|(&generation, known)| Arc::ptr_eq(known, ticket).then_some(generation))
            .expect("allocation has no generation")
    }

    fn snapshot(&self) -> State {
        let selection = self.inspector.selection.borrow();
        if let Some(ticket) = selection.as_ref() {
            assert_eq!(self.identity(ticket), self.generation);
            assert_eq!(ticket.scope, DetailScope::Overview);
        }
        let slot = self.inspector.latest.borrow();
        let pending = slot.as_ref().map_or_else(TaggedReply::default, |reply| {
            assert_eq!(self.identity(&reply.ticket), reply.value.0);
            assert_eq!(reply.ticket.id, reply.value.1);
            reply.value.clone()
        });
        State {
            generation: self.generation,
            job: selection
                .as_ref()
                .map_or_else(String::new, |ticket| ticket.id.clone()),
            worker: self
                .in_flight
                .as_ref()
                .map_or_else(TaggedRead::default, |ticket| {
                    (self.identity(ticket), ticket.id.clone())
                }),
            slot: pending,
            unread: self
                .inspector
                .latest
                .has_changed()
                .expect("replay worker still exists"),
            rendered: self.rendered.clone(),
        }
    }

    fn step(&mut self, edge: &Edge) {
        match edge.action {
            Action::Select => {
                let job = (!edge.to.job.is_empty()).then_some(edge.to.job.as_str());
                self.inspector.select(job, DetailScope::Overview);
                self.generation += 1;
                if let Some(selected) = self.inspector.selection.borrow().as_ref() {
                    assert!(
                        self.tickets
                            .values()
                            .all(|known| !Arc::ptr_eq(known, selected))
                    );
                    self.tickets.insert(self.generation, Arc::clone(selected));
                }
                self.rendered = TaggedReply::default();
            }
            Action::StartRead => {
                assert!(self.in_flight.is_none());
                self.in_flight = self.worker.start();
            }
            Action::AbortRead => {
                assert!(self.in_flight.take().is_some());
                self.worker
                    .changed()
                    .now_or_never()
                    .expect("selection changed during the old request")
                    .expect("replay inspector still exists");
            }
            Action::FinishRead => {
                let ticket = self.in_flight.take().expect("read was started");
                let value = (
                    self.identity(&ticket),
                    ticket.id.clone(),
                    edge.to.slot.2.clone(),
                );
                self.worker.finish(ticket, value);
            }
            Action::Consume => {
                if let Some(reply) = self.inspector.receive() {
                    self.rendered = reply;
                }
            }
            Action::WaitClosed => {
                assert!(self.worker.start().is_none());
                assert!(self.inspector.receive().is_none());
            }
        }
    }
}

#[test]
#[ignore = "owner=inspector verification requires the TLC graph exported by proof/tla/check.sh"]
fn replay_tlc_graph() -> Result<()> {
    let path =
        env::var_os("INSPECTOR_TRACE").context("Set INSPECTOR_TRACE to the TLC graph export")?;
    let trace = BufReader::new(File::open(path).context("Open the TLC graph export")?);
    let mut states = HashSet::new();
    let mut edges = HashSet::new();
    for (line_index, line) in trace.lines().enumerate() {
        let line = line?;
        let edge: Edge = serde_json::from_str(&line)
            .with_context(|| format!("Decode Inspector edge {}", line_index + 1))?;
        let mut replay = Replay::hydrate(&edge.from);
        assert_eq!(replay.snapshot(), edge.from, "pre-state of {edge:?}");
        replay.step(&edge);
        assert_eq!(replay.snapshot(), edge.to, "post-state of {edge:?}");
        states.insert(edge.from.clone());
        states.insert(edge.to.clone());
        ensure!(
            edges.insert(edge),
            "Duplicate Inspector edge {}",
            line_index + 1
        );
    }
    assert_eq!(
        (states.len(), edges.len()),
        (578, 2040),
        "incomplete Inspector graph"
    );
    println!(
        "Replayed all {} Inspector transitions over {} states",
        edges.len(),
        states.len()
    );
    Ok(())
}
