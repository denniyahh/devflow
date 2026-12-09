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
use super::idle_budget::IdleKill;
use std::path::Path;
use std::sync::mpsc;
use std::time::Duration;

/// How often the watcher reads the capture files' length.
pub(crate) const CAPTURE_IDLE_POLL: Duration = Duration::from_secs(1);

/// Watch `captures` until `exited` reports the agent's exit or the silence
/// reaches `idle_timeout`.
pub(crate) fn watch_until_exit(
    _captures: [&Path; 2],
    _idle_timeout: Duration,
    _hold: Option<QuestionHold<'_>>,
    _exited: &mpsc::Receiver<()>,
    _after_decision: impl FnOnce(),
    _on_kill: impl FnOnce(&IdleKill),
) {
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
