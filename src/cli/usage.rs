//! Banner, usage text and the `specs` box.

use crate::*;

pub(crate) fn print_banner() {
    if crate::run_report::is_stdout_report() {
        eprintln!("============================================================");
        eprintln!("  OUNCE-CORE: ARM64 Execution & Verification Runtime");
        eprintln!("  Target: ARMv8.5-A AArch64 | Linux programs");
        eprintln!("============================================================\n");
    } else {
        println!("============================================================");
        println!("  OUNCE-CORE: ARM64 Execution & Verification Runtime");
        println!("  Target: ARMv8.5-A AArch64 | Linux programs");
        println!("============================================================\n");
    }
}

#[allow(dead_code)]
pub(crate) struct Styler {
    bold: &'static str,
    cyan: &'static str,
    green: &'static str,
    yellow: &'static str,
    magenta: &'static str,
    blue: &'static str,
    dim: &'static str,
    red: &'static str,
    reset: &'static str,
}

impl Styler {
    fn new() -> Self {
        use std::io::IsTerminal;
        let use_color = std::env::var_os("NO_COLOR").is_none() && std::io::stdout().is_terminal();
        if use_color {
            Self {
                bold: "\x1b[1m",
                cyan: "\x1b[36m",
                green: "\x1b[32m",
                yellow: "\x1b[33m",
                magenta: "\x1b[35m",
                blue: "\x1b[34m",
                dim: "\x1b[90m",
                red: "\x1b[31m",
                reset: "\x1b[0m",
            }
        } else {
            Self {
                bold: "",
                cyan: "",
                green: "",
                yellow: "",
                magenta: "",
                blue: "",
                dim: "",
                red: "",
                reset: "",
            }
        }
    }
}

pub(crate) const BOX_WIDTH: usize = 92;

pub(crate) fn visible_width(s: &str) -> usize {
    let mut in_escape = false;
    let mut width = 0;
    for c in s.chars() {
        if c == '\x1b' {
            in_escape = true;
        } else if in_escape {
            if c == 'm' {
                in_escape = false;
            }
        } else if c == '🎮'
            || c == '🚀'
            || c == '🖥'
            || c == '🎨'
            || c == '🧠'
            || c == '🔊'
            || c == '💾'
            || c == '🌐'
            || c == '🛡'
        {
            width += 2;
        } else if c == '\u{fe0f}' {
            // variation selector has 0 width
        } else {
            width += 1;
        }
    }
    width
}

pub(crate) fn print_box_top(s: &Styler, title: &str) {
    let title_len = visible_width(title);
    let prefix_len = 6 + title_len + 3; // "┌── [ " + title + " ] "
    let dashes = if BOX_WIDTH > prefix_len + 1 {
        BOX_WIDTH - 1 - prefix_len
    } else {
        2
    };
    println!(
        "{}┌── [ {}{}{} ] {}{}┐{}",
        s.blue,
        s.bold,
        title,
        s.reset,
        s.blue,
        "─".repeat(dashes),
        s.reset
    );
}

pub(crate) fn print_box_bottom(s: &Styler) {
    println!("{}└{}┘{}", s.blue, "─".repeat(BOX_WIDTH - 2), s.reset);
}

pub(crate) fn print_row(s: &Styler, label: &str, val: &str) {
    let used = visible_width(label) + visible_width(val);
    let max_inner = BOX_WIDTH - 6;
    let pad = max_inner.saturating_sub(used);
    println!(
        "{}│  {}{}{}{}{}{}  │{}",
        s.blue,
        s.bold,
        label,
        s.reset,
        val,
        " ".repeat(pad),
        s.blue,
        s.reset
    );
}

