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

#[cfg(test)]
mod tests {
    use super::*;

    /// The "at least 1 second" refusal.
    const ZERO: &str = "--for must be at least 1 second (1-600)";
    /// The over-the-cap refusal.
    const OVER: &str =
        "--for is capped at 600 seconds (1-600); call devflow wait again to wait longer";
    /// The not-a-whole-number refusal.
    const NOT_WHOLE: &str = "--for takes whole seconds (1-600)";

    /// #477 boundary and precision: one step either side of each limit, a fraction, a
    /// negative and an empty value, each accepted as its seconds or refused with its message.
    #[test]
    fn whole_seconds_from_one_to_six_hundred_are_accepted_and_others_refused() {
        let rows: [(&str, Result<u64, &str>); 7] = [
            ("0", Err(ZERO)),
            ("1", Ok(1)),
            ("600", Ok(600)),
            ("601", Err(OVER)),
            ("1.5", Err(NOT_WHOLE)),
            ("-1", Err(NOT_WHOLE)),
            ("", Err(NOT_WHOLE)),
        ];
        for (raw, expected) in rows {
            let parsed = parse_wait_for(raw);
            match expected {
                Ok(secs) => assert_eq!(parsed, Ok(Duration::from_secs(secs)), "input {raw:?}"),
                Err(message) => {
                    let refusal = parsed.expect_err(&format!("input {raw:?} was accepted"));
                    assert!(refusal.contains(message), "input {raw:?}: {refusal}");
                }
            }
        }
    }
}
