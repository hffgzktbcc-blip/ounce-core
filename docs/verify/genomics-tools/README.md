# Genomics tools: samtools, bcftools, BWA and seqtk under ounce-core

`scripts/verify/genomics_tools.sh` builds pinned, unmodified upstream tools as static AArch64 Linux ELFs
and runs a short-read pipeline on real SARS-CoV-2 Illumina read pairs (nf-core/test-datasets, MIT):

BWA index → seqtk QC and trimming → `bwa mem` and `bwa aln`/`sampe` → samtools sort, fixmate, markdup,
index, stats, depth, mpileup, consensus, CRAM round trip → `bcftools mpileup`/`call`.

Each step runs on a reference (native AArch64 Linux, or a `REF` prefix such as `qemu-aarch64`) and on the
interpreter, Tier-3 and Tier-4. A step passes only if it exits 0 and its stdout is byte-identical to the
reference's. Each engine feeds its own outputs into its later steps.

```
ZIG=/path/to/zig-0.17.1/zig OUNCE_CORE=target/release/ounce-core bash scripts/verify/genomics_tools.sh
```

CI: `.github/workflows/verify-genomics-tools.yml` on `ubuntu-24.04-arm`.

## Dataset

Real sequencing data, nothing simulated:

- reads: 100 read pairs subsampled by nf-core from ENA run
  [`ERR5069949`](https://www.ebi.ac.uk/ena/browser/view/ERR5069949) (study `PRJEB37886`, SARS-CoV-2
  amplicon sequencing, Illumina NextSeq 550);
- reference: GenBank [`MT192765.1`](https://www.ncbi.nlm.nih.gov/nuccore/MT192765.1);
- both fetched from nf-core/test-datasets at commit `e5a49a97`, pinned by sha256 in the script.

## Limits

- The input is tiny: a 29,829 bp genome and 100 read pairs. This says nothing about human-scale data,
  which would pass `run-elf`'s memory and file limits.
- One thread. ounce-core schedules guest threads on one host thread.
- Guest writes stay in memory, so every step writes to stdout. `bwa_index_stdout.c` is an original
  driver that calls upstream `bwa_index()` and streams the five index files.
- `realloc_zero.c` is linked into BWA. Zig 0.17.1 returns NULL from `realloc(NULL, 0)` on this target,
  which made `bwa mem` abort on real AArch64 as well.
- Not covered: bz2 and lzma CRAM codecs, remote files, `fork`-based features.

## Emulator gap found

`faccessat(AT_FDCWD)` with a zero-extended `dfd` returned `EBADF`, which broke CRAM output
([#929](https://github.com/hffgzktbcc-blip/ounce-core/pull/929)).