pub(crate) fn print_usage() {
    let s = Styler::new();
    println!(
        "{}Ounce Core v{}{}  command reference",
        s.bold,
        env!("CARGO_PKG_VERSION"),
        s.reset
    );
    println!();
    println!("  {}USAGE:{}", s.bold, s.reset);
    println!("    ounce-core {}<COMMAND>{} [OPTIONS]", s.green, s.reset);
    println!("    From a source checkout: cargo run --release -- <COMMAND> [OPTIONS]\n");
    println!("  {}RUN AND CHECK A PROGRAM (start here):{}", s.bold, s.reset);
    println!(
        "    {}run-elf{} <elf> [-- args]       Run an AArch64 Linux ELF (--cpu=interpreter|tier3|tier4|native, --max-insns=N, --trace-syscalls, --deterministic, --dump-regs, --report-json=<path>, --stdin[=<path>], --root=<dir>, --inherit-env, --host-cwd)",
        s.green, s.reset
    );
    println!(
        "    {}cargo-test{} [args]             Run `cargo test` for an aarch64 crate under the emulator [--max-insns=N --cpu=<tier>]; no config files",
        s.green, s.reset
    );
    println!(
        "    {}ui{} | {}lab{}               Open the local workbench: drop an AArch64 Linux ELF, compare engines [--port N --no-open --dir D]",
        s.green, s.reset, s.green, s.reset
    );
    println!(
        "    {}diverge{} <prog.elf> [-- args]  Compare a Linux ELF across interpreter/Tier-3/Tier-4 (and this CPU on AArch64 Linux)",
        s.green, s.reset
    );
    println!(
        "    {}trace-diff{} <expected.json> <actual.json>  First step where two ounce.trace.v1 traces differ; [--window N] [--json out.json]",
        s.green, s.reset
    );
    println!();
    println!("  {}INSPECT AND REPLAY:{}", s.bold, s.reset);
    println!(
        "    {}census{} <file>...        Rank the instruction words the decoder does not know yet",
        s.green, s.reset
    );
    println!(
        "    {}replay-instruction{} <bundle>  Check retained instruction bytes and re-execute the recorded case",
        s.green, s.reset
    );
    println!(
        "    {}fuzz-replay{} <trace|->   Replay a single-instruction trace",
        s.green, s.reset
    );
    println!(
        "    {}info{}                    Show target architecture and engine status (also --version)",
        s.green, s.reset
    );
    println!(
        "    {}jit-selftest{}            Check that this host can run Tier-4 native code (needs --features native-jit)",
        s.green, s.reset
    );
    println!("    {}help{}                    Show this reference", s.green, s.reset);
    println!();
    println!("  {}EXAMPLES:{}", s.bold, s.reset);
    println!(
        "    {}ounce-core run-elf tests/linux-elf/bin/basic_math.elf{}",
        s.dim, s.reset
    );
    println!(
        "    {}ounce-core diverge tests/linux-elf/bin/basic_math.elf{}",
        s.dim, s.reset
    );
    println!("    {}ounce-core ui{}", s.dim, s.reset);
    println!();
    println!("  Report a problem: {}\n", cli_flow::ISSUE_FORM);
}

