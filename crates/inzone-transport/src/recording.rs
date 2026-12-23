//! Recording what goes over a [`Port`] and playing it back.
//!
//! A recording uses the format of [`inzone_core::capture`], so one made here
//! and one made in the browser can be read and replayed the same way. It holds
//! everything the mouse said, profile names included.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::io::Write;
use std::time::{Duration, Instant};

use inzone_core::capture::{self, Entry, Op};
use inzone_core::frame::FRAME_LEN;
use thiserror::Error;

use crate::{Port, PortError};

/// Passes everything on to another port and writes it down, reports that are
/// no valid frame included.
pub struct RecordingPort<P, W> {
    inner: P,
    out: RefCell<W>,
    started: Instant,
}

impl<P, W: Write> RecordingPort<P, W> {
    pub fn new(inner: P, out: W) -> Self {
        Self {
            inner,
            out: RefCell::new(out),
            started: Instant::now(),
        }
    }

    fn record(&self, op: Op, data: &[u8]) -> Result<(), PortError> {
        let line = capture::to_line(&Entry {
            t: self.started.elapsed().as_micros() as f64 / 1000.,
            op,
            report_id: 0,
            data: data.to_vec(),
            label: None,
        });
        let mut out = self.out.borrow_mut();
        writeln!(out, "{line}")
            .and_then(|()| out.flush())
            .map_err(|e| format!("write the recording: {e}").into())
    }
}

impl<P: Port, W: Write> Port for RecordingPort<P, W> {
    fn write(&self, frame: &[u8; FRAME_LEN]) -> Result<(), PortError> {
        self.record(Op::SendReport, frame)?;
        self.inner.write(frame)
    }

    fn read(&self, timeout: Duration) -> Result<Option<Vec<u8>>, PortError> {
        let report = self.inner.read(timeout)?;
        if let Some(data) = &report {
            self.record(Op::InputReport, data)?;
        }
        Ok(report)
    }
}

#[derive(Debug, Error)]
#[error("the recording has no answer to {0}")]
struct NotRecorded(String);

/// Answers each request with what followed the same request in a recording,
/// so decoding can be tested against a real mouse without having one.
///
/// Requests may come in another order than they were recorded in. One that
/// was recorded several times gets those answers in turn and then the last one
/// again.
pub struct ReplayPort {
    exchanges: Vec<Exchange>,
    waiting: RefCell<VecDeque<Vec<u8>>>,
}

struct Exchange {
    request: Vec<u8>,
    answers: Vec<Vec<u8>>,
    used: Cell<bool>,
}

impl ReplayPort {
    pub fn new(recording: &[Entry]) -> Self {
        let mut exchanges: Vec<Exchange> = Vec::new();
        for entry in recording {
            match entry.op {
                Op::SendReport => exchanges.push(Exchange {
                    request: entry.data.clone(),
                    answers: Vec::new(),
                    used: Cell::new(false),
                }),
                // Anything before the first request answers nothing.
                Op::InputReport => {
                    if let Some(last) = exchanges.last_mut() {
                        last.answers.push(entry.data.clone());
                    }
                }
                // The mouse uses no feature reports.
                Op::SendFeatureReport | Op::ReceiveFeatureReport => {}
            }
        }
        Self {
            exchanges,
            waiting: RefCell::new(VecDeque::new()),
        }
    }
}

impl Port for ReplayPort {
    fn write(&self, frame: &[u8; FRAME_LEN]) -> Result<(), PortError> {
        let same = || self.exchanges.iter().filter(|e| e.request == frame);
        let exchange = same()
            .find(|e| !e.used.get())
            .or_else(|| same().last())
            .ok_or_else(|| NotRecorded(capture::encode_hex(frame)))?;
        exchange.used.set(true);
        self.waiting
            .borrow_mut()
            .extend(exchange.answers.iter().cloned());
        Ok(())
    }

    fn read(&self, _timeout: Duration) -> Result<Option<Vec<u8>>, PortError> {
        Ok(self.waiting.borrow_mut().pop_front())
    }
}

#[cfg(test)]
mod tests {
    use inzone_core::frame::GetIndex;
    use inzone_core::ids::Link;

    use super::*;
    use crate::fake::{FakeMouse, FakeState, Fault};
    use crate::{Mouse, TransportError};

    /// Runs `f` on a recorded fake mouse and returns the recording.
    fn record(
        state: FakeState,
        f: impl FnOnce(&Mouse<RecordingPort<FakeMouse, &mut Vec<u8>>>),
    ) -> String {
        let mut out = Vec::new();
        f(&FakeMouse::mouse_with(state).map_port(|p| RecordingPort::new(p, &mut out)));
        String::from_utf8(out).unwrap()
    }

    fn replay(recording: &str) -> Mouse<ReplayPort> {
        let entries = capture::parse(recording).unwrap();
        Mouse::new(ReplayPort::new(&entries), "replay", None).with_send_gap(Duration::ZERO)
    }

    #[test]
    fn a_recording_replays_in_any_order() {
        let mut state = FakeState::new(Link::Dongle);
        state.noisy = true;
        let log = record(state, |mouse| {
            mouse.get(GetIndex::DeviceInformation, 0).unwrap();
            mouse.profile_name(3).unwrap();
            mouse.get(GetIndex::ProfileFunction, 2).unwrap();
        });

        let (fake, mouse) = (FakeMouse::mouse(Link::Dongle), replay(&log));
        for (index, profile) in [
            (GetIndex::ProfileFunction, 2),
            (GetIndex::DeviceInformation, 0),
        ] {
            assert_eq!(
                mouse.get(index, profile).unwrap(),
                fake.get(index, profile).unwrap()
            );
        }
        assert_eq!(
            mouse.profile_name(3).unwrap(),
            fake.profile_name(3).unwrap()
        );
        // Asked again, it still answers.
        mouse.get(GetIndex::DeviceInformation, 0).unwrap();
    }

    #[test]
    fn a_request_that_was_not_recorded_is_an_error() {
        let log = record(FakeState::new(Link::Wired), |mouse| {
            mouse.get(GetIndex::Battery, 0).unwrap();
        });
        let err = replay(&log).get(GetIndex::ChargeStatus, 0).unwrap_err();
        assert!(matches!(err, TransportError::Write(_)));
        assert!(err.to_string().contains("no answer to a0 09"), "{err}");
    }

    #[test]
    fn a_report_that_is_no_frame_is_recorded_too() {
        let mut state = FakeState::new(Link::Wired);
        state.faults = [Some(Fault::Garbage(vec![0x01, 0xa0, 0x04]))].into();
        let log = record(state, |mouse| {
            mouse.get(GetIndex::Battery, 0).unwrap();
        });
        let entries = capture::parse(&log).unwrap();
        assert_eq!(entries[1].op, Op::InputReport);
        assert_eq!(entries[1].data, vec![0x01, 0xa0, 0x04]);
    }

    #[test]
    fn a_browser_capture_replays() {
        let request = format!("a0 04{}", " 00".repeat(62));
        let answer = format!("a0 04 00 01 03{}", " 00".repeat(59));
        let log = format!(
            r#"{{"t":1,"op":"sendReport","reportId":0,"data":"{request}","label":"battery"}}
{{"t":2.5,"op":"inputReport","reportId":0,"data":"{answer}"}}"#
        );
        assert_eq!(replay(&log).get(GetIndex::Battery, 0).unwrap(), vec![3]);
    }
}
