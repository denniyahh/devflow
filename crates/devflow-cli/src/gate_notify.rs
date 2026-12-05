//! The one path from the CLI to the operator's notify command (#372).
//!
//! Only a process that called [`arm`] runs a notify command. `main()` arms the
//! shipped binary before it dispatches, so every gate, stop and question the binary
//! reaches notifies as before. An in-process test never runs `main()`, so it is
//! unarmed whatever the host exports, and it can never run the operator's real
//! command. A child test that asserts firing calls [`arm`] as the first line of its
//! child branch.

use devflow_core::gates;
use devflow_core::phase_id::PhaseId;
use devflow_core::stage::Stage;
use std::sync::atomic::{AtomicBool, Ordering};

static ARMED: AtomicBool = AtomicBool::new(false);

/// Lets this process run the notify command from now on.
pub(crate) fn arm() {
    ARMED.store(true, Ordering::SeqCst);
}

/// Whether [`arm`] has run in this process.
pub(crate) fn armed() -> bool {
    ARMED.load(Ordering::SeqCst)
}

/// Runs the notify command through the core runner, or nothing when this process is
/// not armed.
pub(crate) fn fire(
    phase: PhaseId,
    stage: Stage,
    context: &str,
    unexpected: bool,
    fallback_cmd: Option<&str>,
    cancel: &dyn Fn() -> bool,
) {
    if !armed() {
        return;
    }
    gates::fire_gate_notify_with_fallback_cancellable(
        phase,
        stage,
        context,
        unexpected,
        fallback_cmd,
        cancel,
    );
}

/// Whether this process would run a notify command with no persisted fallback: it is
/// armed and the environment names a command.
pub(crate) fn command_configured() -> bool {
    armed()
        && gates::resolve_gate_notify_cmd(
            std::env::var_os(gates::GATE_NOTIFY_CMD_ENV).as_deref(),
            None,
        )
        .is_some()
}
