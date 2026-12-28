# Single-instruction fuzzer: Ounce-Core vs real AArch64 hardware

Runs one A64 instruction at a time on the host CPU and in Ounce-Core's Tier-3 interpreter (`Cpu::step`) with identical
register inputs, then compares every X register, V register, NZCV and FPSR. Two optional families add the memory a load/store
writes (the host data window) and the SVE predicate registers P0-P15 (see "Memory and SVE predicate families"). Hosts: Apple Silicon (macOS) and Linux AArch64 (the `ubuntu-24.04-arm` runner: a Neoverse-N2 or a Neoverse-V3, see "Which Arm chip" below); pick one with the workflow's `runner` input.

**Which Arm chip.** GitHub's `ubuntu-24.04-arm` runner is not always the same chip. Every run from 16 December 2026 on prints one `cpu:` line with its counts (`fuzz_host.c`): `uname -m`, and on Linux the MIDR fields from `/proc/cpuinfo` (`CPU implementer`, `CPU architecture`, `CPU variant`, `CPU part`) plus the model name when the kernel has one - for example `cpu: arch=aarch64 implementer=0x41 architecture=8 variant=0x1 part=0xd49` (`part` `0xd49` is Neoverse-N2, `0xd84` is Neoverse-V3). Older runs have no such line, so which chip they used is not known. Where this page says "Neoverse-N2" about the runner without a run that recorded it, read it as "GitHub's Arm runner".

## Method
- `fuzz_host.c` (this directory). A seeded xoshiro256** PRNG picks a word, then random inputs for X0-X30, NZCV and
  V0-V31. The word goes into a `MAP_JIT` page (`pthread_jit_write_protect_np`, `sys_icache_invalidate`) behind a
  position-independent template that loads all registers, runs the word, and stores all registers back. FPCR is the
  host default (0) and FPSR is cleared before each case. Words that raise SIGILL are reported as `U` lines.
- By default, words are drawn from the Advanced SIMD and scalar FP data-processing space (bits 27:25 = 111), so there are no
  loads/stores, branches or system instructions (`--family mem`, `--family int`, `--family atomic`, `--family branch` and `--family sve` below add loads/stores, integer scalar words, atomics, conditional branches and SVE). Each case picks one of 16 families (scalar FP, three-same, two-reg misc, across
  lanes, three-different, by-element, shift-immediate, scalar variants, permute/extract/copy, modified immediate) and fixes that
  family's top-level bits; the rest are random. Register values are biased: FP special values (NaN/sNaN/inf/denormal/max/
  min) as f16, f32 or f64 lanes, small and edge integers per lane width, random bits, and aliased registers.
- `ounce-core fuzz-replay <trace|->` (`src/fuzz_replay.rs`, safe Rust) reads the trace from a pipe and replays each case in
  the interpreter. Compared: X0-X30 (except x18, below), V0-V31, NZCV, and FPSR.QC. FPSR exception flags
  (IOC/DZC/OFC/UFC/IXC/IDC) are counted separately as "flag-only differences" (the interpreter models them for most FP ops now; see below).
- Run: `cargo build --release && docs/verify/insn-fuzzer/run.sh <seed> <words>`. Nothing is stored on disk (about 1.6 KB per
  case); the same seed and word count reproduce the same trace on the same host.

Without SVE hardware, [tools/sail-oracle](../../../tools/sail-oracle/README.md) builds this same generator with Arm's Sail model in place of the chip (`-DFUZZ_HOST_MODEL`, `--family sve` only).

## Memory, integer and SVE predicate families
`fuzz_host --family mem|int|atomic|branch|sve` (workflow input `family`) adds families on top of the 16 above (`int`, `atomic` and `branch` are described after `mem`). The default family list and its
seeded word sequence are unchanged, and older traces still replay unchanged.

**`mem`: loads and stores, memory contents compared.** Two families: 16 = single-register and pair loads/stores, 17 = AdvSIMD
structure loads/stores. Covered: `LDR`/`STR` (unsigned offset, unscaled `LDUR`/`STUR`/`LDTR`/`STTR`, pre-index, post-index,
register offset with every extend and shift; byte, half, word, doubleword, signed variants, SIMD&FP B/H/S/D/Q), `LDP`/`STP`/`LDNP`/`STNP`
(offset, pre, post; GPR and SIMD&FP, `LDPSW`), `LD1`-`LD4`/`ST1`-`ST4` (multiple structures, single structure, replicate, each with and
without post-index). Any load/store word from `word_mask`/`word_value` is handled the same way.
- The host owns one data page (random bytes in its first 256 bytes before every case) followed by a `PROT_NONE` guard page.
  The harness picks the start address T of the access inside the window (aligned or not), then sets `X[Rn] = T - offset` (mod 2^64) so
  base plus offset lands on T for every addressing mode. A register-offset form keeps a random index register, so the extend and
  shift are exercised by the wrap-around. Every access is at most 64 bytes, inside the window.
- The trace records the window before and after (`M <addr> <hex>` sections); `fuzz-replay` maps a window at the host's address,
  sets the same registers and compares X, V, NZCV, FPSR and every window byte. A mismatch names the first differing address.
- About 1 case in 16 aims at the guard page. The host faults (SIGSEGV on Linux, SIGBUS on macOS), prints an `S segv|bus` line, and
  `fuzz-replay` requires the emulator to fault too ("host faulted ... emulator also faulted" in the summary). An emulator that
  completes the word is a mismatch.
