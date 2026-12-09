//! The one line an answering gate verb prints (#475, D-13; 54.3 D-04).
//!
//! `gate answer`, `gate approve` and `gate reject` each print exactly one stdout line:
//! the answer taken first (`<answer> taken at the <stage> gate <id>`), then, after
//! one `; `, the run's next stop as `devflow wait` reports it, which names the
//! command to call next. The gate answered is named only as the answer taken, never
//! as the run's next stop. When the answer was written but no waiter will act, the
//! line names the repair instead of a follow, and the verb exits 1. `gate abort`
//! keeps its own report and does not come here.

use crate::CliError;
use crate::wait::{self, WaitFrom};
use devflow_core::events;
use devflow_core::gates::{GateId, Gates};
use devflow_core::phase_id::PhaseId;
use devflow_core::question::QuestionChoice;
use devflow_core::stage::Stage;
use std::path::Path;

/// How many characters of a free-text or option answer the line echoes before `…`.
pub(crate) const ANSWER_ECHO_CHARS: usize = 60;

/// Whether anything will act on an answer once it is written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Pickup {
    /// A waiter is live, or the runner already claimed or resolved the answer.
    Live,
    /// No waiter, no claim and no resolution: nothing will act on the answer.
    NoWaiter,
}

/// What a written answer confirms: the answer taken, the gate it was written to, and
/// whether anything will act on it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Confirmation {
    taken: String,
    stage: Stage,
    gate_id: GateId,
    pickup: Pickup,
}

impl Confirmation {
    /// The confirmation of `taken` written to `stage`'s gate `gate_id`. Built only
    /// after a successful write, so a refused answer never has one (T-54.7-14).
    pub(crate) fn new(taken: String, stage: Stage, gate_id: GateId, pickup: Pickup) -> Self {
        Self {
            taken,
            stage,
            gate_id,
            pickup,
        }
    }

    /// The gate the answer was written to.
    pub(crate) fn gate_id(&self) -> &GateId {
        &self.gate_id
    }
}

/// `answer "<option id or text>"`: the answer a question gate took, with control
/// characters removed and cut to [`ANSWER_ECHO_CHARS`] with `…`, so free text can
/// never forge a second line (T-54.7-13).
pub(crate) fn answer_taken(choice: &QuestionChoice) -> String {
    let given = match choice {
        QuestionChoice::Option { option_id } => option_id,
        QuestionChoice::Text { text } => text,
    };
    let printable: String = given.chars().filter(|c| !c.is_control()).collect();
    let echo = if printable.chars().count() > ANSWER_ECHO_CHARS {
        let cut: String = printable.chars().take(ANSWER_ECHO_CHARS).collect();
        format!("{cut}…")
    } else {
        printable
    };
    format!("answer \"{echo}\"")
}

/// The confirmation's opening: `phase N: <taken> taken at the <stage> gate <id>`.
fn confirmation_clause(phase: PhaseId, confirmation: &Confirmation) -> String {
    format!(
        "phase {phase}: {} taken at the {} gate {}",
        confirmation.taken, confirmation.stage, confirmation.gate_id
    )
}

/// The verb's one line: the confirmation, `; `, then `follow_line` without its leading
/// `phase N: `.
pub(crate) fn line(phase: PhaseId, confirmation: &Confirmation, follow_line: &str) -> String {
    let prefix = format!("phase {phase}: ");
    let rest = follow_line.strip_prefix(&prefix).unwrap_or(follow_line);
    format!("{}; {rest}", confirmation_clause(phase, confirmation))
}

/// The verb's one line when the answer was written but no waiter will act: the
/// confirmation, then the repair. It has no still-running clause.
pub(crate) fn no_waiter_line(phase: PhaseId, confirmation: &Confirmation) -> String {
    format!(
        "{}; no registered waiter will act on it: {}",
        confirmation_clause(phase, confirmation),
        crate::commands::no_waiter_repair(phase)
    )
}

/// Whether anything will act on the answer just written to `stage`'s gate `gate`.
///
/// The runner claims an answer and finishes its waiter registration before it records
/// `gate_resolved`, so the waiter probe alone reads "no waiter" for an answer that was
/// taken. Live when the waiter is live, or the gate's claim file exists, or the
/// phase's last `gate_resolved` names `gate`; NoWaiter only when none holds. A waiter
/// probe error is printed to stderr and counts as not live.
pub(crate) fn pickup_after_write(
    project_root: &Path,
    phase: PhaseId,
    stage: Stage,
    gate: &GateId,
) -> Pickup {
    let taken = crate::commands::waiter_is_live(project_root, phase, stage, gate)
        || Gates::claim_path(project_root, phase, stage, gate).exists()
        || resolved(project_root, phase, gate);
    if taken {
        Pickup::Live
    } else {
        Pickup::NoWaiter
    }
}

/// Whether `phase`'s last `gate_resolved` event names `gate`.
fn resolved(project_root: &Path, phase: PhaseId, gate: &GateId) -> bool {
    events::last_event_of_kind_for_phase(project_root, phase, "gate_resolved")
        .is_some_and(|event| event["gate_id"] == gate.as_str())
}

