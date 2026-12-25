//! Aggregation and deterministic JSON output (BTreeMaps and fixed-order arrays only).

use crate::check::{self, Bucket, Tier};
use std::collections::BTreeMap;
use std::fmt::Write;

const MISMATCH_SAMPLE_CAP: usize = 200;
const HARD_FAIL_SAMPLE_CAP: usize = 1000;

pub struct Sample {
    word: u32,
    source: String,
    ounce: String,
    oracle: String,
    detail: Vec<String>,
}

#[derive(Default)]
pub struct Stats {
    total: u64,
    buckets: BTreeMap<&'static str, u64>,
    tier_b: BTreeMap<&'static str, u64>,
    unchecked_variants: BTreeMap<String, u64>,
    oracle_ok_ounce_undef: BTreeMap<String, u64>,
    mismatch_groups: BTreeMap<String, u64>,
    hard_fail_groups: BTreeMap<String, u64>,
    mismatches: Vec<Sample>,
    hard_fails: Vec<Sample>,
}

impl Stats {
    pub fn add(&mut self, word: u32, source: &str) {
        let o = check::run(word);
        self.total += 1;
        *self.buckets.entry(o.bucket.name()).or_default() += 1;
        if o.bucket == Bucket::OracleOkOunceUndef {
            *self
                .oracle_ok_ounce_undef
                .entry(o.oracle_mnemonic.clone().unwrap_or_default())
                .or_default() += 1;
        }
        if matches!(o.bucket, Bucket::OunceOkOracleUndef | Bucket::OuncePanic) {
            // size [31:30], V [26], bits [25:24], opc/L [23:22], bit 21, [11:10]: the load/store class selectors.
            let key = format!(
                "{} size={} V={} b25_24={} opc/L={} b21={} b11_10={}",
                o.ounce_variant,
                word >> 30,
                (word >> 26) & 1,
                (word >> 24) & 3,
                (word >> 22) & 3,
                (word >> 21) & 1,
                (word >> 10) & 3
            );
            *self.hard_fail_groups.entry(key).or_default() += 1;
        }
        if matches!(o.bucket, Bucket::OunceOkOracleUndef | Bucket::OuncePanic)
            && self.hard_fails.len() < HARD_FAIL_SAMPLE_CAP
        {
            self.hard_fails.push(Sample {
                word,
                source: source.into(),
                ounce: o.ounce_text.clone(),
                oracle: o.oracle_text.clone(),
                detail: vec![o.bucket.name().into()],
            });
        }
        match &o.tier {
            Tier::NotApplicable => {}
            Tier::Pass => *self.tier_b.entry("PASS").or_default() += 1,
            Tier::IntentionalHintNop => *self.tier_b.entry("INTENTIONAL_HINT_NOP").or_default() += 1,
            Tier::IntentionalSystemNop => *self.tier_b.entry("INTENTIONAL_SYSTEM_NOP").or_default() += 1,
            Tier::Unchecked(v) => {
                *self.tier_b.entry("UNCHECKED").or_default() += 1;
                *self.unchecked_variants.entry(v.clone()).or_default() += 1;
            }
            Tier::Fail(reasons) => {
                *self.tier_b.entry("MISMATCH").or_default() += 1;
                let cat = reasons[0].split(':').next().unwrap_or("").to_string();
                *self
                    .mismatch_groups
                    .entry(format!("{} / {}", o.ounce_variant, cat))
                    .or_default() += 1;
                if self.mismatches.len() < MISMATCH_SAMPLE_CAP {
                    self.mismatches.push(Sample {
                        word,
                        source: source.into(),
                        ounce: o.ounce_text,
                        oracle: o.oracle_text,
                        detail: reasons.clone(),
                    });
                }
            }
        }
    }

    /// A word ounce-core accepts and the oracle rejects, or a panic: always a finding.
    pub fn hard_failed(&self) -> bool {
        let n = |k: &str| self.buckets.get(k).copied().unwrap_or(0);
        n("OUNCE_OK_ORACLE_UNDEF") + n("OUNCE_PANIC") > 0
    }

    pub fn failed(&self) -> bool {
        let n = |k: &str| self.buckets.get(k).copied().unwrap_or(0);
        n("OUNCE_OK_ORACLE_UNDEF") + n("OUNCE_PANIC") > 0 || self.tier_b.get("MISMATCH").copied().unwrap_or(0) > 0
    }
}

fn esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 2);
    o.push('"');
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            '\t' => o.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = write!(o, "\\u{:04x}", c as u32);
            }
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

fn map<K: AsRef<str>>(m: &BTreeMap<K, u64>) -> String {
    let items: Vec<String> = m.iter().map(|(k, v)| format!("{}:{v}", esc(k.as_ref()))).collect();
    format!("{{{}}}", items.join(","))
}

fn ranked(m: &BTreeMap<String, u64>) -> String {
    let mut v: Vec<(&String, &u64)> = m.iter().collect();
    v.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
    let items: Vec<String> = v
        .iter()
        .map(|(k, c)| format!("{{\"mnemonic\":{},\"count\":{c}}}", esc(k)))
        .collect();
    format!("[{}]", items.join(","))
}

fn samples(v: &[Sample]) -> String {
    let items: Vec<String> = v
        .iter()
        .map(|s| {
            let d: Vec<String> = s.detail.iter().map(|x| esc(x)).collect();
            format!(
                "{{\"word\":\"0x{:08x}\",\"source\":{},\"ounce\":{},\"oracle\":{},\"detail\":[{}]}}",
                s.word,
                esc(&s.source),
                esc(&s.ounce),
                esc(&s.oracle),
                d.join(",")
            )
        })
        .collect();
    format!("[{}]", items.join(","))
}

fn stats_json(s: &Stats) -> String {
    format!(
        "{{\"total\":{},\"tier_a\":{},\"tier_b\":{},\"tier_b_unchecked_variants\":{},\"oracle_ok_ounce_undef_mnemonics\":{},\"mismatch_groups\":{},\"hard_fail_groups\":{},\"mismatch_samples\":{},\"hard_fail_samples\":{}}}",
        s.total,
        map(&s.buckets),
        map(&s.tier_b),
        map(&s.unchecked_variants),
        ranked(&s.oracle_ok_ounce_undef),
        map(&s.mismatch_groups),
        map(&s.hard_fail_groups),
        samples(&s.mismatches),
        samples(&s.hard_fails),
    )
}

pub fn to_json(
    seed: u64,
    count: usize,
    random: &Stats,
    encodings: Option<&Stats>,
    elfs: &BTreeMap<String, Stats>,
    failed: bool,
) -> String {
    let e: Vec<String> = elfs
        .iter()
        .map(|(k, v)| format!("{}:{}", esc(k), stats_json(v)))
        .collect();
    let enc = match encodings {
        Some(s) => format!(",\"encodings\":{}", stats_json(s)),
        None => String::new(),
    };
    format!(
        "{{\"tool\":\"decode-oracle\",\"oracle\":\"exarmo-aarch64 0.4.0\",\"seed\":{seed},\"count\":{count},\"failed\":{failed}{enc},\"random\":{},\"elf\":{{{}}}}}\n",
        stats_json(random),
        e.join(",")
    )
}
