//! Differential decode oracle: compares the ounce-core A64 decoder with `exarmo-aarch64`.
//!
//! Tier A classifies each word by whether each decoder accepts it. Tier B compares mnemonic family,
//! register indices and widths, immediates and flag-setting on words both accept, for the variant
//! families with an arm in `check`; the other compared variants must match the oracle's whole assembly
//! text (`asm`). A variant with neither is counted as unchecked, never passed.

mod aliases;
mod asm;
mod check;
mod elf;
mod report;

use std::collections::BTreeMap;
use std::process::ExitCode;

use check::Tier;
use report::Stats;

struct Args {
    word: Option<u32>,
    sweep: bool,
    /// Enumerate every encoding whose opcode lives in bits 31..10, instead of sampling random words.
    encodings: bool,
    seed: u64,
    count: usize,
    elfs: Vec<String>,
    out: Option<String>,
    /// Write one `<hex word> <A|R> <variant>` line per random word, for tools/decode-oracle/llvm_compare.py.
    dump: Option<String>,
}

fn usage() -> ! {
    eprintln!(
        "usage: decode-oracle --word <hex> | --sweep --seed <u64> --count <usize> [--encodings] [--elf <path>...] [--out <path>] [--dump <path>]"
    );
    std::process::exit(2)
}

fn parse_args() -> Args {
    let mut a = Args {
        word: None,
        sweep: false,
        encodings: false,
        seed: 0,
        count: 0,
        elfs: vec![],
        out: None,
        dump: None,
    };
    let mut it = std::env::args().skip(1);
    let (mut have_seed, mut have_count) = (false, false);
    while let Some(arg) = it.next() {
        let mut val = || it.next().unwrap_or_else(|| usage());
        match arg.as_str() {
            "--word" => {
                let v = val();
                let v = v.trim_start_matches("0x").trim_start_matches("0X");
                a.word = Some(u32::from_str_radix(v, 16).unwrap_or_else(|_| usage()));
            }
            "--sweep" => a.sweep = true,
            "--encodings" => a.encodings = true,
            "--seed" => {
                a.seed = val().parse().unwrap_or_else(|_| usage());
                have_seed = true;
            }
            "--count" => {
                a.count = val().parse().unwrap_or_else(|_| usage());
                have_count = true;
            }
            "--elf" => {
                // Accept several paths after one --elf (shell globs) until the next flag.
                a.elfs.push(val());
            }
            "--out" => a.out = Some(val()),
            "--dump" => a.dump = Some(val()),
            p if !p.starts_with("--") && !a.elfs.is_empty() => a.elfs.push(p.to_string()),
            _ => usage(),
        }
    }
    if a.word.is_none() && !(a.sweep && have_seed && have_count) && !a.encodings {
        usage();
    }
    a
}

/// splitmix64: tiny, fixed, dependency-free, so a seed reproduces the same words everywhere.
struct SplitMix(u64);
impl SplitMix {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
}

fn main() -> ExitCode {
    let args = parse_args();
    // A decoder panic is a finding, not a crash of the tool.
    std::panic::set_hook(Box::new(|_| {}));

    if let Some(word) = args.word {
        let o = check::run(word);
        println!("word        0x{word:08x}");
        println!("ounce       {}", o.ounce_text);
        println!("oracle      {}", o.oracle_text);
        println!("bucket      {}", o.bucket.name());
        match &o.tier {
            Tier::NotApplicable => println!("tier_b      n/a"),
            Tier::Unchecked(v) => println!("tier_b      unchecked ({v})"),
            Tier::Pass => println!("tier_b      pass"),
            Tier::IntentionalHintNop => println!("tier_b      intentional hint nop (prfm/prfum -> Nop)"),
            Tier::IntentionalSystemNop => println!("tier_b      intentional system nop (bti/dmb/dsb/isb -> Nop)"),
            Tier::Fail(reasons) => {
                println!("tier_b      FAIL");
                for r in reasons {
                    println!("  - {r}");
                }
            }
        }
        return if o.is_failure() {
            ExitCode::from(1)
        } else {
            ExitCode::SUCCESS
        };
    }

    let mut random = Stats::default();
    let mut rng = SplitMix(args.seed);
    let mut dump = String::new();
    for _ in 0..args.count {
        let w = (rng.next() >> 32) as u32;
        if args.dump.is_some() {
            let (ok, variant) = check::ounce_verdict(w);
            dump.push_str(&format!("{w:08x} {} {variant}\n", if ok { 'A' } else { 'R' }));
        }
        random.add(w, "random");
    }
    if let Some(p) = &args.dump
        && let Err(e) = std::fs::write(p, &dump)
    {
        eprintln!("{p}: {e}");
        return ExitCode::from(2);
    }

    let mut encodings = Stats::default();
    if args.encodings {
        // Walk the opcode space instead of sampling it: every word whose opcode sits in bits 31..10,
        // with the operand bits 9..0 cleared. A random sweep hits one 64-bit CLS encoding about 0.02
        // times per 100,000 words, so a decoder that wrongly rejects a whole instruction survives it;
        // this walks every such class. Operand-only fields below bit 10, and encodings that put
        // opcode bits there, are not covered.
        for hi in 0..2048u32 {
            for mid in 0..2048u32 {
                encodings.add((hi << 21) | (mid << 10), "encodings");
            }
        }
    }

    let mut elf_stats: BTreeMap<String, Stats> = BTreeMap::new();
    for path in &args.elfs {
        let bytes = match std::fs::read(path) {
            Ok(b) => b,
            Err(e) => {
                eprintln!("{path}: {e}");
                return ExitCode::from(2);
            }
        };
        let words = match elf::exec_words(&bytes) {
            Ok(w) => w,
            Err(e) => {
                eprintln!("{path}: {e}");
                return ExitCode::from(2);
            }
        };
        let name = std::path::Path::new(path)
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or(path.clone());
        let st = elf_stats.entry(name.clone()).or_default();
        for w in words {
            st.add(w, &name);
        }
    }

    // The encoding sweep's operand-mismatch count includes system instructions ounce-core treats as
    // Nop. It is counted, not failed, and no checker reads it yet: scripts/check_decode_gaps.py on
    // main reads only known_gaps.json and the --sweep reports. Only a hard fail (ounce-core
    // accepting a word the oracle rejects, or a panic) fails the run here.
    let failed = random.failed() || encodings.hard_failed() || elf_stats.values().any(Stats::failed);
    let json = report::to_json(
        args.seed,
        args.count,
        &random,
        args.encodings.then_some(&encodings),
        &elf_stats,
        failed,
    );
    match &args.out {
        Some(p) => {
            if let Err(e) = std::fs::write(p, &json) {
                eprintln!("{p}: {e}");
                return ExitCode::from(2);
            }
        }
        None => print!("{json}"),
    }
    if failed { ExitCode::from(1) } else { ExitCode::SUCCESS }
}
