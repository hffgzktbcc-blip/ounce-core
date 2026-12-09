//! Runs the Node tests for the workbench page (assets/lab/report.js and app.js). Skipped, with a note, where Node
//! is not installed; CI has it.

use std::process::Command;

fn node(script: &str) {
    match Command::new("node").arg(script).output() {
        Ok(out) => assert!(
            out.status.success(),
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        ),
        Err(_) => eprintln!("node is not installed: skipping the workbench page tests"),
    }
}

#[test]
fn problem_report_fields_url_and_text() {
    node(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/lab/report.test.js"));
}

#[test]
fn nothing_to_check_is_not_shown_green() {
    node(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/lab/outcome.test.js"));
}

#[test]
fn recorded_receipts_are_listed_and_never_falsely_green() {
    node(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/lab/receipts.test.js"));
}
