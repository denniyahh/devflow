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
        notes: &mut impl Write,
    ) -> std::io::Result<()> {
        let mut lines = std::mem::take(&mut self.fragment);
        lines.extend_from_slice(chunk);
        let complete = lines.iter().rposition(|&b| b == b'\n').map_or(0, |i| i + 1);
        self.fragment = lines.split_off(complete);
        for line in lines.split_inclusive(|&b| b == b'\n') {
            self.line(line, out, notes)?;
        }
        Ok(())
    }

    /// Write the held partial line as it is, close every open wait in first-seen
    /// order with `end`, and reset. The filter is reset before anything is
    /// written, so it is reset even when a write fails.
    ///
    /// # Errors
    /// A write to `out` or `notes` failed.
    pub(crate) fn finish(
        &mut self,
        end: WaitEnd,
        out: &mut impl Write,
        notes: &mut impl Write,
    ) -> std::io::Result<()> {
        let fragment = std::mem::take(&mut self.fragment);
        let waits = std::mem::take(&mut self.waits);
        out.write_all(&fragment)?;
        for wait in waits {
            close(&wait, &end, notes)?;
        }
        Ok(())
    }

    /// One complete line: a `devflow_ask` heartbeat is withheld, every other line
    /// reaches `out`, after the closing line of any open wait it answers.
    fn line(
        &mut self,
        line: &[u8],
        out: &mut impl Write,
        notes: &mut impl Write,
    ) -> std::io::Result<()> {
        let Some(value) = json_object(line) else {
            return out.write_all(line);
        };
        if let Some((id, elapsed)) = ask_heartbeat(&value) {
            return self.heartbeat(id, elapsed, notes);
        }
        for id in tool_result_ids(&value) {
            if let Some(index) = self.waits.iter().position(|wait| wait.id == id) {
                close(&self.waits.remove(index), &WaitEnd::Answered, notes)?;
            }
        }
        out.write_all(line)
    }

    /// Count a heartbeat of call `id`; its first opens the wait and writes the
    /// waiting line.
    fn heartbeat(
        &mut self,
        id: &str,
        elapsed: Option<u64>,
        notes: &mut impl Write,
    ) -> std::io::Result<()> {
        let index = match self.waits.iter().position(|wait| wait.id == id) {
            Some(index) => index,
            None => {
                writeln!(
                    notes,
                    "== devflow_ask {id}: waiting for an answer (its heartbeats are not printed) =="
                )?;
                self.waits.push(OpenWait {
                    id: id.to_string(),
                    heartbeats: 0,
                    last_elapsed_seconds: None,
                });
                self.waits.len() - 1
            }
        };
        let wait = &mut self.waits[index];
        wait.heartbeats += 1;
        if elapsed.is_some() {
            wait.last_elapsed_seconds = elapsed;
        }
        Ok(())
    }
}

/// The interval Claude Code sends a pending call's heartbeats at.
const HEARTBEAT_INTERVAL_SECONDS: u64 = 30;

/// Write `wait`'s closing line for `end`.
fn close(wait: &OpenWait, end: &WaitEnd, notes: &mut impl Write) -> std::io::Result<()> {
    let outcome = match end {
        WaitEnd::Answered => "answered",
        WaitEnd::OutputEnded => "no answer in the capture",
        WaitEnd::CaptureRestarted => "no answer before the capture restarted",
    };
    let count = wait.heartbeats;
    let noun = if count == 1 {
        "heartbeat"
    } else {
        "heartbeats"
    };
    let span = match wait.last_elapsed_seconds {
        Some(elapsed) => format!("{elapsed} s ({count} {noun})"),
        None => format!("{count} {noun}, one every {HEARTBEAT_INTERVAL_SECONDS} s"),
    };
    writeln!(
        notes,
        "== devflow_ask {}: {outcome} after {span} ==",
        wait.id
    )
}

/// `line` parsed as JSON when its first non-blank byte is `{`.
fn json_object(line: &[u8]) -> Option<serde_json::Value> {
    let first = line.iter().find(|b| !b.is_ascii_whitespace())?;
    if *first != b'{' {
        return None;
    }
    serde_json::from_slice(line).ok()
}