/// Print the answering verb's one line and exit with its code; `None` (an abort, which
/// printed its own report) returns at once. A written answer nothing will act on prints
/// [`no_waiter_line`] and exits 1; otherwise the run is followed from `from` for
/// [`wait::WAIT_BOUND`] (D-00b: the gate verbs keep 8 s, the bound covering the follow,
/// not the answer) and the verb exits with the follow's code.
pub(crate) fn print_and_exit(
    root: &Path,
    phase: PhaseId,
    answered: Option<(Confirmation, WaitFrom)>,
) -> Result<(), CliError> {
    let Some((confirmation, from)) = answered else {
        return Ok(());
    };
    let (text, code) = match confirmation.pickup {
        Pickup::NoWaiter => (no_waiter_line(phase, &confirmation), 1),
        Pickup::Live => {
            let outcome = wait::wait(
                root,
                phase,
                &from,
                std::time::Instant::now() + wait::WAIT_BOUND,
            );
            (line(phase, &confirmation, &outcome.line), outcome.code)
        }
    };
    println!("{text}");
    use std::io::Write as _;
    let _ = std::io::stdout().flush();
    match code {
        0 => Ok(()),
        code => std::process::exit(code),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use devflow_core::gates::{GateKind, GateResponse};

    const PHASE: u32 = 7;

    /// A well-formed gate id for the formatter tests.
    const GATE: &str = "00000000000000a1";

    /// A project with `phase`'s code gate open and answered, its waiter registration
    /// gone: the on-disk state the runner's `after_claim` hold leaves, short of the
    /// claim, which each test adds or leaves out.
    fn answered_gate_with_no_waiter() -> (tempfile::TempDir, PhaseId, GateId) {
        let dir = tempfile::tempdir().expect("scratch project");
        let phase = PhaseId::new(PHASE);
        let opened = Gates::open_gate(
            dir.path(),
            phase,
            Stage::Code,
            GateKind::HumanNeeded,
            "a gate",
        )
        .expect("open the gate");
        let response = GateResponse {
            approved: true,
            abort: false,
            note: None,
            responded_by: Some("tester".to_string()),
        };
        Gates::answer(dir.path(), phase, Stage::Code, &opened.gate_id, &response)
            .expect("write the answer");
        (dir, phase, opened.gate_id)
    }

    fn confirmation(pickup: Pickup) -> Confirmation {
        Confirmation::new(
            "answer \"execute\"".to_string(),
            Stage::Code,
            GateId::parse(GATE).expect("a gate id"),
            pickup,
        )
    }

    #[test]
    fn an_answer_claimed_before_the_post_write_check_reads_as_taken() {
        let (dir, phase, gate) = answered_gate_with_no_waiter();
        Gates::claim(dir.path(), phase, Stage::Code, &gate).expect("claim the answer");
        assert_eq!(
            pickup_after_write(dir.path(), phase, Stage::Code, &gate),
            Pickup::Live,
            "a claimed answer with its waiter gone was read as no waiter"
        );
    }

    #[test]
    fn an_answer_resolved_before_the_post_write_check_reads_as_taken() {
        let (dir, phase, gate) = answered_gate_with_no_waiter();
        events::emit(
            dir.path(),
            phase,
            "gate_resolved",
            serde_json::json!({ "stage": "code", "gate_id": gate.as_str() }),
        );
        assert_eq!(
            pickup_after_write(dir.path(), phase, Stage::Code, &gate),
            Pickup::Live,
            "a resolved answer with no claim file and its waiter gone was read as no waiter"
        );
    }

    #[test]
    fn an_answer_nobody_claimed_with_no_waiter_reads_as_no_waiter() {
        let (dir, phase, gate) = answered_gate_with_no_waiter();
        events::emit(
            dir.path(),
            phase,
            "gate_resolved",
            serde_json::json!({ "stage": "code", "gate_id": "another-gate" }),
        );
        assert_eq!(
            pickup_after_write(dir.path(), phase, Stage::Code, &gate),
            Pickup::NoWaiter,
            "an answer with no waiter, no claim and no resolution of its gate read as taken"
        );
    }

    #[test]
    fn the_line_puts_the_confirmation_first_and_the_follow_clause_second() {
        let line = line(
            PhaseId::new(PHASE),
            &confirmation(Pickup::Live),
            "phase 7: still running in code — call `devflow wait --phase 7` again",
        );
        assert_eq!(
            line,
            "phase 7: answer \"execute\" taken at the code gate 00000000000000a1; still running in code — \
             call `devflow wait --phase 7` again"
        );
    }

    /// The no-waiter branch is reachable from the CLI only in the window between
    /// `refuse_a_gate_with_no_waiter` and the post-write check (both read the waiter),
    /// so it is tested here at the formatter; the CLI's refusal path is covered by
    /// `ask_e2e`'s refused-approve control.
    #[test]
    fn a_written_answer_with_no_waiter_names_the_repair_and_no_still_running_clause() {
        let line = no_waiter_line(PhaseId::new(PHASE), &confirmation(Pickup::NoWaiter));
        assert_eq!(line.lines().count(), 1, "{line}");
        assert!(line.contains("no registered waiter will act"), "{line}");
        assert!(line.contains("devflow resume --phase 7"), "{line}");
        assert!(!line.contains("still running"), "{line}");
    }

    #[test]
    fn an_answer_echo_is_one_line_for_empty_and_multiline_text() {
        let empty = answer_taken(&QuestionChoice::Text {
            text: String::new(),
        });
        assert_eq!(empty, "answer \"\"");
        let multiline = answer_taken(&QuestionChoice::Text {
            text: "first\nsecond\tthird\r\u{1b}[2J".to_string(),
        });
        assert_eq!(multiline.lines().count(), 1, "{multiline:?}");
        assert!(
            !multiline.chars().any(char::is_control),
            "control characters survived: {multiline:?}"
        );
        let long = answer_taken(&QuestionChoice::Text {
            text: "x".repeat(200),
        });
        let echo = long
            .strip_prefix("answer \"")
            .and_then(|rest| rest.strip_suffix('"'))
            .expect("the echo is quoted");
        assert!(echo.ends_with('…'), "{long}");
        assert_eq!(echo.chars().count(), ANSWER_ECHO_CHARS + 1, "{long}");
    }
}
