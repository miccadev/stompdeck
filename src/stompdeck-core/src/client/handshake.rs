// SPDX-License-Identifier: GPL-3.0-or-later
// Stompdeck Editor — device client handshake
// Copyright (C) 2026 Micca Dev
//
// The device client's connect handshake. It also releases a reply the unit still holds after a
// pulled cable or a killed program, so the unit answers again.
//
// This program is free software: you can redistribute it and/or modify it under the terms of
// the GNU General Public License, version 3 or (at your option) any later version.
// See the LICENSE file for details.

use std::time::{Duration, Instant};

use serde_json::Value;

use super::core::{ClientCore, Pending};
use super::{ClientEvent, Handshake};
use crate::comm::CommEvent;
use crate::protocol::Request;

/// `rp STATE` is sent at most this often per connection before the handshake fails.
pub const STATE_ATTEMPTS: u32 = 3;
/// How long the line must stay quiet after leftovers of an unfinished reply before `rp STATE` is
/// sent again.
pub const LEFTOVER_QUIET: Duration = Duration::from_millis(300);
/// How many frames after the last acked one are acked to release an unfinished reply. The saved
/// number can be a second old, and the unit sends at most 8 frames in that time.
const RESUME_ACKS: u16 = 8;

impl ClientCore {
    /// Asks for the state again once the line is quiet after leftovers that arrived during
    /// `rp STATE`. The unit dropped that request while it was busy with the old reply. Returns
    /// true if it asked again.
    pub(super) fn retry_state(&mut self, now: Instant, out: &mut Vec<ClientEvent>) -> bool {
        let asking_state = self.handshake == Handshake::ReadingState
            && self.in_flight.as_ref().is_some_and(|p| p.internal && p.request == Request::GetState);
        if asking_state
            && self.state_attempts < STATE_ATTEMPTS
            && self.leftover_at.is_some_and(|t| now.saturating_duration_since(t) >= LEFTOVER_QUIET)
        {
            self.in_flight = None;
            self.ask_state_again(
                "frames from the previous connection still arriving, asking for the unit's state again",
                out,
            );
            return true;
        }
        false
    }

    /// Handles a timeout of `p`. If it is `rp STATE` with attempts left, the unit may be waiting
    /// for the ack of a frame the previous connection never saw, so release it and ask again.
    /// Returns true in that case.
    pub(super) fn state_timed_out(&mut self, p: &Pending, out: &mut Vec<ClientEvent>) -> bool {
        if p.internal && p.request == Request::GetState && self.state_attempts < STATE_ATTEMPTS {
            self.ask_state_again("no reply to rp STATE, asking again", out);
            return true;
        }
        false
    }

    fn ask_state_again(&mut self, why: &str, out: &mut Vec<ClientEvent>) {
        self.leftover_at = None;
        self.release_previous_reply(out);
        out.push(ClientEvent::Link(CommEvent::Warning(why.into())));
        self.state_attempts += 1;
        self.internal.push_front(Request::GetState);
    }

    /// Acks the frames that may follow the last one the previous connection acked, so a unit left
    /// waiting in the middle of a reply goes on. The unit ignores acks for frames it is not
    /// waiting for. This runs each time the state is asked for again, because right after the
    /// cable is plugged back in the unit does not always take the first acks.
    fn release_previous_reply(&mut self, out: &mut Vec<ClientEvent>) {
        let Some(last) = self.resume_ack else { return };
        // The comm thread puts each ack at the head of its queue, so queue the highest first and
        // they go out in rising order.
        for n in (1..=RESUME_ACKS).rev() {
            self.comm.send_ack(last.wrapping_add(n));
        }
        out.push(ClientEvent::Link(CommEvent::Warning(format!(
            "acking device frames {:#06x} to {:#06x} left from the previous connection",
            last.wrapping_add(1),
            last.wrapping_add(RESUME_ACKS)
        ))));
    }

    pub(super) fn fail(&mut self, why: String, out: &mut Vec<ClientEvent>) {
        self.handshake = Handshake::Failed(why.clone());
        self.internal.clear();
        out.push(ClientEvent::HandshakeFailed(why));
    }

