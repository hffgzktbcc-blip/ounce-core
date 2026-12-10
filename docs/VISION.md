# Vision

**Understand why programs fail. Prove when they work.**

Ounce-Core is an open-source ARM64 execution, debugging and verification platform, written in safe Rust. It runs selected software on several CPU engines, shows what happened, reproduces failures, and checks results against references (an Apple M3, `qemu-aarch64`, native host builds or a suite's own expected values, depending on the check), keeping enough evidence that anyone can reproduce the answer.

Verification is the product. Ounce-Core is not another emulator promising to run everything. It started as a Switch homebrew runtime; that runtime was removed on 2026-11-29, and Linux ARM64 programs are the focus. The native-execution crate `ounce-nce` powers `run-elf --cpu=native` (`--features nce`) on AArch64 Linux and macOS `-static-pie`. No Switch or Switch 2 compatibility is claimed.

## Three pillars

1. **Ounce-Verify: prove correctness.** Run a program on the interpreter, Tier-3 (a decoded-block cache), Tier-4 (the JIT), compare against a reference (a host build, `qemu-aarch64` or an Apple M3, depending on the check), detect discrepancies, and preserve hashes and reports. *Most mature pillar.*
2. **Ounce-Debug: understand failures.** Reproduce an execution problem, compare historical results, and find where behaviour first diverges. *Demonstrated for one bounded workflow; broader tooling planned.*
3. **Ounce-Learn: make computing understandable.** A practical place to study ARM64 execution, memory, CPU architecture and software verification, one instruction at a time in the browser. *A real WebAssembly interpreter playground now passes local and hosted Chromium checks; see [acceptance and limits](WORKBENCH_UI.md#real-arm64-browser-playground).*

## Who it is for

- **Library maintainers.** "Does my C library behave identically on ARM64 and x86?" Build it, run it, diff it, with no ARM hardware needed to reproduce a report. This is the sharpest first use.
- **Emulator, JIT and binary-translator authors.** Use the differential method and, later, a published conformance suite to find where a model and real hardware disagree.
- **Educators and students.** Study how ARM64 executes with real programs.
- **Researchers.** Reproducible execution evidence with clear limits.

## Evidence, labels and limits

Current numbers and references live in the [evidence table](DETAILS.md#where-each-headline-number-comes-from). What a result does and does not prove, including the four maturity labels, lives in [LIMITS.md](LIMITS.md). What is in flight lives in [STATUS.md](internal/STATUS.md).

The first working week (dated 8 November 2026) found and fixed a prefetch instruction decoded as a load, two fused floating-point instructions with the wrong sign (so `sin`, `cos` and `pow` returned wrong numbers), and a long list of missing vector and CRC instructions. That paragraph is a historical snapshot, not today's scoreboard. The current harness list is in the [differential manifest](verify/differential.json).

## Roadmap

The checkable product steps are tracked in the [generated roadmap](DETAILS.md#the-road-ahead). What is in flight today is in [STATUS.md](internal/STATUS.md). The original acceptance goals remain:

| # | Result | How we will know |
|---|---|---|
| 0 | Prove one outside developer can use it | a library maintainer outside the project runs a harness and reports a result ([in a new issue](https://github.com/hffgzktbcc-blip/ounce-core/issues/new)) |
| 1 | Run static Linux ARM64 programs (ELF loader plus about 40 Linux system calls, deterministic mode) | the verified programs run as plain `aarch64-linux` binaries on Linux, macOS and Windows with no console SDK |
| 2 | Instruction-level differential fuzzer in CI on a real ARM64 runner | thousands of generated sequences per instruction family match hardware; every decoder change is fuzzed |
| 3 | First-divergence report between engines and against a reference | a failing run points at one instruction with registers before and after |
| 4 | Record and replay | a recorded failure replays identically on another machine |
| 5 | Browser playground (WebAssembly build) | a visitor steps through a program with no install |
| 6 | Publish the conformance suite for other emulators | at least one outside project runs it and reports results |

The real test of this vision is an ordinary developer solving a problem they care about, not another internal count.

## Where Switch fits

The Switch homebrew runtime, its first-frame oracle corpus (50 pinned programs) and the Switch-specific services, GPU and audio code were removed on 2026-11-29; they remain in git history. The native-execution crate `ounce-nce` powers `run-elf --cpu=native` (`--features nce`) on AArch64 Linux and macOS `-static-pie`. No Switch or Switch 2 compatibility is claimed.

The real [WebAssembly playground](WORKBENCH_UI.md#real-arm64-browser-playground) and versioned [conformance seed](../conformance/arm64-v0.1.0/README.md) now have local and hosted execution evidence. The seed passed each engine on Linux, macOS and Windows in PR #270. Hosted Chromium and live public-route acceptance passed on PR #269; the conformance seed does not yet have an outside-project result.
