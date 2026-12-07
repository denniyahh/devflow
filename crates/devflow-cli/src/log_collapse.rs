//! `devflow logs` shows a pending `devflow_ask` call as one waiting line and one
//! closing line instead of a heartbeat every 30 s (#350, D-15).
//!
//! The filter reads the capture line by line. A Claude Code `tool_progress` heartbeat
//! for a `devflow_ask` call is withheld from stdout; its call's first heartbeat writes
//! a waiting line and the call's `tool_result` (or the end of the output) writes a
//! closing line, both to the notes stream (stderr, with the other `==` lines). Every
//! other line reaches stdout byte-for-byte.

use std::io::Write;

/// One pending `devflow_ask` call, keyed by its call id (`parent_tool_use_id`).
struct OpenWait {
    id: String,
    heartbeats: u64,
    last_elapsed_seconds: Option<u64>,
}

/// The heartbeat filter for one capture: the incomplete last line and the open waits
/// in first-seen order.
#[derive(Default)]
pub(crate) struct HeartbeatCollapse {
    fragment: Vec<u8>,
    waits: Vec<OpenWait>,
}

/// Why an open wait's closing line is written.
pub(crate) enum WaitEnd {
    /// The call's `tool_result` arrived.
    Answered,
    /// The output ended with the call still open.
    OutputEnded,
    /// The capture restarted with the call still open.
    #[expect(
        dead_code,
        reason = "constructed by the capture-rollover reset, plan 54.6-15"
    )]
    CaptureRestarted,
}

impl HeartbeatCollapse {
    /// Filter `chunk`, writing capture lines to `out` and waiting and closing lines
    /// to `notes`. A trailing partial line is held until it completes.
    ///
    /// # Errors
    /// A write to `out` or `notes` failed.
    pub(crate) fn feed(
        &mut self,
        chunk: &[u8],
        out: &mut impl Write,
        _notes: &mut impl Write,
    ) -> std::io::Result<()> {
        out.write_all(chunk)
    }

    /// Write the held partial line as it is, close every open wait in first-seen
    /// order with `end`, and reset.
    ///
    /// # Errors
    /// A write to `out` or `notes` failed.
    pub(crate) fn finish(
        &mut self,
        _end: WaitEnd,
        _out: &mut impl Write,
        _notes: &mut impl Write,
    ) -> std::io::Result<()> {
        Ok(())
    }
}

/// A writer that feeds everything written to it through a [`HeartbeatCollapse`].
pub(crate) struct Collapsing<'a, O: Write, N: Write> {
    pub(crate) collapse: &'a mut HeartbeatCollapse,
    pub(crate) out: O,
    pub(crate) notes: N,
}

impl<O: Write, N: Write> Write for Collapsing<'_, O, N> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.collapse.feed(buf, &mut self.out, &mut self.notes)?;
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.out.flush()?;
        self.notes.flush()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A Claude Code heartbeat line for `devflow_ask` call `id`.
    fn heartbeat(id: &str, number: u32, elapsed: Option<u64>) -> String {
        let elapsed = elapsed.map_or(String::new(), |secs| {
            format!(r#""elapsed_time_seconds":{secs},"#)
        });
        format!(
            r#"{{"type":"tool_progress","tool_use_id":"{id}-heartbeat-{number}","tool_name":"mcp__devflow__devflow_ask","parent_tool_use_id":"{id}",{elapsed}"heartbeat":true,"session_id":"s","uuid":"u{number}"}}"#
        ) + "\n"
    }

    /// The `tool_result` line for call `id`.
    fn result(id: &str) -> String {
        format!(
            r#"{{"type":"user","message":{{"role":"user","content":[{{"tool_use_id":"{id}","type":"tool_result","content":"approve"}}]}},"session_id":"s"}}"#
        ) + "\n"
    }

    /// Feed `chunks` in order without `finish`: (stdout bytes, notes text).
    fn feed_all(chunks: &[&[u8]]) -> (Vec<u8>, String) {
        let mut collapse = HeartbeatCollapse::default();
        let (mut out, mut notes) = (Vec::new(), Vec::new());
        for chunk in chunks {
            collapse.feed(chunk, &mut out, &mut notes).unwrap();
        }
        (out, String::from_utf8(notes).unwrap())
    }

    const WAITING_A: &str =
        "== devflow_ask toolu_A: waiting for an answer (its heartbeats are not printed) ==\n";

    #[test]
    fn the_first_heartbeat_of_a_devflow_ask_call_prints_one_waiting_line() {
        let first = heartbeat("toolu_A", 1, Some(30));
        let (out, notes) = feed_all(&[first.as_bytes()]);
        assert_eq!(notes, WAITING_A);
        assert!(out.is_empty(), "heartbeat reached stdout: {out:?}");
    }

    #[test]
    fn later_heartbeats_of_the_same_call_print_nothing() {
        let capture = [
            heartbeat("toolu_A", 1, Some(30)),
            heartbeat("toolu_A", 2, Some(60)),
            heartbeat("toolu_A", 3, Some(90)),
        ]
        .concat();
        let (out, notes) = feed_all(&[capture.as_bytes()]);
        assert_eq!(notes, WAITING_A);
        assert!(out.is_empty(), "heartbeats reached stdout: {out:?}");
    }

    /// A sink that appends to a log shared with another sink, so a test can read the
    /// order of writes across stdout and the notes stream.
    struct Shared<'a>(&'a std::cell::RefCell<Vec<u8>>);

    impl Write for Shared<'_> {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0.borrow_mut().extend_from_slice(buf);
            Ok(buf.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn the_result_of_the_call_prints_one_closing_line_before_it() {
        let answer = result("toolu_A");
        let capture = [
            heartbeat("toolu_A", 1, Some(30)),
            heartbeat("toolu_A", 2, Some(60)),
            answer.clone(),
        ]
        .concat();
        let log = std::cell::RefCell::new(Vec::new());
        let mut collapse = HeartbeatCollapse::default();
        collapse
            .feed(capture.as_bytes(), &mut Shared(&log), &mut Shared(&log))
            .unwrap();
        assert_eq!(
            String::from_utf8(log.into_inner()).unwrap(),
            format!(
                "{WAITING_A}== devflow_ask toolu_A: answered after 60 s (2 heartbeats) ==\n{answer}"
            )
        );
    }
}
