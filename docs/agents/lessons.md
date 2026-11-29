# Lessons from divergences

Read this before you run or change a verification suite. Each entry is a divergence or failure that an agent hit and traced to its cause. Do not rediscover these.

## How to add an entry

When a run diverges or fails, and you find the cause:

1. **Write a lesson below:** what you saw, the cause, and the rule to remember. Link the run and the PR or issue.
2. **Add a regression test** that fails before the fix and passes after it. Name the test in the entry. If the fix is not done yet, write `pending` and link the issue.
3. **Add one line to the log at the bottom:** date, symptom, cause, and the test or issue.

Keep entries short and factual. A lesson is the cause and the rule, not the story of the debugging.

## Lessons

### `writev` returned `EBADF` for files, so programs wrote empty files (29 Nov 2026)

- **Seen:** TinyCC under `run-elf` exited 0 but wrote a 0-byte object. The same ELF run natively wrote 902,626 bytes. Nothing failed loudly.
- **Cause:** `sys_writev` accepted only the literal descriptors 1 and 2. musl's `fwrite` and `fclose` flush through `writev`, so every stdio write to a `/tmp` file (or to a `dup` of stdout) returned `EBADF`. TinyCC ignores `fwrite` errors.
- **Found with:** `run-elf --trace-syscalls`, which showed every `writev` on fd 3 returning `-9`.
- **Rule:**
  - A syscall that handles some descriptors must use the same descriptor lookup as `write`/`read`, not compare fd numbers.
  - When a guest's output is wrong but its exit status is 0, trace the syscalls before suspecting the CPU.
- **Fix:** [#673](https://github.com/hffgzktbcc-blip/ounce-core/pull/673). **Test:** `linux::tests::writev_writes_scratch_files_and_duplicated_stdout`. **Found by:** the TinyCC self-compile ([docs/verify/tcc-selfhost/](../verify/tcc-selfhost/README.md)).

### `pmull` harness host build fails on AArch64 hosts (29 Nov 2026)

- **Seen:** on GitHub's `ubuntu-24.04-arm` runner, `differential.yml target=pmull` failed in one second, before any engine ran, with `host build failed; inspect host-build.stderr`. That file ends with `error: unknown CPU: 'armv8'` ([run 46281615476](https://github.com/hffgzktbcc-blip/ounce-core/actions/runs/46281615476)).
- **Cause:** the harness's `cflags` in `docs/verify/differential.json` include `-march=armv8-a+crypto`. On an AArch64 host, `zig cc` reads that as a CPU name and rejects it. On x86-64 hosts the same flag only reaches the cross build, so the problem never showed there.
- **Rule:**
  - A harness flag must build on every host architecture the workflow offers (`linux-arm`, `macos-arm`, x86-64).
  - A harness failure before any engine runs is a build problem. Report it as "not run", never as an engine pass or an engine difference.
- **Fix:** pending, [#674](https://github.com/hffgzktbcc-blip/ounce-core/issues/674). **Test:** pending. The fix should be proven by re-dispatching `target=pmull runners=linux-arm`.

## Log

One line per divergence: date — symptom — cause — test or issue.

- 2026-11-29 — TinyCC wrote a 0-byte object under `run-elf` (exit 0) — `writev` accepted only fds 1 and 2 — `writev_writes_scratch_files_and_duplicated_stdout` (#673)
- 2026-11-29 — `pmull` harness did not build on `linux-arm` — `zig cc` rejects `-march=armv8-a+crypto` on AArch64 hosts — pending (#674)