pub(crate) fn print_specs() {
    let s = Styler::new();
    let host_arch = std::env::consts::ARCH;
    let host_os = std::env::consts::OS;
    let ptr_width = std::mem::size_of::<usize>() * 8;
    let profile = if cfg!(debug_assertions) {
        "Debug"
    } else {
        "Release [Optimized]"
    };

    let header_text = format!(
        "  {}OUNCE-CORE v{}{} — ARM64 EXECUTION & VERIFICATION RUNTIME",
        s.bold,
        env!("CARGO_PKG_VERSION"),
        s.reset
    );
    let header_width = visible_width(&header_text);
    let pad = (BOX_WIDTH - 2).saturating_sub(header_width);

    println!("{}╭{}╮{}", s.cyan, "─".repeat(BOX_WIDTH - 2), s.reset);
    println!("{}│{}{}{}│{}", s.cyan, header_text, " ".repeat(pad), s.cyan, s.reset);
    println!("{}╰{}╯{}", s.cyan, "─".repeat(BOX_WIDTH - 2), s.reset);
    println!();

    let feat_state = |enabled: bool| if enabled { "enabled" } else { "disabled" };
    println!(
        "  {}Target Architecture{}: {}AArch64 (64-bit Arm){}",
        s.bold, s.reset, s.green, s.reset
    );
    println!(
        "  {}Execution Model{}   : {}ARM64 Multi-Engine Execution & Differential Verification{}",
        s.bold, s.reset, s.green, s.reset
    );
    println!(
        "  {}Host Environment{}  : {}-{}-{}bit ({})",
        s.bold, s.reset, host_arch, host_os, ptr_width, profile
    );
    println!(
        "  {}Optional Engines{}  : native-jit (Tier-4): {}",
        s.bold,
        s.reset,
        feat_state(cfg!(feature = "native-jit")),
    );
    println!(
        "  {}Project Notice{}    : {}No proprietary material distributed{}",
        s.bold, s.reset, s.green, s.reset
    );
    println!();

    print_box_top(&s, "CPU Subsystem: AArch64 Linux user-space");
    print_row(
        &s,
        "Architecture        : ",
        "Bounded program testing; guest threads run one at a time",
    );
    print_row(
        &s,
        "Security Features   : ",
        "None claimed: PAC does not authenticate; BTI is not enforced",
    );
    print_row(
        &s,
        "Vector Engine       : ",
        "128-bit ARM NEON Advanced SIMD & IEEE-754 FP Single/Double",
    );
    let engines_info = format!(
        "Interpreter; Tier-3 block cache; Tier-4 JIT ({})",
        feat_state(cfg!(feature = "native-jit")),
    );
    print_row(&s, "Execution Engines   : ", &engines_info);
    print_box_bottom(&s);
    println!();

    print_box_top(&s, "Compliance & Security Verification");
    print_row(
        &s,
        "Distribution Status: ",
        "No proprietary code or content is distributed",
    );
    let val_validation = "Run cargo test --release for current results";
    print_row(&s, "Validation Status   : ", val_validation);
    let val_source = format!("{}https://github.com/hffgzktbcc-blip/ounce-core{}", s.cyan, s.reset);
    print_row(&s, "Official Source     : ", &val_source);
    let val_sec = format!(
        "{}Reject third-party binaries; build only from official source{}",
        s.yellow, s.reset
    );
    print_row(&s, "Security Notice     : ", &val_sec);
    print_box_bottom(&s);
    println!();
}

/// `ounce-core jit-selftest`: checks that this host can generate and run Tier-4 native code.
pub(crate) fn run_jit_selftest() {
    #[cfg(feature = "native-jit")]
    match ounce_recompiler::host_selftest() {
        Ok(value) => println!(
            "[Tier-4] Native code self-test passed on {}: generated function returned {}",
            ounce_recompiler::host_arch().unwrap_or("unknown"),
            value
        ),
        Err(e) => {
            eprintln!("[Tier-4] Native code self-test failed: {}", e);
            std::process::exit(1);
        }
    }
    #[cfg(not(feature = "native-jit"))]
    {
        eprintln!("[Tier-4] Not available: rebuild with `--features native-jit`.");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ascii_counts_one_column_per_character() {
        assert_eq!(visible_width(""), 0);
        assert_eq!(visible_width("hello"), 5);
    }

    #[test]
    fn colour_sequences_add_no_width() {
        assert_eq!(visible_width("\x1b[1mhi\x1b[0m"), 2);
        assert_eq!(visible_width("\x1b[36mhi\x1b[0m"), 2);
        assert_eq!(visible_width("\x1b[1m\x1b[36mhi\x1b[0m"), 2);
    }

    #[test]
    fn wide_emoji_count_two_columns() {
        for emoji in ['🎮', '🚀', '🖥', '🎨', '🧠', '🔊', '💾', '🌐', '🛡'] {
            assert_eq!(visible_width(&emoji.to_string()), 2, "emoji {emoji:?}");
        }
    }

    #[test]
    fn variation_selector_adds_no_width() {
        assert_eq!(visible_width("\u{fe0f}"), 0);
        assert_eq!(visible_width("🛡\u{fe0f}"), 2);
    }

    #[test]
    fn box_drawing_characters_count_one_column() {
        assert_eq!(visible_width("─"), 1);
        assert_eq!(visible_width("│"), 1);
        assert_eq!(visible_width("┌──┐"), 4);
    }

    #[test]
    fn mixed_text_adds_up() {
        assert_eq!(visible_width("\x1b[36mLabel: \x1b[0m🎮 game"), 7 + 2 + 1 + 4);
        assert_eq!(visible_width("\x1b[1mSecurity\x1b[0m 🛡\u{fe0f} ok"), 8 + 1 + 2 + 1 + 2);
    }
}