/// The call id and `elapsed_time_seconds` of a Claude Code heartbeat for a
/// `devflow_ask` call; `None` for every other line.
fn ask_heartbeat(value: &serde_json::Value) -> Option<(&str, Option<u64>)> {
    if value.get("type")?.as_str()? != "tool_progress"
        || !value.get("heartbeat")?.as_bool()?
        || !value.get("tool_name")?.as_str()?.ends_with("devflow_ask")
    {
        return None;
    }
    let id = value.get("parent_tool_use_id")?.as_str()?;
    let elapsed = value
        .get("elapsed_time_seconds")
        .and_then(serde_json::Value::as_u64);
    Some((id, elapsed))
}

/// The `tool_use_id`s of the `tool_result`s in a `user` line.
fn tool_result_ids(value: &serde_json::Value) -> Vec<&str> {
    if value.get("type").and_then(serde_json::Value::as_str) != Some("user") {
        return Vec::new();
    }
    value
        .pointer("/message/content")
        .and_then(serde_json::Value::as_array)
        .into_iter()
        .flatten()
        .filter(|item| item.get("type").and_then(serde_json::Value::as_str) == Some("tool_result"))
        .filter_map(|item| item.get("tool_use_id")?.as_str())
        .collect()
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

    /// The waiting line for call `id`.
    fn waiting(id: &str) -> String {
        format!("== devflow_ask {id}: waiting for an answer (its heartbeats are not printed) ==\n")
    }

    #[test]
    fn heartbeats_of_two_interleaved_calls_are_matched_by_call_id() {
        let capture = [
            heartbeat("toolu_A", 1, Some(30)),
            heartbeat("toolu_B", 1, Some(30)),
            heartbeat("toolu_A", 2, Some(60)),
            heartbeat("toolu_B", 2, Some(60)),
            heartbeat("toolu_A", 3, Some(90)),
            result("toolu_B"),
            result("toolu_A"),
        ]
        .concat();
        let (out, notes) = feed_all(&[capture.as_bytes()]);
        assert_eq!(
            notes,
            format!(
                "{}{}{}{}",
                waiting("toolu_A"),
                waiting("toolu_B"),
                "== devflow_ask toolu_B: answered after 60 s (2 heartbeats) ==\n",
                "== devflow_ask toolu_A: answered after 90 s (3 heartbeats) ==\n",
            )
        );
        assert_eq!(
            String::from_utf8(out).unwrap(),
            [result("toolu_B"), result("toolu_A")].concat()
        );
    }

    #[test]
    fn another_tools_progress_line_passes_through_unchanged() {
        let agent = concat!(
            r#"{"type":"tool_progress","tool_use_id":"toolu_014DRccQM2fLvWpyVSHze9Ah-heartbeat-0","#,
            r#""tool_name":"Agent","parent_tool_use_id":"toolu_014DRccQM2fLvWpyVSHze9Ah","#,
            r#""elapsed_time_seconds":30,"heartbeat":true,"session_id":"uuid-10","uuid":"uuid-1155"}"#,
            "\n"
        );
        let (out, notes) = feed_all(&[agent.as_bytes()]);
        assert_eq!(out, agent.as_bytes());
        assert_eq!(notes, "");
    }

    #[test]
    fn a_line_that_is_not_json_passes_through_unchanged() {
        let plain: &[u8] = b"plain text {not json\n";
        let not_utf8: &[u8] = b"{\"type\":\"tool_progress\",\xff\xfe}\n";
        let (out, notes) = feed_all(&[plain, not_utf8]);
        assert_eq!(out, [plain, not_utf8].concat());
        assert_eq!(notes, "");
    }

    #[test]
    fn a_line_split_across_chunks_is_held_until_complete() {
        let beat = heartbeat("toolu_A", 1, Some(30));
        let (first, rest) = beat.as_bytes().split_at(20);
        let (second, third) = rest.split_at(40);
        let mut collapse = HeartbeatCollapse::default();
        let (mut out, mut notes) = (Vec::new(), Vec::new());
        collapse.feed(first, &mut out, &mut notes).unwrap();
        collapse.feed(second, &mut out, &mut notes).unwrap();
        assert!(
            notes.is_empty(),
            "waiting line before the heartbeat completed"
        );
        collapse.feed(third, &mut out, &mut notes).unwrap();
        assert_eq!(String::from_utf8(notes).unwrap(), WAITING_A);
        assert!(out.is_empty(), "heartbeat reached stdout: {out:?}");

        let plain: &[u8] = b"a plain line split in three\n";
        let mut out = Vec::new();
        collapse
            .feed(&plain[..5], &mut out, &mut Vec::new())
            .unwrap();
        collapse
            .feed(&plain[5..12], &mut out, &mut Vec::new())
            .unwrap();
        assert!(out.is_empty(), "partial line written: {out:?}");
        collapse
            .feed(&plain[12..], &mut out, &mut Vec::new())
            .unwrap();
        assert_eq!(out, plain);
    }

    #[test]
    fn a_closing_line_without_elapsed_time_gives_the_count_and_the_30_s_interval() {
        let capture = [
            heartbeat("toolu_A", 1, None),
            heartbeat("toolu_A", 2, None),
            result("toolu_A"),
        ]
        .concat();
        let (_, notes) = feed_all(&[capture.as_bytes()]);
        assert_eq!(
            notes,
            format!(
                "{WAITING_A}== devflow_ask toolu_A: answered after 2 heartbeats, one every 30 s ==\n"
            )
        );
    }

    #[test]
    fn feeding_never_closes_an_open_wait() {
        let capture = [
            "before the question\n".to_string(),
            heartbeat("toolu_A", 1, Some(30)),
            heartbeat("toolu_A", 2, Some(60)),
        ]
        .concat();
        let (out, notes) = feed_all(&[capture.as_bytes()]);
        assert_eq!(notes, WAITING_A);
        assert_eq!(out, b"before the question\n");
    }

    #[test]
    fn finish_writes_a_held_fragment_and_closes_open_waits() {
        let beat = heartbeat("toolu_A", 1, Some(30));
        let mut collapse = HeartbeatCollapse::default();
        let (mut out, mut notes) = (Vec::new(), Vec::new());
        collapse
            .feed(format!("{beat}partial").as_bytes(), &mut out, &mut notes)
            .unwrap();
        collapse
            .finish(WaitEnd::OutputEnded, &mut out, &mut notes)
            .unwrap();
        assert_eq!(out, b"partial");
        assert_eq!(
            String::from_utf8(notes).unwrap(),
            format!(
                "{WAITING_A}== devflow_ask toolu_A: no answer in the capture after 30 s (1 heartbeat) ==\n"
            )
        );
        let (mut out, mut notes) = (Vec::new(), Vec::new());
        collapse
            .finish(WaitEnd::OutputEnded, &mut out, &mut notes)
            .unwrap();
        assert!(
            out.is_empty() && notes.is_empty(),
            "a second finish wrote output"
        );
    }

    /// A writer whose every write fails, as a closed terminal does.
    struct ClosedWriter;

    impl Write for ClosedWriter {
        fn write(&mut self, _buf: &[u8]) -> std::io::Result<usize> {
            Err(std::io::Error::other("closed"))
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn a_failed_write_at_finish_leaves_no_open_wait() {
        let beat = heartbeat("toolu_A", 1, Some(30));
        let mut collapse = HeartbeatCollapse::default();
        let (mut out, mut notes) = (Vec::new(), Vec::new());
        collapse
            .feed(format!("{beat}partial").as_bytes(), &mut out, &mut notes)
            .unwrap();
        assert!(
            collapse
                .finish(WaitEnd::OutputEnded, &mut ClosedWriter, &mut notes)
                .is_err(),
            "a failed stdout write must be returned"
        );
        let (mut out, mut notes) = (Vec::new(), Vec::new());
        collapse
            .finish(WaitEnd::OutputEnded, &mut out, &mut notes)
            .unwrap();
        assert!(
            out.is_empty(),
            "the held fragment survived the failed finish: {out:?}"
        );
        assert!(
            notes.is_empty(),
            "a wait stayed open after the failed finish: {}",
            String::from_utf8_lossy(&notes)
        );
    }
}
