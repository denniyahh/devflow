//! The capture shape's idle window (#378).
//!
//! An agent on the capture shape writes straight into its capture and stderr
//! files, so no stream line marks its progress: the watcher reads the files'
//! summed length at each poll, and a silence (no growth of either file) is
//! judged as one [`BudgetClass::SingleWindow`] under the stage's question
//! hold, exactly as the stream shape judges an agent with no item vocabulary.
//!
//! The watcher runs on `run_stage`'s own thread and returns before the agent
//! is reaped, so the unreaped leader keeps its process group while any signal
//! can be sent, and an exit seen after a kill decision wins.

use super::QuestionHold;
use super::idle_budget::{Budget, BudgetClass, IdleKill, Wake, judge_wake};
use std::path::Path;
use std::sync::mpsc;
use std::time::{Duration, Instant};
use tracing::{info, warn};

/// How often the watcher reads the capture files' length.
pub(crate) const CAPTURE_IDLE_POLL: Duration = Duration::from_secs(1);

/// Watch `captures` until `exited` reports the agent's exit or the silence
/// reaches `idle_timeout`.
///
/// At each [`CAPTURE_IDLE_POLL`] wake the summed length of the two files is
/// read; any change ends the silence. A silence is judged by `judge_wake`
/// under a single window of `idle_timeout` and the question gate `hold` reads
/// at that wake. On a kill decision `after_decision` runs (production passes a
/// no-op), then `exited` is checked once more: an exit already seen wins and
/// `on_kill` is not called; otherwise `on_kill` is called once. Returns on the
/// exit or after the kill. Spawns no thread: the caller runs it on its own.
pub(crate) fn watch_until_exit(
    captures: [&Path; 2],
    idle_timeout: Duration,
    hold: Option<QuestionHold<'_>>,
    exited: &mpsc::Receiver<()>,
    after_decision: impl FnOnce(),
    on_kill: impl FnOnce(&IdleKill),
) {
    let window = Budget {
        class: BudgetClass::SingleWindow,
        limit: idle_timeout,
        item: None,
    };
    let started = Instant::now();
    let mut read_failure_logged = false;
    let mut last_len = captured_len(captures, &mut read_failure_logged);
    let mut silence_started = Instant::now();
    let mut held_gate: Option<String> = None;
    loop {
        match exited.recv_timeout(CAPTURE_IDLE_POLL) {
            Ok(()) | Err(mpsc::RecvTimeoutError::Disconnected) => return,
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
        // A length that cannot be read counts as no growth.
        let len = captured_len(captures, &mut read_failure_logged);
        if len.is_some() && len != last_len {
            last_len = len;
            silence_started = Instant::now();
            held_gate = None;
            continue;
        }
        let gate = hold
            .as_ref()
            .and_then(|hold| hold.open_gate_id().map(|id| (id, hold.bound)));
        let silence = silence_started.elapsed();
        match judge_wake(
            &window,
            gate.as_ref().map(|(id, bound)| (id.as_str(), *bound)),
            silence,
            started.elapsed(),
        ) {
            Wake::Wait(_) => {
                if let Some((gate_id, bound)) = gate
                    && held_gate.as_ref() != Some(&gate_id)
                {
                    info!(
                        "no capture growth for {}s, but question gate {gate_id} is open \
                         — holding the idle window (bound {}s, window {}s)",
                        silence.as_secs(),
                        bound.as_secs(),
                        idle_timeout.as_secs()
                    );
                    held_gate = Some(gate_id);
                }
            }
            Wake::Kill(kill) => {
                after_decision();
                if !matches!(exited.try_recv(), Err(mpsc::TryRecvError::Empty)) {
                    info!(
                        "the agent exited as its capture idle timeout was decided; \
                         the exit wins, no timeout is recorded"
                    );
                    return;
                }
                warn!("capture idle timeout: {}", kill.text());
                on_kill(&kill);
                return;
            }
        }
    }
}

/// The summed length of `captures`, or `None` when either cannot be read; the
/// first failure is logged, once per watch.
fn captured_len(captures: [&Path; 2], failure_logged: &mut bool) -> Option<u64> {
    let mut total = 0u64;
    for path in captures {
        match std::fs::metadata(path) {
            Ok(meta) => total = total.saturating_add(meta.len()),
            Err(err) => {
                if !*failure_logged {
                    warn!(
                        "cannot read the length of capture file {}: {err}; \
                         counting it as no growth",
                        path.display()
                    );
                    *failure_logged = true;
                }
                return None;
            }
        }
    }
    Some(total)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    /// The agent's exit lands between the kill decision and the kill: the
    /// exit wins, so no record is written and no signal is sent.
    #[test]
    fn an_exit_seen_after_the_kill_decision_wins_over_the_timeout() {
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("capture.out");
        let err = dir.path().join("capture.err");
        std::fs::write(&out, "").unwrap();
        std::fs::write(&err, "").unwrap();
        let (exit_tx, exit_rx) = mpsc::channel();
        let decided = Cell::new(false);
        let killed = Cell::new(false);

        watch_until_exit(
            [&out, &err],
            Duration::from_secs(1),
            None,
            &exit_rx,
            || {
                decided.set(true);
                exit_tx.send(()).expect("the watcher holds the receiver");
            },
            |_| killed.set(true),
        );

        assert!(
            decided.get(),
            "the watcher returned without reaching a kill decision on a silent capture"
        );
        assert!(
            !killed.get(),
            "on_kill was called although the exit was seen after the kill decision"
        );
    }
}