- The harness rewrites registers where the result is architecturally UNPREDICTABLE or cannot be reproduced, and the trace holds
  the word that ran: base register SP or x18 (the host stack, macOS's reserved register) is replaced; register-offset index equal to
  the base is replaced; with writeback, `Rt` (or `Rt2`) equal to the base is replaced for GPRs; `LDP` with `Rt == Rt2` is replaced.
- Not run, reported as `K mem-unsupported` lines and counted in the summary: literal loads, exclusives,
  `STLR`-family, PAC loads, MTE (`STGP`), memory copy/set. Atomics and `CAS` run (see `atomic` below). Prefetch (`PRFM`, `PRFUM`, register form) words that the random
  generator happens to draw do run, but a prefetch has no architectural effect on the compared state, so this proves only that
  the emulator decodes them like the host (allocated or UNDEFINED); exclusives, prefetch behaviour and MTE/PAC remain uncovered.
- A word the host calls UNDEFINED in the load/store group now counts as "emulator runs a word the host calls UNDEFINED" when the
  interpreter decodes it, even though it then faults on the unmapped zero address.

**`int`: integer scalar data processing.** One family covering the two groups that touch only X0-X30 and NZCV: data-processing
(immediate) (add/sub, logical, move wide, bitfield, extract) and data-processing (register) (shifted and extended add/sub, logical,
add/sub with carry, conditional compare and select, one-, two- and three-source). Rules: `ADR`/`ADRP` are not generated (the host's
pc is a JIT page address). Words that would read or write the host's own SP (add/sub immediate and extended register, `ADDG`/`SUBG`,
the destination of a logical immediate) get that register field rewritten to X0-X30 (not x18). Pointer-authentication words
(`PACGA`, the one-source `PAC*`/`AUT*`/`XPAC*` group) depend on per-process keys and `IRG` draws a random tag, so they are skipped as
`K int-nondeterministic <word>` and counted as skipped, not run. Registers and flags are compared, memory is not touched. Most
random words in these two groups are unallocated (about 65% are UNDEFINED on the host), which `fuzz-replay` counts as usual.
Not covered: branches (they leave the one-word template), system instructions and exclusives (still `K mem-unsupported`
under `mem`). Atomics are the `atomic` family below.

Finding from the first runs: the emulator does not run `SMULH` and `UMULH` when the unused `Ra` field is not 11111 (`0x9b40xxxx`,
`0x9bc0xxxx` with `Ra` not 31). The Apple M3 runs them as if `Ra` were 31 (60 of the 62 unimplemented classes in the M3 run; I did not list the other two). Real compilers always emit `Ra` = 31, so it matters only
for hand-made words. It is reported here, not changed. Several hundred more `int` words are unimplemented on Neoverse-N2 than on Apple
(extensions the Apple chip lacks, such as MTE); the per-class list is printed by `fuzz-replay` locally but not kept in the run log, so
I could not check which classes they are.

**`atomic`: LSE atomics and compare-and-swap, memory contents compared.** Words come from three groups: `LD<op>`/`ST<op>`/`SWP`
(and `LDAPR`) of every size and acquire/release form, `CAS`/`CASA`/`CASL`/`CASAL` (byte to doubleword) and `CASP*` (word and
doubleword pairs). They run against the same data window as `mem`: the base register is set to the address itself, aligned to the
access size in 7 cases of 8 and left random (so often misaligned) in the 8th, and about 1 case in 16 aims at the guard page.
Registers, flags and every window byte are compared; a fault on the host must be a fault in the emulator. Exclusives
(`LDXR`/`STXR` and friends) are the `excl` family below.

**`excl`: load/store-exclusives.** `LDXR`/`LDAXR`/`STXR`/`STLXR` (byte to doubleword) and the pair forms, addressed like
the atomics. The host runs `CLREX` before every case, so a load-exclusive is an ordinary comparison and a store-exclusive
must report failure (status 1) and leave memory alone. Should-be-one register fields are set to 11111 and the
CONSTRAINED UNPREDICTABLE register overlaps are rewritten, so those encodings are not covered; nor is `SP` as the base
register.

