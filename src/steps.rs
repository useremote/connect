//! What a check really did, line by line, for View log. Code that runs inside [`recorded`] notes its steps with
//! [`note`]. Anywhere else, as when the bridge asks why it can't connect, a note does nothing.
//!
//! Never note what an answer holds, where a redirect leads, or a pin. Everything passes [`finish`], which takes names,
//! addresses and secrets out. It takes any word of 24 letters or more for a secret, so say things in plain words.
use std::{cell::RefCell, future::Future, time::Instant};

tokio::task_local! { static LOG: RefCell<Vec<String>>; }

/// Runs `check` and returns what was noted meanwhile. Work it moves to another thread isn't part of that.
pub async fn recorded<T>(check: impl Future<Output = T>) -> (T, Vec<String>) {
    LOG.scope(RefCell::default(), async {
        let out = check.await;
        (out, LOG.with(RefCell::take))
    }).await
}

/// One line. Two spaces in front mean an answer to the line above.
pub fn note(line: impl Into<String>) {
    let _ = LOG.try_with(|log| log.borrow_mut().push(line.into()));
}

/// ", 12 ms" for the end of a line, or nothing below 1 ms.
pub fn took(since: Instant) -> String {
    match since.elapsed().as_millis() { 0 => String::new(), ms => format!(", {ms} ms") }
}

const LINE: usize = 1200;
const LINES: usize = 40;

/// The finished log, ending with the result. Private parts go before anything is cut: half a secret no longer looks
/// like one.
pub fn finish(mut lines: Vec<String>, result: &str) -> Vec<String> {
    if lines.is_empty() { lines.push("Nothing was run".into()); }
    lines.push(format!("Result: {result}"));
    let mut lines: Vec<String> = crate::redact::redact(&lines.join("\n")).lines().map(|line| {
        let more = line.chars().count().saturating_sub(LINE);
        if more == 0 { line.to_owned() } else { format!("{} ({more} more characters)", line.chars().take(LINE).collect::<String>()) }
    }).collect();
    if lines.len() > LINES {
        let more = lines.len() - LINES + 1;
        lines.splice(LINES - 2..lines.len() - 1, [format!("({more} more lines)")]);
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn only_what_runs_inside_is_recorded() {
        note("before");
        let a = recorded(async {
            note("a1");
            tokio::task::yield_now().await;
            note("a2");
        });
        let b = recorded(async { note("b"); 7 });
        let ((_, a), (seven, b)) = tokio::join!(a, b);
        note("after");
        assert_eq!((a, seven, b), (vec!["a1".into(), "a2".into()], 7, vec!["b".into()]));
    }

    #[test]
    fn logs_end_with_the_result_and_are_redacted_before_they_are_cut() {
        assert_eq!(finish(vec![], "None needed."), ["Nothing was run", "Result: None needed."]);
        let long = format!("{} https://private.example.com/x", "a ".repeat(LINE / 2 - 5));
        let mut lines = vec![long];
        lines.extend(std::iter::repeat_n("x".into(), 60));
        let log = finish(lines, "Off.");
        assert!(!log.concat().contains("private") && !log.concat().contains("https"), "{}", log[0]);
        assert_eq!((log.len(), log[38].as_str(), log[39].as_str()), (40, "(23 more lines)", "Result: Off."));
    }
}
