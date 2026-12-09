//! Wording and routing for the command line: what a bare invocation prints, how an unknown command is
//! reported, and what to do next when a run stops early. Pure text and no I/O, so every message is unit tested.

/// Every command word `main` dispatches on, used to suggest a correction for a typo.
pub const COMMANDS: &[&str] = &[
    "run-elf",
    "cargo-test",
    "ui",
    "lab",
    "diverge",
    "trace-diff",
    "census",
    "info",
    "help",
    "replay-instruction",
    "fuzz-replay",
    "jit-selftest",
];

pub const ISSUE_FORM: &str = "https://github.com/hffgzktbcc-blip/ounce-core/issues/new?template=emulation_bug.yml";

/// What a bare `ounce-core` prints: three ways to start, and where the full list is.
pub fn getting_started(version: &str) -> String {
    format!(
        "Ounce Core {version}\n\n\
         Start here:\n  \
         ounce-core run-elf <file>         Run an AArch64 Linux program and print where it stopped\n  \
         ounce-core diverge <file>         Check whether the engines agree on it\n  \
         ounce-core ui                     Do both in the browser workbench\n\n\
         All commands: ounce-core help\n"
    )
}

/// Message for a command word that is not recognised.
pub fn unknown_command(word: &str) -> String {
    let mut out = format!("error: unknown command '{word}'.");
    if let Some(close) = suggest(word) {
        out.push_str(&format!(" Did you mean '{close}'?"));
    }
    out.push_str("\nRun 'ounce-core help' for the list of commands.\n");
    out
}

/// The closest known command, if one is near enough to be a plausible typo.
pub fn suggest(word: &str) -> Option<&'static str> {
    let word = word.to_ascii_lowercase();
    COMMANDS
        .iter()
        .map(|c| (distance(&word, c), *c))
        .filter(|(d, c)| *d <= 2 || (word.len() >= 3 && c.starts_with(&word)))
        .min_by_key(|(d, _)| *d)
        .map(|(_, c)| c)
}

fn distance(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.iter().enumerate() {
        let mut prev = row[0];
        row[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let next = (row[j + 1] + 1).min(row[j] + 1).min(prev + usize::from(ca != cb));
            prev = row[j + 1];
            row[j + 1] = next;
        }
    }
    row[b.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typos_get_a_suggestion_and_nonsense_does_not() {
        assert_eq!(suggest("run-el"), Some("run-elf"));
        assert_eq!(suggest("divrege"), Some("diverge"));
        assert_eq!(suggest("CENSUS"), Some("census"));
        assert_eq!(suggest("frobnicate"), None);
    }

    #[test]
    fn unknown_command_names_the_word_and_points_to_help() {
        let text = unknown_command("run-el");
        assert!(text.contains("unknown command 'run-el'") && text.contains("Did you mean 'run-elf'?"));
        assert!(unknown_command("frobnicate").contains("ounce-core help"));
        assert!(!unknown_command("frobnicate").contains("Did you mean"));
    }

    #[test]
    fn bare_invocation_is_short_and_plain() {
        let text = getting_started("1.2.3");
        assert!(text.lines().count() < 14 && text.contains("ounce-core ui") && text.contains("1.2.3"));
        assert!(text.is_ascii());
    }
}
