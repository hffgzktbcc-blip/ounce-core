//! `run-elf` compiles a Tier-4 block later than the engine's own default; `OUNCE_TIER4_THRESHOLD` overrides it.
#![cfg(feature = "native-jit")]

use std::process::Command;

/// Instructions Tier-4 ran as compiled code on `nx.elf`, whose loops each run a few hundred times at most.
fn compiled_instructions(threshold: Option<&str>) -> u64 {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_ounce-core"));
    cmd.current_dir(env!("CARGO_MANIFEST_DIR"))
        .args(["run-elf", "tests/linux-elf/bin/nx.elf", "--cpu=tier4"])
        .env("OUNCE_TIER4_FALLBACK_HIST", "1")
        .env_remove("OUNCE_TIER4_THRESHOLD");
    if let Some(threshold) = threshold {
        cmd.env("OUNCE_TIER4_THRESHOLD", threshold);
    }
    let stderr = String::from_utf8(cmd.output().unwrap().stderr).unwrap();
    let after = stderr
        .split("histogram (native=")
        .nth(1)
        .unwrap_or_else(|| panic!("no histogram:\n{stderr}"));
    after.split_whitespace().next().unwrap().parse().unwrap()
}

#[test]
fn run_elf_compiles_a_block_only_after_1024_entries_unless_told_otherwise() {
    assert_eq!(compiled_instructions(None), 0, "nx.elf enters no block 1024 times");
    assert!(
        compiled_instructions(Some("64")) > 0,
        "OUNCE_TIER4_THRESHOLD=64 compiles its loops"
    );
}
