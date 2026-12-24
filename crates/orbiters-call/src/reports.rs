//! What the other side reports of our packets, about once a second. WebRTC reads these reports for its own use and its statistics
//! never tell them, so they are read here on their way in.

use rtc::interceptor::{Interceptor, Packet, Slot, StreamInfo, TaggedPacket};
use rtc::rtcp::receiver_report::ReceiverReport;
use rtc::rtcp::reception_report::ReceptionReport;
use rtc::rtcp::sender_report::SenderReport;
use rtc::sansio::Protocol;
use rtc::shared::error::Error;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// The shares of our packets lost, as reported since the last look.
#[derive(Default)]
pub struct Reports {
    lost: Mutex<Vec<u8>>,
    /// How many came in all.
    pub came: AtomicU32,
}

/// More reports than a look ever finds (they are left to pile up while nothing is said).
const MOST: usize = 8;

impl Reports {
    fn note(&self, report: &ReceptionReport) {
        self.came.fetch_add(1, Ordering::Relaxed);
        let mut told = self.lost.lock().unwrap();
        if told.len() == MOST {
            told.remove(0);
        }
        told.push(report.fraction_lost);
    }

    /// The share lost since the last look (0..1). `None` with no report.
    pub fn take(&self) -> Option<f64> {
        let mut told = self.lost.lock().unwrap();
        let lost = (!told.is_empty()).then(|| told.iter().map(|&l| f64::from(l) / 256.0).sum::<f64>() / told.len() as f64);
        told.clear();
        lost
    }
}

/// Notes the reports and lets everything through.
pub struct Reader {
    reports: Arc<Reports>,
    inbound: VecDeque<TaggedPacket>,
    outbound: VecDeque<TaggedPacket>,
}

impl Reader {
    /// It only looks on: any place in WebRTC's chain will do (this one: before everything of its own).
    pub fn slot() -> Slot {
        Slot::from(500)
    }

    pub fn new(reports: Arc<Reports>) -> Self {
        Self { reports, inbound: VecDeque::new(), outbound: VecDeque::new() }
    }
}

impl Protocol<TaggedPacket, TaggedPacket, ()> for Reader {
    type Rout = TaggedPacket;
    type Wout = TaggedPacket;
    type Eout = ();
    type Error = Error;
    type Time = Instant;

    fn handle_read(&mut self, packet: TaggedPacket) -> Result<(), Self::Error> {
        if let Packet::Rtcp(told) = &packet.message.packet {
            for told in told {
                let told = told.as_any();
                // Our one voice is all the other side can report on.
                let reports = told.downcast_ref::<ReceiverReport>().map(|r| &r.reports).or_else(|| told.downcast_ref::<SenderReport>().map(|r| &r.reports));
                reports.into_iter().flatten().for_each(|r| self.reports.note(r));
            }
        }
        self.inbound.push_back(packet);
        Ok(())
    }

    fn poll_read(&mut self) -> Option<Self::Rout> {
        self.inbound.pop_front()
    }

    fn handle_write(&mut self, packet: TaggedPacket) -> Result<(), Self::Error> {
        self.outbound.push_back(packet);
        Ok(())
    }

    fn poll_write(&mut self) -> Option<Self::Wout> {
        self.outbound.pop_front()
    }
}

impl Interceptor for Reader {
    fn bind_local_stream(&mut self, _info: &StreamInfo) {}
    fn unbind_local_stream(&mut self, _info: &StreamInfo) {}
    fn bind_remote_stream(&mut self, _info: &StreamInfo) {}
    fn unbind_remote_stream(&mut self, _info: &StreamInfo) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_look_takes_the_reports_since_the_last_one() {
        let reports = Reports::default();
        assert_eq!(reports.take(), None);
        for fraction_lost in [0, 128] {
            reports.note(&ReceptionReport { fraction_lost, ..Default::default() });
        }
        assert_eq!(reports.take(), Some(0.25));
        assert_eq!(reports.take(), None);
        // A long silence does not pile them up.
        (0..100).for_each(|_| reports.note(&ReceptionReport::default()));
        assert_eq!(reports.lost.lock().unwrap().len(), MOST);
    }
}
