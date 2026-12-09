//! `devflow wait --for <seconds>` (#477, CONTEXT D-00b): how long one `wait` may take,
//! for a harness that hands commands back later than the default 8 s
//! ([`crate::wait::WAIT_BOUND`]). Only `wait` takes it; the follow inside start, resume
//! and the gate verbs keeps the default.

use std::time::Duration;

/// The longest `--for` accepts, in seconds: the 600 s Claude Code allows one command.
pub(crate) const WAIT_FOR_CAP_SECS: u64 = 600;

/// Parse `--for`'s value: a whole number of seconds from 1 to [`WAIT_FOR_CAP_SECS`].
pub(crate) fn parse_wait_for(raw: &str) -> Result<Duration, String> {
    let secs: u64 = raw
        .parse()
        .map_err(|_| format!("--for takes whole seconds (1-{WAIT_FOR_CAP_SECS})"))?;
    if secs == 0 {
        return Err(format!(
            "--for must be at least 1 second (1-{WAIT_FOR_CAP_SECS})"
        ));
    }
    if secs > WAIT_FOR_CAP_SECS {
        return Err(format!(
            "--for is capped at {WAIT_FOR_CAP_SECS} seconds (1-{WAIT_FOR_CAP_SECS}); \
             call devflow wait again to wait longer"
        ));
    }
    Ok(Duration::from_secs(secs))
}
