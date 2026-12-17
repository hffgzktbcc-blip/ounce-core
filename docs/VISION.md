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

## The three things it is for

- **Verify** - run a program on every engine and against a recorded reference,
  and say plainly whether the results agree. The most mature part.
- **Debug** - one bounded workflow: where did it diverge, and why? A
  first-divergence report, not a pile of raw traces.
- **Learn** - a playground for people who are new to ARM64, with evidence
  collected locally and in the browser.

## Who it is for

Library maintainers first (the sharpest first use: "does my code behave the
same on ARM as on x86?"), then emulator and JIT authors, educators and
researchers. The real test is an ordinary developer solving a problem with it,
not an internal count.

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
