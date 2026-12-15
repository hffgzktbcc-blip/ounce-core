//! Differential decode oracle: compares the ounce-core A64 decoder with `exarmo-aarch64`.
//!
//! Tier A classifies each word by whether each decoder accepts it. Tier B compares mnemonic family,
//! register indices and widths, immediates and flag-setting on words both accept, for the variant
//! families listed in `check::MODELLED`; every other variant is counted as unchecked, never passed.

mod aliases;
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
    seed: u64,
    count: usize,
    elfs: Vec<String>,
    out: Option<String>,
    /// Write one `<hex word> <A|R> <variant>` line per random word, for tools/decode-oracle/llvm_compare.py.
    dump: Option<String>,
    /// Enumerate every word matching `<mask>:<value>` instead of sampling. Wildcard bits are the zero bits of the mask.
    enumerate: Option<(u32, u32)>,
    /// A file of `<name> <mask> <value>` lines (hex, `#` comments): enumerate every listed class.
    classes: Option<String>,
}

fn usage() -> ! {
    eprintln!(
        "usage: decode-oracle --word <hex> | --enumerate <mask>:<value> | --classes <path> | --sweep --seed <u64> --count <usize> [--elf <path>...] [--out <path>] [--dump <path>]"
    );
    std::process::exit(2)
}

fn parse_hex(s: &str) -> u32 {
    let s = s.trim_start_matches("0x").trim_start_matches("0X");
    u32::from_str_radix(s, 16).unwrap_or_else(|_| usage())
}