A store-exclusive that **succeeds** is covered by `TX` lines, one for every four single words: a load-exclusive and then a
store-exclusive of the same size to the same aligned address run back to back. If the host loses the monitor between them
the store fails, which the architecture allows, so the pair is run again from the same state (up to 100 times); a store
that never succeeds is recorded as a failure and compared like any other result. On a Neoverse-N2, seed 20261209,
100,000 single words and 25,000 pairs: 117,128 cases compared and 7,872 guard-page faults agreed, with no difference on
Tier-3 or Tier-4 ([run 52203533886](https://github.com/hffgzktbcc-blip/ounce-core/actions/runs/52203533886)).

First runs, seed 20261209, 100,000 words (92,128 executed, 7,872 aimed at the no-access guard page): registers, flags and
memory matched in all 92,128 executed cases, but the emulator ran 2,098 failing store-exclusives that the chip faulted
(Apple M3; a Neoverse-V3 in [run 49142561872](https://github.com/hffgzktbcc-blip/ounce-core/actions/runs/49142561872) gave the same counts). After the fix: 0 differences on the M3
(interpreter, Tier-3 and Tier-4, seeds 20261209 and 7) and on a Neoverse-N2 (Tier-3 and Tier-4, seed 20261209,
[run 49143069089](https://github.com/hffgzktbcc-blip/ounce-core/actions/runs/49143069089)). The guard page only covers no-access memory, so `excl_fault_probe.c` (this directory) checks a
read-only page as well: a failing `STXR` faulted there too on the M3 (native macOS) and the Neoverse-N2.

Finding from the first runs (seeds 20261209 and 7, 100,000 words each; Apple M3, and seed 20261209 on a Neoverse-N2): an atomic
that is misaligned but stays inside one aligned 16-byte block runs on the chip (about 1,000 cases per seed, all matched), and one
that crosses a 16-byte boundary takes an alignment fault (`SIGBUS`; 580 and 596 cases). The emulator ran the 580 and 596 words;
that was the whole difference (45,752 and 45,837 other cases matched exactly, memory included). The emulator now faults on those
too, and the same two traces give 0 differences on the interpreter, Tier-3 and Tier-4.

Closed: seed 20261209 had one word the emulator could not finish, `0xb8bfc296` (`LDAPR w22, [x20]`): the chip ran it, the emulator faulted. The cause was `LDAPR` (and `LDAPUR`, `STLUR`, `LDAR`, `STLR`) faulting on any misaligned address, while the chip only faults when the access crosses a 16-byte block (about 2% of random `LDAPR` words are misaligned inside a block: 378 and 384 of 20,000 on two seeds). Fixed with the same rule as the atomics; the full seed now has 0 other errors and 0 differences on all three engines (45,753 words compared), and see `docs/verify/sigill-sigbus/` for the 15-form probe.

**`branch`: conditional branches, taken or not taken compared.** Words are `B.cond` (all 16 conditions, random flags), `CBZ`/`CBNZ` (W and X, any register, with 0 over-represented in the inputs), `TBZ`/`TBNZ` (any bit number) and plain `B`, each with the offset fixed at +4 instructions. The host runs them from a third copy of its template (`_br`) that has a landing pad 4 instructions after the word: it records `B 1` if the branch jumped to the pad and `B 0` if it fell through, and every input register comes back unchanged. The replay puts the word between `svc` fillers and checks that the emulator's program counter ends at the same place; registers and flags are compared as usual. `BC.cond` (FEAT_HBC) is generated too: a chip without it gives `SIGILL`, and the emulator must refuse it as well. Not generated: `BL`, `BR`, `BLR`, `RET`, the pointer-authentication branches and `ADR`/`ADRP`, because they write or read an address, and the host's address (a JIT page) is not the emulator's. The branch offset is always the same +4, so this checks the decision (taken or not, which condition) and not the offset arithmetic.

First runs (seed 20261209, 100,000 words): on the Apple M3 the interpreter, Tier-3 and Tier-4 each matched the chip on 81,288 executed words (48,246 taken, 33,042 not taken) with 0 differences; the other 18,712 words are `BC.cond`, which the chip rejects with `SIGILL` and the emulator refuses too. On a Neoverse-N2 (GitHub's `ubuntu-24.04-arm` runner, [run 48364406009](https://github.com/hffgzktbcc-blip/ounce-core/actions/runs/48364406009)) the same seed gave 81,288 matches and 0 differences on Tier-3 and Tier-4. Seed 7 on the M3 and Tier-4: 81,170 of 81,170. To show the check can fail, flipping the host's taken/not-taken answer on every 100th line of the M3 trace gave 819 reported mismatches (`branch: host taken emu not taken`). Unit test: `cargo test --lib branch_taken`. No difference was found, so no emulator change came out of this family.

**`sve`: SVE words with predicates compared.** Words come from the non-memory SVE groups (top byte 04, 05, 25, 44, 45, 64, 65). The
host sets random predicates P0-P15 (`ldr p, [x, #n, mul vl]` as raw `.inst` words, so macOS builds the file unchanged), stores them
after the word and records both (`P` sections); `fuzz-replay` sets the same predicates and compares P0-P15 next to X, V, NZCV and FPSR.
Z registers are compared as the 128-bit V value, which is the whole Z register at this vector length.
- Only a Linux host that reports SVE at VL = 16 bytes qualifies (`prctl(PR_SVE_GET_VL)`; the `ubuntu-24.04-arm` Neoverse-N2 runner
  has 128-bit vectors). Otherwise `fuzz_host --family sve` prints `H sve_vl=N skip=<reason>`, says so on stderr, and `fuzz-replay`
  reports `SKIPPED (host)` and exits 0 (Apple Silicon has no non-streaming SVE).
- The same applies to any SVE word chosen with `word_mask`/`word_value`: it runs with predicates on a qualifying host, and is a
  `K sve-unavailable` / `K sve-vl-not-128` line otherwise.
- Skipped as `K` lines: SVE memory instructions (bit 31 set: contiguous, gather, scatter, prefetch), FFR users (`RDFFR`, `RDFFRS`,
  `SETFFR`, `WRFFR`; first-fault and non-fault loads are memory instructions), and the forms that name SP (`ADDVL`, `ADDPL`,
  `ADDSVL`, `ADDSPL`, scalar `DUP` and `CPY` from register 31): the host's SP is its own stack.
- Predicate inputs are random, including bits that are not significant for the element size (a `.s` operation reads only every
  fourth bit): that is the situation after `ptrue p0.b` followed by `.s` operations, and the architecture says the other bits are
  ignored.

Trace records (additive): `T ... <v> [M <addr> <hex>] [P <16 hex>] => ... <v> [M <hex>] [P <16 hex>]`; `S <segv|bus> <word> <inputs>`;
`K <reason> <word>`; `H sve_vl=<bytes> [skip=<reason>]`. `fuzz-replay` prints `memory cases compared`, `predicate cases compared`,
`host faulted`, `host skipped` and `host SVE vector length` lines when those records occur.

```
gh workflow run nightly-fuzz.yml -f runner=ubuntu-24.04-arm -f family=mem -f words=100000 -f seed=20261205
gh workflow run nightly-fuzz.yml -f runner=ubuntu-24.04-arm -f family=sve -f words=100000 -f seed=20261205
```

### Results of the first runs (branch `fuzz-memory-sve-pred`, 100,000 words each)
Reference: real hardware, `ubuntu-24.04-arm` (Neoverse-N2, VL = 16 bytes) and `macos-latest` (Apple Silicon). Emulator: Tier 3 and Tier 4 replay of
the same trace.

| Run (workflow `nightly-fuzz`) | Host, family, seed | Words the emulator compared | Mismatches | Emulator runs a word the host calls UNDEFINED |
| --- | --- | --- | --- | --- |
| 47622272911 | Neoverse-V3, mem, 20261205 | 61,410 (+4,035 guard-page faults, emulator faulted in all) | 0 | 0 |
| 47622284841 | Apple Silicon, mem, 20261205 | 61,410 (+4,035 guard-page faults, emulator faulted in all) | 0 | 0 |
| 47622279093 | GitHub ARM runner (chip not recorded), sve, 20261205 | 26,193 (P0-P15 compared) | 0 | 0 |
| 47622436969 | Neoverse-N2, mem, 20261206 | 61,087 (+4,126 faults) | 0 | 0 |
| 47622449466 | Apple Silicon, mem, 20261206 | 61,087 (+4,126 faults) | 0 | 0 |
| 47622443382 | GitHub ARM runner (chip not recorded), sve, 20261206 | 26,416 | 0 | 0 |
| 48354785349 | GitHub ARM runner (chip not recorded), int, 20261209 (200,000 words) | 68,929 (70,881 ran on the host; 1,952 words the host runs, the emulator does not implement; 49 skipped) | 0 | 0 |
| local, same commit | Apple M3, int, 20261209 (200,000 words) | 68,929 on Tier 4 (69,439 ran on the host; 510 not implemented, and the 60 of 62 classes I listed are all `SMULH`/`UMULH` with `Ra` != 31; 49 skipped) | 0 | 0 |

These runs are the second pass. The first pass on the same seed, before the fixes, found real emulator differences that the fixes in
this branch correct, each with a regression test that fails without the fix. First pass: runs 47545879732 (GitHub ARM runner, mem),
47545884500 (Apple Silicon, mem) and 47545882168 (GitHub ARM runner, sve), seed 20261205:
- `mem`: 7,200 of 100,000 words that the host calls UNDEFINED and the decoder accepted (register-offset `option<1> = 0`, size 10/11 with
  `opc` 11, PRFM pre/post-index and unprivileged forms, `LDNP` with `opc` 01), then 275 register-offset PRFM words with an unallocated
  option (runs 47622057130 and 47622068508). Memory contents, registers and flags matched in all 61,410 cases from the start.
- `sve`: 2,856 mismatching words (mostly flags; 1 of 26,344 compared cases had a predicate register differ, and the targeted run below found
  98 `WHILE*` words with wrong predicates) and 159 words the emulator ran and the host calls UNDEFINED. Causes: the N/Z/C flags of the
  compare, `BRK*` and predicate-logic S forms did not use the governing predicate; `FCM*` changed NZCV (hardware leaves it alone);
  `PTRUES` set C where the hardware clears it; `WHILE*` stopped at the integer boundary instead of wrapping at the register width
  (run 47621872126, `word_mask 0xFF20E000`: `whilele` at i64::MAX is all-true on hardware); predicated shift-by-immediate read the wrong
  bits and decoded the shift-by-vector and wide forms as immediate shifts; the FP reductions added left to right instead of as a balanced
  tree with the instruction's identity for inactive elements; `BRKAS`/`BRKBS` with the merging bit set are unallocated.

The same seed passing is not independent evidence by itself, because the fixes were made against its mismatches. The seed 20261206
runs above used words the fixes never saw and also show 0 mismatches. The Apple Silicon `sve` run reports `SKIPPED (host)`: there is no SVE to compare with.

## Skipped or excluded
- UNDEFINED encodings (host SIGILL) are not compared. They are replayed only to count words the interpreter runs but the
  host rejects ("emulator runs a word the host calls UNDEFINED").
- Hosts without FEAT_BF16 or FEAT_I8MM (for example an M1 runner): `fuzz_host` prints `F missing=bf16`, `F missing=i8mm` or
  `F missing=bf16,i8mm` as the first line of the trace. `fuzz-replay` then counts a `U` word that the interpreter runs as
  "host lacks optional feature (skipped)" instead of "emulator runs a word the host calls UNDEFINED", but only when the word is a
  BF16 (`BFCVT`, `BFCVTN`, `BFMLAL`, `BFDOT`, `BFMMLA`) or I8MM (`SMMLA`/`UMMLA`/`USMMLA`, mixed-sign dot by element) form whose
  feature the header lists. Any other word the host rejects still fails the run. A missing, empty or unknown feature list
  (anything but `bf16` and `i8mm`) is a parse error (exit 2). Evidence: `docs/verify/insn-fuzzer/fuzz_host.c:9,460-470`,
  `src/fuzz_replay.rs:5,70-91,673-686,864-880,1002-1004`.
- x18 is not compared: macOS reserves it and may clear it, so the input is fixed at 0 and the output ignored.
  (This showed up as a false mismatch in the first 1M-word run: 5 mismatches, all x18.)
- Architecturally UNPREDICTABLE / implementation-defined results: none were excluded individually. The covered space
  has none that Apple Silicon deviates from in these runs; if one appears it would show as a mismatch to triage by hand.
  The estimate instructions (FRECPE/FRSQRTE) are fully specified and were not excluded.
- Words the interpreter does not decode (`Unimplemented`) are counted as coverage gaps, not mismatches.

## Results (origin/main ee81202 plus the fixes in this branch)
Final state, seeds 1, 2, 3, 11, 12, 20261108, 21, 22, 1,000,000 words each:

| | words |
|---|---|
| generated | 8,000,000 |
| host SIGILL (UNDEFINED) | 4,777,660 |
| host executed | 3,222,340 |
| interpreter `Unimplemented` | 359,291 (about 690 encoding classes per seed; was 1,288,396 before the class work below) |
| interpreter executed and compared | 2,863,049 (about 2,010 distinct classes per seed) |
| exact match (X, V, NZCV, QC) | 2,863,049 |
| mismatches | 0 |
| executed words whose FPSR exception flags differ from the host | 367,032 (not modelled at the time of this run, not counted as mismatches) |
| words the interpreter runs but the host calls UNDEFINED | 0 |

### Mismatches found and fixed
On origin/main, seed 20261108, 400,000 words (161,160 host-executed, 97,499 interpreter-executed): 505 mismatches and 783
words accepted by the decoder that the host rejects. Triage (all were emulator bugs, none a fuzzer or ISA subtlety):

1. **Half-precision scalar FP decoded as single precision** (about 500 mismatches). FCSEL, FCMP, FP one-source, FRINT and FP/int
   conversions accepted ftype 3 and computed in single precision. Now `Unimplemented`. Commit "Decoder: do not decode
   half-precision ...", test `fuzz_half_precision`.
2. **Decoder accepts UNDEFINED scalar FP encodings** (783 words): M/S bits ignored on FADD/FMUL/..., FCMP's op field ignored, SCVTF/
   UCVTF/FCVTA* with nonzero rmode, FMOV general<->FP with mismatched sf/type. Commit "Decoder: reject scalar FP encodings ...",
   test `fuzz_fixed_bits`.
3. **FMUL/FMLA/FMLS by element picked the wrong NaN operand** (3 mismatches in 400k). Operand order was left to the compiler.
   Fixed with explicit Arm FPProcessNaNs order shared with the three-same code. Test `fuzz_nan_order`.
4. **Scalar FNMUL picked the wrong NaN operand** (3 mismatches in seed 11, 2 in seed 21 after fixes 1 to 3). Same root cause.
   Scalar FADD/FSUB/FMUL/FNMUL/FDIV/FMAX/FMIN/FMADD family now use explicit NaN order, FMADD addend first with the 0*inf default
   NaN case. Test `fuzz_scalar_nan` (expected values are what the host returned).

## Classes implemented from fuzzer coverage gaps
Ranked by `Unimplemented` word count over seeds 1 to 3 (481,591 words): integer three-same 41%, two-register misc 20%, by-element
16%, scalar FP16 about 7%, copy/other, shift. `fuzz-replay --filter MASK:VALUE` (repeatable) counts executed and exactly matching
words in a class.

1. **Integer three-same** (SHADD/UHADD, SRHADD/URHADD, SHSUB/UHSUB, SQADD/UQADD, SQSUB/UQSUB, S/URSHL, S/UQSHL, S/UQRSHL,
   S/UABD, S/UABA, MLA/MLS, PMUL, SQDMULH, SQRDMULH) plus the scalar three-same forms (all sizes of the saturating add/sub/shift,
   SQDMULH/SQRDMULH, D-sized compare/add/shift). QC is modelled. Seeds 1 to 8, 1M words each: 222,144 executed words of the new
   vector opcodes; scalar forms (new opcodes only) 221,708 words over 96 seeds. 0 mismatches. Test
   `fuzz_insn_tests::integer_three_same_classes`.
2. **Integer two-register misc**: SUQADD, USQADD, CLS, CLZ, RBIT, SQABS, SQNEG (vector and the scalar saturating forms), SHLL/SHLL2.
   Seeds 1 to 24: 269,877 executed vector words, 0 mismatches. The scalar SUQADD/USQADD/SQABS/SQNEG forms are rare in the
   fuzzer's output (220 executed words in 8M), so they are lightly tested. Test `fuzz_insn_tests::integer_two_reg_misc_classes`.
3. **By-element integer, dot product, FMULX**: MUL, MLA, MLS, SQDMULH, SQRDMULH, S/UMULL, S/UMLAL, S/UMLSL, SQDMULL, SQDMLAL,
   SQDMLSL by element, scalar SQDMULH/SQRDMULH/SQDMULL/SQDMLAL/SQDMLSL by element, SDOT/UDOT (by element and vector), vector
   FMULX (three-same and by element). Seeds 1 to 16: 266,727 executed vector words, 0 mismatches; scalar by element: 214,000
   words (seeds 17-24 and 301-380), 0 mismatches. Test `fuzz_insn_tests::by_element_dot_and_fmulx_classes`.
   Scalar FP by-element (FMUL/FMLA/FMLS/FMULX Sd/Dd) and scalar FMULX were not implemented when this run was recorded; scalar half-precision and by-element forms have been added since (see the [CHANGELOG](../../../CHANGELOG.md)).
4. **FP round, convert and estimate two-register ops** (vector, f32 and f64 lanes): FRINTN/P/M/Z/A/X/I, FRINT32Z/32X/64Z/64X,
   FCVTNS/NU/MS/MU/AS/AU/PS/PU, FRECPE, FRSQRTE, URECPE, URSQRTE. Seeds 1 to 16: about 314,000 executed words of the group,
   0 mismatches (the estimates, FRECPE/FRSQRTE/URECPE/URSQRTE, are about 19,000 of those words in 8M generated, so they are the
   most lightly tested part). The default-FPCR path was fuzzed; under non-default FPCR the ops flush denormal inputs under FZ and
   FRINTX/FRINTI/FRINT32X/FRINT64X honour RMode, but those paths and DN were not fuzzed. Scalar forms (FCVTNS Sd, FRECPE Sd, ...)
   and half precision were not implemented when this run was recorded; scalar half precision and the FEAT_FP16 SIMD forms have been added since (see the [CHANGELOG](../../../CHANGELOG.md)). Test `fuzz_insn_tests::fp_round_convert_estimate_classes`.
   Decoder gap found on the way: FRINTA (opcode 11000, U=1) was missing.
5. **FRECPS and FRSQRTS** (vector, f32 and f64). The first operand is negated before NaN processing (so its NaN returns with
   the sign flipped), and FRSQRTS halves before rounding so `(3 - a*b) / 2` does not overflow early; the fuzzer found both.
   Seeds 1 to 96: 209,840 executed words, 0 mismatches after those two fixes (3,707 mismatches before). Under non-default FPCR
   they take the default-rounding path (untested). Test `fuzz_insn_tests::fp_recip_step_classes`. FMAXP/FMINP/FMAXNMP/FMINNMP were
   already implemented on main.

## FPCR modes
`fuzz_host --fpcr-mix` runs each random case under one of 10 FPCR values (default, FZ, DN, FZ+DN, RMode RP, RM, RZ,
FZ+DN+RZ, FZ16, and FZ+DN+FZ16+RZ), prints `TF <fpcr> ...` lines, and `fuzz-replay` replays each under the same FPCR and prints a per-FPCR table
(executed, value mismatches, flag-only differences) and the classes with flag-only differences.
Seeds 101-124, 1M words each (about 9.7M host-executed, 8,647,219 emulator-executed, 533,801 of them in the FRINT*/FCVT*/
FRECPE/FRSQRTE/URECPE/URSQRTE/FRECPS/FRSQRTS classes): 0 value mismatches and 0 flag differences in every mode, about 1.08M
executed words per mode. Before the fixes below, 8 seeds gave 7 value mismatches (3 at RM, 3 at RZ, 1 at FZ+DN+RZ; all scalar
SCVTF/UCVTF) and 12,028 flag-only differences spread evenly over the modes. Fixed:
1. Scalar `SCVTF`/`UCVTF Sd/Dd` ignored FPCR.RMode (the vector forms were right).
2. Scalar `SCVTF/UCVTF/FCVTZ*` and scalar `FABD` raised no exception flags at FPCR 0 (the soft path was only used for non-default FPCR).
3. Scalar FP by-element computed the unread upper lanes, which raised flags (IXC/IOC) the host does not.
4. `FRINT32Z`/`FRINT64Z` raise IXC when the result is inexact, like the X forms.
Tests in `src/cpu/fuzz_insn_tests.rs`: `scalar_convert_honours_rmode_and_flags`, `fabd_scalar_raises_inexact_at_default_fpcr`,
`scalar_fp_by_element_ignores_unread_lanes_for_flags`, `frint32z_raises_inexact`.
Still untested by the recorded random-mode run above: FZ16 and half precision. Later targeted Apple M3 runs covered the
implemented scalar FP16 forms and FZ16 (see the v0.11.0 and v0.12.0 changelog evidence). Trap enables, FPCR bits other than
FZ, DN, FZ16 and RMode, and flags of instructions the interpreter reports as unimplemented remain outside this fuzzer's claims.

## Targeted classes (`--word-mask` / `--word-value`)
`fuzz_host --word-mask M --word-value V` forces the bits in M to V in every generated word, so a rare encoding class can be
fuzzed in volume (the random families reach FCADD about 0 times per million words). With `--fpcr-mix`, 8 seeds x 400,000 words
per class, host vs interpreter, all FPCR values of the mix (`fuzz_host.c` uses 10 today; an earlier version of this line said 8):

| class (mask:value) | executed | value mismatches | flag-only differences |
|---|---|---|---|
| FCADD .2S/.4S/.2D (`0xbf20ec00:0x2e00e400`) | 1,024,258 | 0 | 0 |
| SQRDMLAH/SQRDMLSH vector (`0xbf20f400:0x2e008400`) | 1,500,888 | 0 | 0 |
| FCVTXN/FCVTXN2 vector (`0xbf3ffc00:0x2e216800`) | 798,753 | 0 | 0 |
| FCVTXN scalar (`0xff3ffc00:0x7e216800`) | 800,772 | 0 | 0 |
| FMOV vector immediate half precision (`0xbff8fc00:0x0f00fc00`) | 3,200,000 | 0 | 0 |
| FRECPE/FRSQRTE scalar S/D (`0xdfbffc00:0x5ea1d800`) | 3,200,000 | 0 | 0 |
| FRECPS/FRSQRTS scalar S/D (`0xff20fc00:0x5e20fc00`) | 3,200,000 | 0 | 0 |
| FRINT32Z/32X/64Z/64X scalar (`0xff3e7c00:0x1e284000`) | 1,801,223 | 0 | 0 |

### Targeted classes and the edge corpus in the nightly workflow
A manual run of the `Nightly instruction fuzz` workflow takes the same inputs on Apple Silicon or Linux AArch64 hardware
(`runner`), compares the host with Tier-3 and Tier-4, and writes the extras into the log header and the run summary:

```
# one encoding class (both inputs, hex; the seed and words are as before)
gh workflow run nightly-fuzz.yml -f runner=ubuntu-24.04-arm -f seed=20261202 -f words=100000 \
  -f word_mask=0x1f0003ff -f word_value=0x11000064
# the fixed floating-point edge-case corpus (see ../fp-edge/README.md); seed and words are ignored
gh workflow run nightly-fuzz.yml -f runner=ubuntu-24.04-arm -f corpus=edge
```

`word_mask` and `word_value` must be given together as `0x` plus 1 to 8 hex digits, and not with `corpus`; otherwise the run
exits 2 before fuzzing. A masked or corpus run skips the host-less engine-vs-engine pass, which uses neither. The schedule is
unchanged. Other hosts differ from Apple in implementation-defined ways, so a mismatch on `ubuntu-24.04-arm` fails the run and
needs reading by hand; only the scheduled macOS run opens an issue.

## TestFloat vectors (`--vectors`)
`fuzz_host --vectors OP --rmode R` replays [Berkeley TestFloat](http://www.jhauser.us/arithmetic/TestFloat.html) 3e vectors
on the host CPU. It reads `testfloat_gen` lines (`a [b [c]] result flags`, hex) on stdin, loads the operands into V0 to V2 (or
X0), runs the matching instruction under the FPCR rounding mode (`--fz` also sets FPCR.FZ) and prints the usual trace, so
`fuzz-replay` replays it unchanged. **The host CPU is the reference.** TestFloat's own result column is only compared for
information: `fuzz_host` counts the lines where it differs from the host (value and exception flags) on stderr and prints the
first ten as `X` lines. It never decides pass or fail, because TestFloat follows SoftFloat's ARM-VFPv2 rules, which can differ
from a real CPU (flush-to-zero, NaN payloads, out-of-range conversions).

```
testfloat_gen -level 1 -rnear_even f32_add | fuzz_host --vectors f32_add --rmode near_even | ounce-core fuzz-replay --engine tier4 -
```

| TestFloat function | instruction | rounding modes |
|---|---|---|
| `f32/f64_add`, `_sub`, `_mul`, `_div`, `_sqrt`, `_mulAdd` | FADD FSUB FMUL FDIV FSQRT, FMADD (a*b+c) | `near_even` `minMag` `min` `max` via FPCR.RMode |
| `f32_to_f64`, `f64_to_f32` | FCVT | same (`f32_to_f64` is exact) |
| `f32/f64_to_i32/i64/ui32/ui64` | FCVT{N,Z,M,P,A}{S,U} | the instruction carries the mode, `near_maxMag` is FCVTA |
| `i32/i64/ui32/ui64_to_f32/f64` | SCVTF, UCVTF | `near_even` `minMag` `min` `max` via FPCR.RMode |
| `f32/f64_roundToInt` | FRINT{N,Z,M,P,A}; `--exact` (workflow op `_roundToInt_exact`) FRINTX | `near_maxMag` is FRINTA, not with `--exact` |
| `f32/f64_eq`, `_lt`, `_le` (+ `_eq_signaling`, `_lt_quiet`, `_le_quiet`) | FCMP (eq, `_quiet`) or FCMPE, read from NZCV | none |

Not covered: f16, f128/extF80, `rem`, round-to-odd and `near_maxMag` for arithmetic (FPCR has no such mode). The workflow
generates with `-tininessbefore`, because AArch64 detects underflow before rounding; this changes only TestFloat's flags column.

TestFloat is not in this repository. A manual run of the `Nightly instruction fuzz` workflow with `testfloat=true` downloads
`TestFloat-3e.zip` and `SoftFloat-3e.zip` from jhauser.us, checks pinned sha256 sums, builds `testfloat_gen` in the runner's
temp directory, and for every function and rounding mode replays `-level 1` vectors against Tier-3 and Tier-4. Level 1 has
46,464 vectors for two-operand functions and 6,133,248 for `mulAdd`, so `mulAdd` keeps every 64th vector. A run stops
starting new cases after 20 minutes and lists what it skipped; it records vector counts, mismatches and the CPU model.

```
gh workflow run nightly-fuzz.yml -f runner=ubuntu-24.04-arm -f testfloat=true
gh workflow run nightly-fuzz.yml -f runner=macos-latest -f testfloat=true -f testfloat_ops=f32_add,f64_to_i32 -f testfloat_fz=true
```

Results, 2 Dec 2026, commit 4085b46, defaults (level 1, all 40 functions, 149 function/rounding-mode cases, 2,599,152
vectors, `mulAdd` every 64th): the host executed every vector, and Tier-3 and Tier-4 matched the host exactly on every one
(0 mismatches, 0 flag-only differences) on both hosts: [Linux AArch64, Neoverse-N2](https://github.com/hffgzktbcc-blip/ounce-core/actions/runs/46924818609)
(374 s) and [Apple M1 VM](https://github.com/hffgzktbcc-blip/ounce-core/actions/runs/46924826693) (513 s). TestFloat's own result
column differed from the host only for `f32_mulAdd` and `f64_mulAdd` (70 and 62 vectors per mode on Neoverse-N2, 77 and 56 on
M1). In the first ten logged per case, both a product operand and the addend are NaNs: SoftFloat's ARM-VFPv2 rules return the
product operand's NaN, the hardware returns the addend's (the remaining vectors were not read one by one). Exception flags never differed.

FZ pass, 6 Dec 2026, commit `343b6fd`, `testfloat_fz=true` (every case repeated with FPCR.FZ set, so 5,198,304 vectors per runner): the host executed every vector, and Tier-3 and Tier-4 matched the host on all 596 comparisons (149 cases, FZ off and on, two tiers; 0 mismatches, 0 flag-only differences) on [Neoverse-N2](https://github.com/hffgzktbcc-blip/ounce-core/actions/runs/47623084922) and the [Apple M1 VM](https://github.com/hffgzktbcc-blip/ounce-core/actions/runs/47623086331). With FZ set, TestFloat's own result column differs from the host in 63 cases per runner (`mulAdd` and `roundToInt`, rounding modes `min`/`max`); that column is informational because TestFloat's reference model does not flush denormals, and the emulator agrees with the host.

`testfloat_stride=N` keeps every Nth vector and `testfloat_fz=true` repeats every case with FPCR.FZ set. A mismatch against
the host fails the run.

## Not covered (explicit)
- System instructions, SME and crypto are not in the default word space; integer scalar data-processing is only in `--family int`; only conditional branches and `B` are covered (`--family branch`), not `BL`, register branches or link-register values. Loads/stores are covered only by `--family mem` (see above): atomics, exclusives, prefetch, literal loads, PAC and MTE loads/stores, memory copy/set and unprivileged-alias behaviour beyond the address calculation are not covered. Memory is compared only inside a 256-byte window of ordinary anonymous memory with the traced addresses; there is no check of alignment faults, device memory, memory ordering, or access beyond the window.
- SVE is not in the default word space. `--family sve`, or an SVE class chosen with `word_mask` and `word_value` on a Linux host with a 128-bit vector length, compares X0-X30, V0-V31 (the whole Z register at VL = 128), P0-P15, NZCV and FPSR.QC. Not covered: FFR and every first-fault/non-fault word, SVE loads/stores, a vector length other than 128 bits, and SP-naming forms. On Apple Silicon (no SVE) SVE words are skipped, not compared. Runs made before this change left the predicates at zero.
- Encoding classes the interpreter reports as unimplemented (BF16 and I8MM are implemented, so they are no longer on this list; top classes by count:
  0x4f00fc00, 0x0f00fc00, 0x6e20f800 in the recorded run; see the current summary the tool prints). FEAT_FP16, FCMA and
  RDM support is partial; unsupported forms remain coverage gaps.
  That is about 11% of the words the host executes in this space (was 40%). The largest remaining groups are scalar FP16
  (about a third of it), the FEAT_FHM widening FMLAL/FMLSL(2), FCVTN/FCVTL/FCVTXN half-precision and round-to-odd forms, scalar
  FP by-element and scalar two-register FP ops, and some shift-immediate forms.
- FPCR is 0 unless `fuzz_host --fpcr-mix` is used (see "FPCR modes"). The mix includes FZ16; trap enables are not fuzzed.
- FPSR exception flags (IOC, DZC, OFC, UFC, IXC, IDC) are modelled and compared separately from value/QC mismatches.
- Tier-3 and Tier-4 are covered by the section "Tier-3 and Tier-4" below.
- Other vector FP paths in `interpreter.rs` (`SimdVec4S`, the 2D paths) still use plain Rust `+`/`*` on NaN inputs; they
  matched in these runs but depend on the compiler keeping operand order. The default-NaN result of `0 * inf` relies on
  the host being AArch64 (x86 hosts produce a different default NaN).
- Random inputs reach rare cases (exact ties, overflow boundaries, saturation edges) only by chance; the biased values help but
  are not exhaustive. 0 mismatches over 1.9M executed words is evidence, not proof.

## Tier-3 and Tier-4

`fuzz-replay --engine interp|tier3|tier4` runs each word through the chosen engine and compares it with the host trace.
`fuzz-replay --engine-vs-engine --seed N --count M` needs no host: it compares Tier-3 and Tier-4 with the interpreter on random
words, so it runs on any OS. `run_tiers.sh [words] [seed]` does both (host replay only on Apple Silicon macOS) and exits non-zero on
any difference. The seed defaults to `$FUZZ_SEED`, else today's UTC date × 1000, and the script prints the three seeds it used.

Results (release build):
- Engine vs interpreter: 2M words (8 seeds x 250k) and 3 x 200k in the script run, 0 mismatches for Tier-3 and Tier-4.
  Tier-4 ran about 75% of the words natively; the rest fell back.
- Host replay, 200k words per seed, seeds 1 to 4 through interp, tier3 and tier4: 0 mismatches, 0 emulator errors.
- Harness check: a deliberate bug in the Tier-3 add/sub-immediate overflow flag was caught, then reverted.

Same limits as above: only the instruction classes the interpreter implements, FPCR 0 unless `--fpcr-mix` is used.

## CI qualification

`.github/workflows/differential.yml` runs `run_tiers.sh 20000` in an independent
Apple Silicon job on runtime/verification changes and the weekly schedule. The
seeds are derived from the run's UTC date (date × 1000, plus 0–2), not a
constant, so the scheduled run does not replay the same 20,000 words every time;
the script prints the seeds and `FUZZ_SEED=<seed>` reproduces a run. The first
seed compares Tier-3/Tier-4 with both the interpreter and the hardware trace; the
other two compare with the interpreter. The hardware replay covers the default,
`mem`, `int`, `atomic` and `branch` families under mixed FPCR values (SVE is left
out: no Apple Silicon has it). The job requires arm64, preserves
pipeline failures, and uploads the run log and per-engine replay summaries even
on failure.

The first [hosted job](https://github.com/hffgzktbcc-blip/ounce-core/actions/runs/42521905867/job/128857024677) passed on 2026-11-08; the [execution excerpt](ci-2026-11-08.log) retains the seed counts and zero-mismatch summaries.
It covers single instructions with the exclusions above, not generated sequences
or exhaustive coverage of every family. Reproduce with the same script locally.

## Failure exits and incomplete inputs

`fuzz-replay` returns 2 for an empty trace, a trace read/parse error, an unavailable
engine, or zero requested generated cases. It returns 1 for value mismatches,
execution errors, or an encoding accepted by the engine that the reference marks
UNDEFINED. Zero mismatches from zero input is not a passing run. Coverage gaps
remain separately counted; a successful run does not imply all encodings executed.
The contradictory-UNDEFINED regression test intentionally supplies a synthetic
reference to verify the failure exit; it is not a hardware observation.

## Retained first differences and replay

`fuzz-replay --engine tier3 --first-difference NEW-DIR reference.trace` retains the
first value mismatch with exact before/reference/actual state and replay bytes.
`replay-instruction NEW-DIR` validates those bytes and reports reproduction
separately from agreement with the reference. See the [command guide and real
hardware case](../../INSTRUCTION_DIAGNOSIS.md). This is bounded single-instruction
diagnosis, not an arbitrary program's first divergent instruction.
