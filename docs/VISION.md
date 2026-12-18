# Vision

**Understand why programs fail. Show when they work.**

ounce-core is the instrument: an AArch64 Linux ELF emulator and differential
verifier written in safe Rust. It runs a program deterministically and checks
the result against a named outside reference - real ARM hardware first, QEMU
second. Agreement between its own engines is regression evidence, never a
verdict.

The science it serves is a sibling product, not this repo. Assay takes a
paper, thesis or hypothesis, checks its numbers against real data and returns
an honest, rerunnable receipt. ounce-artifacts keeps the evidence - logs,
data, figures, receipts - so this repo stays small. Assay runs on ordinary
tools; ounce-core adds the hardware-anchored Machine Check (engine against
reference) only when a receipt needs execution evidence from real ARM.

## What you get

- **A straight answer about behaviour** - run a program on every engine and
  against a recorded real-ARM reference, and hear plainly whether the results
  agree, with the evidence for each. The most mature part.
- **The first place it breaks** - when something diverges, one bounded report
  tells you the instruction, the registers before and after, and why. Not a
  pile of raw traces.
- **A way in, if ARM64 is new to you** - a playground where you run small
  programs, watch them go instruction by instruction, and collect the evidence
  locally or in the browser.

## Who it is for

Library maintainers first (the sharpest first use: "does my code behave the
same on ARM as on x86?"), then emulator and JIT authors, educators and
researchers. The real test is an ordinary developer solving a problem with it,
not an internal count.

## How we will know it works

These are the acceptance goals, kept from the original plan and worded honestly:

- One outside developer can use it: a library maintainer outside the project
  runs a harness and reports a result in a new issue.
- Static Linux ARM64 programs run as plain `aarch64-linux` binaries on Linux,
  macOS and Windows, with no console SDK (ELF loader plus the Linux system
  calls they need, deterministic mode).
- Instruction-level differential fuzzing runs in CI on a real ARM64 runner:
  every decoder change is fuzzed against hardware.
- A failing run points at one instruction, with registers before and after
  (first divergence).
- A recorded failure replays identically on another machine.
- A visitor steps through a program in the browser playground with no install.
  The conformance seed has passed each engine locally and in hosted Chromium
  (PRs #270 and #269); no outside project has reported a result yet.
- At least one outside emulator project runs the published conformance suite
  and reports results.

## What this project never claims

- Never "proof", "proves" or "proven" for a result. Say "checked against
  \<reference\>" or "evidence".
- No Switch or NRO compatibility claims: the Switch runtime was removed on
  2026-11-29.
- No hardware claim we did not record. A comparison is only as good as the
  reference it names.

## Where the honest answer lives

`docs/LIMITS.md` says what does not work or is not checked, `STATUS.md` says
what is in flight, and `docs/verify/README.md` explains how our own evidence is
produced and checked. Read them before trusting a number.

The long-term ambition is a virtual supercomputer chip: an instrument good
enough that scientific work can be checked through it. This repo is the
instrument; keeping it honest, fast and small is the whole job here.