    /// Moves the handshake on to its next step after a reply.
    pub(super) fn advance_handshake(&mut self, req: &Request, v: Option<&Value>, out: &mut Vec<ClientEvent>) {
        match req {
            Request::GetState => match v.and_then(Value::as_i64) {
                Some(0) => {
                    self.leftover_at = None;
                    self.handshake = Handshake::ReadingVersion;
                    self.internal.push_back(Request::GetVersion);
                }
                Some(n) => self.fail(format!("the unit reports state {n} (not in normal mode)"), out),
                None => self.fail("the unit did not report its state".into(), out),
            },
            Request::GetVersion => {
                match v.and_then(Value::as_u64).and_then(|x| u32::try_from(x).ok()) {
                    Some(ver) => out.push(ClientEvent::FirmwareVersion(ver)),
                    None => out.push(ClientEvent::Unmatched(v.cloned().unwrap_or(Value::Null))),
                }
                self.handshake = Handshake::Subscribing;
                self.internal.push_back(Request::Subscribe(true));
            }
            Request::Subscribe(true) => {
                self.handshake = Handshake::Ready;
                out.push(ClientEvent::Ready);
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::ClientConfig;
    use super::super::test_util::{client, client_with, exchange, run_until, script_handshake};
    use super::*;
    use crate::protocol::iap::{device_ack_frame, device_data_frame, host_ack_frame, host_data_frame};
    use crate::transport::MockTransport;

    #[test]
    fn handshake_then_reads_with_nack() {
        let mock = MockTransport::new();
        script_handshake(&mock);
        exchange(&mock, 3, r#"["rp",3,"banks/user/0/name"]"#, 3, r#"["rpr",3,3,"Fixture A"]"#);
        exchange(&mock, 4, r#"["rp",4,"banks/user/99/name"]"#, 4, r#"["nack",4,4,3]"#);

        let mut c = client(&mock);
        c.request(Request::ReadPath("banks/user/0/name".into())).unwrap();
        c.request(Request::ReadPath("banks/user/99/name".into())).unwrap();
        let evs = run_until(&mut c, |e| matches!(e, ClientEvent::Nack { .. }));

        assert!(evs.contains(&ClientEvent::FirmwareVersion(0x0103_0000)));
        let ready = evs.iter().position(|e| *e == ClientEvent::Ready).unwrap();
        let name = evs
            .iter()
            .position(|e| matches!(e, ClientEvent::Reply { value: Some(v), .. } if v == "Fixture A"))
            .unwrap();
        assert!(ready < name, "user requests wait for the handshake");
        assert!(matches!(evs.last(), Some(ClientEvent::Nack { id: 4, code: Some(v), .. }) if *v == 3));
        assert!(c.is_ready());
        assert_eq!(c.next_request_id(), 5);
        c.shutdown();

        // Every device data frame was acked.
        let w = mock.writes();
        for t in 0..5 {
            assert!(w.contains(&host_ack_frame(t)), "missing ack for device tx {t}");
        }
    }

    #[test]
    fn nonzero_state_fails_handshake() {
        let mock = MockTransport::new();
        exchange(&mock, 0, r#"["rp",0,"STATE"]"#, 0, r#"["rpr",0,0,1]"#);
        let mut c = client(&mock);
        run_until(&mut c, |e| matches!(e, ClientEvent::HandshakeFailed(_)));
        assert!(matches!(c.handshake(), Handshake::Failed(_)));
    }

    #[test]
    fn state_timeout_fails_handshake() {
        let mock = MockTransport::new();
        let mut c = client(&mock);
        run_until(&mut c, |e| matches!(e, ClientEvent::Connected { .. }));
        assert_eq!(c.pending(), 1);
        // The state is asked for STATE_ATTEMPTS times, 2 s each, and then the handshake fails.
        let t = Instant::now();
        for n in 1..STATE_ATTEMPTS {
            let evs = c.poll_at(t + Duration::from_secs(3 * u64::from(n)));
            assert!(
                !evs.iter().any(|e| matches!(e, ClientEvent::HandshakeFailed(_))),
                "attempt {n}: {evs:#?}"
            );
            assert_eq!(c.in_flight(), Some(&Request::GetState));
        }
        let evs = c.poll_at(t + Duration::from_secs(3 * u64::from(STATE_ATTEMPTS)));
        assert!(evs.iter().any(|e| matches!(e, ClientEvent::Timeout { request: Request::GetState, .. })));
        assert!(matches!(c.handshake(), Handshake::Failed(_)));
        c.shutdown();
    }

    /// The port is cut in the middle of a slot read and opened again 2 s later. The driver
    /// delivers the tail of the frame that was on the wire, and the unit link-acks `rp STATE` but
    /// drops it. It holds the next frame of the old reply until that is acked. The client
    /// releases it as soon as the line is quiet rather than after the 2 s timeout, acks the rest
    /// of the old reply, asks again once it is over and gets ready.
    #[test]
    fn handshake_after_a_reply_cut_off_by_a_lost_connection() {
        let mock = MockTransport::new();
        // Tail of the old frame 0x1516, in the driver's buffer when the port opens.
        mock.push_read(br#"cr",4732,10,{"preset":{"name":"x","PRS LEVL":70,"#.to_vec());
        // The busy unit only link-acks the first STATE and drops it.
        mock.expect(host_data_frame(0, br#"["rp",0,"STATE"]"#), vec![device_ack_frame(0)]);
        // Once 0x1516 is acked, the unit goes on with the old reply.
        mock.expect(host_ack_frame(0x1516), vec![device_data_frame(0x1517, br#""ATTACK":0}}}}]"#)]);
        // The second STATE goes with the release. The unit is still sending, so it only link-acks
        // it.
        mock.expect(host_data_frame(1, br#"["rp",1,"STATE"]"#), vec![device_ack_frame(1)]);
        // The third STATE, after the quiet time, gets its answer.
        exchange(&mock, 2, r#"["rp",2,"STATE"]"#, 0x1518, r#"["rpr",9,2,0]"#);
        exchange(&mock, 3, r#"["rp",3,"VERSION"]"#, 0x1519, r#"["rpr",10,3,16973824]"#);
        exchange(&mock, 4, r#"["sbs",4,"",1]"#, 0x151A, r#"["ack",11,4]"#);
        let config = ClientConfig { resume_ack: Some(0x1515), ..Default::default() };
        let mut c = client_with(&mock, config);
        let t = Instant::now();
        let evs = run_until(&mut c, |e| matches!(e, ClientEvent::Ready | ClientEvent::HandshakeFailed(_)));
        assert!(matches!(evs.last(), Some(ClientEvent::Ready)), "{evs:#?}");
        assert!(
            t.elapsed() < Request::GetState.timeout(),
            "released by the leftovers, not by the timeout: {:?}",
            t.elapsed()
        );
        let w = mock.writes();
        assert!(w.contains(&host_ack_frame(0x1516)) && w.contains(&host_ack_frame(0x1517)));
        c.shutdown();
    }

    /// The saved frame number is a few frames old because the app was killed. The acks of the
    /// frames after it release the unit all the same.
    #[test]
    fn handshake_with_a_stale_link_state() {
        let mock = MockTransport::new();
        mock.expect(host_data_frame(0, br#"["rp",0,"STATE"]"#), vec![device_ack_frame(0)]);
        // The unit waits for 0x1519, four frames after the saved 0x1515.
        mock.expect(host_ack_frame(0x1519), vec![device_data_frame(0x151A, br#""x":0}}}}]"#)]);
        mock.expect(host_data_frame(1, br#"["rp",1,"STATE"]"#), vec![device_ack_frame(1)]);
        exchange(&mock, 2, r#"["rp",2,"STATE"]"#, 0x151B, r#"["rpr",9,2,0]"#);
        exchange(&mock, 3, r#"["rp",3,"VERSION"]"#, 0x151C, r#"["rpr",10,3,16973824]"#);
        exchange(&mock, 4, r#"["sbs",4,"",1]"#, 0x151D, r#"["ack",11,4]"#);
        let config = ClientConfig { resume_ack: Some(0x1515), ..Default::default() };
        let mut c = client_with(&mock, config);
        run_until(&mut c, |e| matches!(e, ClientEvent::Connected { .. }));
        run_until(&mut c, |e| matches!(e, ClientEvent::Link(CommEvent::Acked(0))));
        // Nothing arrives, so the 2 s timeout sends the release. The leftovers then lead to the
        // third ask.
        let _ = c.poll_at(Instant::now() + Duration::from_secs(3));
        let evs = run_until(&mut c, |e| matches!(e, ClientEvent::Ready | ClientEvent::HandshakeFailed(_)));
        assert!(matches!(evs.last(), Some(ClientEvent::Ready)), "{evs:#?}");
        c.shutdown();
    }

    #[test]
    fn stalled_state_released_with_resume_ack() {
        // The previous connection died after acking device frame 0x06B2. The unit acks the
        // rp STATE but sends nothing until 0x06B3 is acked.
        let mock = MockTransport::new();
        mock.expect(host_data_frame(0, br#"["rp",0,"STATE"]"#), vec![device_ack_frame(0)]);
        mock.expect(host_ack_frame(0x06B3), vec![]);
        exchange(&mock, 1, r#"["rp",1,"STATE"]"#, 7, r#"["rpr",0,1,0]"#);
        exchange(&mock, 2, r#"["rp",2,"VERSION"]"#, 8, r#"["rpr",1,2,16973824]"#);
        exchange(&mock, 3, r#"["sbs",3,"",1]"#, 9, r#"["ack",2,3]"#);
        let config = ClientConfig { resume_ack: Some(0x06B2), ..Default::default() };
        let mut c = client_with(&mock, config);
        run_until(&mut c, |e| matches!(e, ClientEvent::Connected { .. }));
        run_until(&mut c, |e| matches!(e, ClientEvent::Link(CommEvent::Acked(0))));
        // Once the STATE deadline passes, the client sends the release and asks again.
        let evs = c.poll_at(Instant::now() + Duration::from_secs(3));
        assert!(!evs.iter().any(|e| matches!(e, ClientEvent::HandshakeFailed(_))), "{evs:#?}");
        run_until(&mut c, |e| matches!(e, ClientEvent::Ready));
        assert!(mock.writes().contains(&host_ack_frame(0x06B3)));
        c.shutdown();
    }

    #[test]
    fn next_deadline_none_after_handshake_failure() {
        let mock = MockTransport::new();
        let mut c = client(&mock);
        run_until(&mut c, |e| matches!(e, ClientEvent::Connected { .. }));
        assert!(c.next_deadline().is_some());
        for n in 1..=u64::from(STATE_ATTEMPTS) {
            let _ = c.poll_at(Instant::now() + Duration::from_secs(60 * n));
        }
        assert!(matches!(c.handshake(), Handshake::Failed(_)));
        c.request(Request::ReadPath("banks/user/0/name".into())).unwrap();
        assert_eq!(c.next_deadline(), None, "failed handshake: queued requests never go out");
    }
}
