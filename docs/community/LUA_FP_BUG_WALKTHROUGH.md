# One real bug: Lua's maths was wrong even when Ounce-Core's engines agreed

**Start here if you want to understand what Ounce-Core actually does.** No installation is needed to follow this recorded example. The experiment happened on **8 November 2026**; this page explains that dated result, not a new test run.

## The problem

Lua 5.4.7 ran a small script through Ounce-Core. The emulator engines completed the test, but some answers were wrong. For example, the historical run reported:

```text
math.sin(1) = 1.1585    # wrong result from the recorded guest run
```

The expected mathematical value, in radians, is about **0.84147**. The Lua test also exposed errors in `math.cos` and `pow`. **Agreement between the engines did not make the answer correct.**

## What Ounce-Core checked

1. The maintainers pinned Lua 5.4.7 and compiled the same test for an Apple Silicon host and for an ARM64 homebrew NRO. (That was in November 2026, before the Switch homebrew runtime was removed on 29 November 2026; today the same check uses a static ARM64 Linux ELF, as in the steps below.)
2. They ran the NRO through the recorded Tier-3, Tier-4 and native paths, then compared the output with the separately built host reference.
3. The mismatch led to a smaller, **5,964-line floating-point instruction test**. Before the fix, **533 lines disagreed**, all for `FNMADD` and `FNMSUB`.
4. The interpreter applied the wrong sign to the product in these fused operations. The fix corrected that calculation and added tests for all four fused multiply-add/subtract forms.
5. In the **8 November macOS ARM64 recorded rerun**, the floating-point test and Lua output matched the host byte-for-byte on the three tested paths.

The important distinction is that **the first engine-to-engine agreement did not establish correctness**. A separately built, native-hardware reference exposed the mistake.

## Inspect the actual evidence (browser only)

- [PR #222 — the bug, correction and review](https://github.com/hffgzktbcc-blip/ounce-core/pull/222) documents what failed and what changed.
- [Floating-point harness report](../verify/fp-instructions/README.md) records the 533 mismatches among 5,964 lines and the bounded successful rerun.
- [Lua 5.4.7 harness report](../verify/lua-harness/README.md) shows the three checked engines and the original mismatching maths results.
- [Test sources and recorded expectations](../verify/fp-instructions/) let you inspect the reference rather than trusting a headline.

## Rerun the *current* code (optional)

This needs Rust, Git, Python 3 and network access (pinned open-source sources are downloaded), plus `qemu-aarch64` for the independent reference (`sudo apt-get install qemu-user` on Debian/Ubuntu). Any computer works; you do **not** need ARM64 hardware, a console SDK, retail firmware, games, keys or a physical console. [Setup and reporting details](../REPRODUCE.md).

```sh
git clone https://github.com/hffgzktbcc-blip/ounce-core.git
cd ounce-core
git rev-parse HEAD  # record the exact code under test

cargo build --release --locked --features native-jit
python3 -m pip install ziglang==0.17.1
python3 scripts/verify_linux_elf.py --harness lua --work target/lua-rerun \
  --engines interpreter tier3 tier4 --qemu qemu-aarch64 --budget 4000000000 \
  --host-cc 'python3 -m ziglang cc' --elf-cc 'python3 -m ziglang cc -target aarch64-linux-musl'
```

This builds the pinned Lua harness for your host and as a static ARM64 Linux ELF, runs the ELF on the three engines and under `qemu-aarch64`, and compares the outputs byte for byte. The original run used the Switch homebrew build and the `fp-instructions` harness, which were removed; `fp-instructions` is not part of the Linux ELF matrix yet. Choose a new `--work` directory if rerunning.

Read `failed` and the per-check results in `<work>/report.json`. Record any difference, skipped check, error or unsupported case, not just the final exit code.

**A fresh run on today's checkout is not a recreation of the original 8 November environment.** Note the exact commit, host, compilers and any changed inputs. To share your observation, use [independent reproduction issue #248](https://github.com/hffgzktbcc-blip/ounce-core/issues/248), including failures.

## What this example does *not* prove

This was a bounded test of a particular Lua version and floating-point cases on one recorded ARM64 host. It does **not** prove that all ARM64 instructions, all Lua programs or arbitrary Linux applications work. The project has **not established a successful outside reproduction** of its published results; a merged PR and the maintainers' own rerun are internal evidence.

For more test results, see the [latest release](https://github.com/hffgzktbcc-blip/ounce-core/releases/latest) and [limits](../LIMITS.md). To test your own program, use the [community verification guide](../COMMUNITY_VERIFICATION_GUIDE.md).
