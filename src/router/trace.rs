use crate::model::Point;
use serde::Serialize;
use std::{cell::RefCell, rc::Rc};

pub(super) const MAX_BYTES: usize = 1_048_576;
pub(crate) type Capture = Rc<RefCell<Trace>>;

#[derive(Serialize)]
pub(super) struct Event<'a> {
    pub(super) net: &'a str,
    pub(super) at_um: Point,
    pub(super) layer: &'a str,
    pub(super) step_um: i32,
    pub(super) phase: &'static str,
}

pub(crate) struct Trace {
    pub(crate) limit: usize,
    pub(crate) retained: usize,
    pub(crate) omitted: usize,
    bytes: Vec<u8>,
    scratch: Vec<u8>,
}

impl Trace {
    pub(super) fn capture(limit: usize) -> Capture {
        Rc::new(RefCell::new(Self {
            limit,
            retained: 0,
            omitted: 0,
            bytes: vec![b'['],
            scratch: Vec::new(),
        }))
    }

    pub(super) fn push(&mut self, event: Event<'_>) {
        if self.omitted > 0 {
            self.omitted += 1;
            return;
        }
        self.scratch.clear();
        serde_json::to_writer(&mut self.scratch, &event).expect("serializing a trace event");
        let separator = usize::from(self.retained > 0);
        if self.bytes.len() + separator + self.scratch.len() + 1 > self.limit {
            self.omitted += 1;
            return;
        }
        if self.retained > 0 {
            self.bytes.push(b',');
        }
        self.bytes.extend_from_slice(&self.scratch);
        self.retained += 1;
    }

    pub(crate) fn document(&self) -> Vec<u8> {
        let mut bytes = self.bytes.clone();
        bytes.push(b']');
        bytes
    }
}