fn parse_args() -> Args {
    let mut a = Args {
        word: None,
        sweep: false,
        seed: 0,
        count: 0,
        elfs: vec![],
        out: None,
        dump: None,
        enumerate: None,
        classes: None,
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
            "--enumerate" => {
                let s = val();
                let (m, v) = s.split_once(':').unwrap_or_else(|| usage());
                a.enumerate = Some((parse_hex(m), parse_hex(v)));
            }
            "--classes" => a.classes = Some(val()),
            p if !p.starts_with("--") && !a.elfs.is_empty() => a.elfs.push(p.to_string()),
            _ => usage(),
        }
    }
    if a.word.is_none()
        && a.enumerate.is_none()
        && a.classes.is_none()
        && !(a.sweep && have_seed && have_count)
    {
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

/// A fixed-encoding class: every word that matches `value` on the `mask` bits, with the other bits
/// varied. Unlike the random sweep this reaches every encoding of a small class, so a whole class
/// that ounce-core wrongly rejects (for example all 64-bit `CLS` words) cannot go unsampled.
struct ClassResult {
    name: String,
    total: u64,
    both_ok: u64,
    both_undef: u64,
    excluded: u64,
    ounce_ok_oracle_undef: u64,
    panic: u64,
    tier_failures: u64,
    /// Valid words ounce-core rejects, by oracle mnemonic: the gap this mode exists to find.
    rejected: BTreeMap<String, u64>,
    samples: Vec<u32>,
}

impl ClassResult {
    fn hard_failures(&self) -> u64 {
        self.ounce_ok_oracle_undef + self.panic + self.tier_failures
    }
}

/// Gaps this class is allowed to show. A mnemonic not listed here must have no valid words that
/// ounce-core rejects; a count above its allowance (a whole class newly refused, for example every
/// 64-bit `CLS`) is an error, so a class cannot grow a gap unnoticed.
fn class_errors(r: &ClassResult, allowed: &BTreeMap<String, u64>) -> Vec<String> {
    let mut errors = Vec::new();
    for (m, n) in &r.rejected {
        let was = allowed.get(m).copied().unwrap_or(0);
        if *n > was {
            errors.push(format!(
                "{}: valid words ounce-core rejects grew for {m}: {n} > {was} (decode one with `decode-oracle --word <hex>`)",
                r.name
            ));
        }
    }
    for (m, was) in allowed {
        let now = r.rejected.get(m).copied().unwrap_or(0);
        if now < *was {
            println!("note: {}: {m} {now} < {was}, lower the allowance in classes.txt", r.name);
        }
    }
    if r.ounce_ok_oracle_undef > 0 {
        errors.push(format!(
            "{}: {} words accepted by ounce-core but rejected by the oracle",
            r.name, r.ounce_ok_oracle_undef
        ));
    }
    if r.panic > 0 {
        errors.push(format!("{}: {} words panicked the ounce-core decoder", r.name, r.panic));
    }
    if r.tier_failures > 0 {
        errors.push(format!("{}: {} words with a field mismatch", r.name, r.tier_failures));
    }
    errors
}

fn enumerate_class(name: &str, mask: u32, value: u32) -> ClassResult {
    let free = !mask;
    if value & free != 0 {
        eprintln!("class {name}: value 0x{value:08x} sets bits outside the mask 0x{mask:08x}");
        std::process::exit(2);
    }
    let bits: Vec<u32> = (0..32).filter(|b| (free >> b) & 1 != 0).collect();
    if bits.len() > 24 {
        eprintln!(
            "class {name}: {} wildcard bits is more than 24; narrow the class",
            bits.len()
        );
        std::process::exit(2);
    }
    let mut r = ClassResult {
        name: name.to_string(),
        total: 1u64 << bits.len(),
        both_ok: 0,
        both_undef: 0,
        excluded: 0,
        ounce_ok_oracle_undef: 0,
        panic: 0,
        tier_failures: 0,
        rejected: BTreeMap::new(),
        samples: vec![],
    };
    for sub in 0..r.total {
        let mut word = value;
        for (i, b) in bits.iter().enumerate() {
            if (sub >> i) & 1 != 0 {
                word |= 1u32 << b;
            }
        }
        let o = check::run(word);
        match o.bucket {
            check::Bucket::BothOk => r.both_ok += 1,
            check::Bucket::BothUndef => r.both_undef += 1,
            check::Bucket::ExcludedUnpredictable => r.excluded += 1,
            check::Bucket::OracleOkOunceUndef => {
                let m = o.oracle_mnemonic.clone().unwrap_or_else(|| "?".into());
                *r.rejected.entry(m).or_insert(0) += 1;
                if r.samples.len() < 5 {
                    r.samples.push(word);
                }
            }
            check::Bucket::OunceOkOracleUndef => r.ounce_ok_oracle_undef += 1,
            check::Bucket::OuncePanic => r.panic += 1,
        }
        if matches!(o.tier, Tier::Fail(_)) {
            r.tier_failures += 1;
        }
    }
    r
}

fn print_class(r: &ClassResult) {
    println!(
        "class {}  {} words: {} both ok, {} both undefined, {} excluded, {} valid but ounce-core rejected, {} ounce-only, {} panic, {} field mismatch",
        r.name,
        r.total,
        r.both_ok,
        r.both_undef,
        r.excluded,
        r.rejected.values().sum::<u64>(),
        r.ounce_ok_oracle_undef,
        r.panic,
        r.tier_failures,
    );
    for (m, n) in &r.rejected {
        println!("  rejected {m}: {n}");
    }
    if !r.samples.is_empty() {
        let words: Vec<String> = r.samples.iter().map(|w| format!("0x{w:08x}")).collect();
        println!("  e.g. {}", words.join(" "));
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

    if let Some((mask, value)) = args.enumerate {
        let r = enumerate_class("--enumerate", mask, value);
        print_class(&r);
        return if r.failed() {
            ExitCode::from(1)
        } else {
            ExitCode::SUCCESS
        };
    }

    if let Some(path) = &args.classes {
        let text = match std::fs::read_to_string(path) {
            Ok(t) => t,
            Err(e) => {
                eprintln!("{path}: {e}");
                return ExitCode::from(2);
            }
        };
        let mut failed = false;
        let mut classes = 0;
        for (i, line) in text.lines().enumerate() {
            let line = line.split('#').next().unwrap_or("").trim();
            if line.is_empty() {
                continue;
            }
            let mut it = line.split_whitespace();
            let (Some(name), Some(mask), Some(value)) = (it.next(), it.next(), it.next()) else {
                eprintln!("{path}:{}: expected `<name> <mask> <value>`", i + 1);
                return ExitCode::from(2);
            };
            if it.next().is_some() {
                eprintln!("{path}:{}: trailing fields", i + 1);
                return ExitCode::from(2);
            }
            let r = enumerate_class(name, parse_hex(mask), parse_hex(value));
            print_class(&r);
            failed |= r.failed();
            classes += 1;
        }
        if classes == 0 {
            eprintln!("{path}: no classes");
            return ExitCode::from(2);
        }
        return if failed {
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

    let failed = random.failed() || elf_stats.values().any(Stats::failed);
    let json = report::to_json(args.seed, args.count, &random, &elf_stats, failed);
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
