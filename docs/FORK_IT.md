# Fork it and try it

A fork is your own copy. You can build, change and rerun checks there without write access to this repository, then open a pull request if something is worth sharing. You do not need to be assigned an issue first.

After you fork (use the Fork button on GitHub), this path is about two minutes plus compile time:

```bash
git clone https://github.com/<your-username>/ounce-core.git
cd ounce-core
cargo build --release --locked
cargo run --release --locked -- run-elf tests/linux-elf/bin/hello.elf
cargo test --release --locked
```

A clean `hello.elf` run prints `hello from aarch64 linux` on stdout, a short `[run-elf] engine=Tier-3 ...` line on stderr, and exits 0.

To rerun the verify suite on your fork: open the fork's **Actions** tab and enable workflows if GitHub says they are not being run ([workflows do not run on a fork until you enable them](https://docs.github.com/en/actions/reference/workflows-and-actions/events-that-trigger-workflows)). Then open **Differential verification** and choose **Run workflow** (`workflow_dispatch`). Leave the target as `default` for the usual Linux ELF and library run, or name a harness (`lz4`, `sqlite`, `lua`, …) or a `scripts/verify/<name>.sh` suite. To run the 108 published known-answer checks, dispatch the **CI** workflow the same way (that also expands the full OS matrix, so it is heavier). [Scheduled workflows stay off on forks by default](https://docs.github.com/en/actions/how-tos/manage-workflow-runs/disable-and-enable-workflows); leave them off unless you want those minutes. See [manually running a workflow](https://docs.github.com/en/actions/how-tos/manage-workflow-runs/manually-run-a-workflow).

Starter ideas, all against real files on current `main`:

- Add a syscall: constants and the `Process::dispatch` match in [`src/linux/syscalls.rs`](../src/linux/syscalls.rs).
- Add a Linux ELF program or verify target: [Add a Program](ADD_A_PROGRAM.md), [`docs/verify/linux-elf/`](verify/linux-elf/README.md) and [`docs/verify/differential.json`](verify/differential.json).
- Add or tidy a published known-answer check under [`docs/verify/paper-checks/`](verify/paper-checks/README.md).
- Try the local workbench: `cargo run --release --locked -- ui` ([`src/lab.rs`](../src/lab.rs), [`docs/WORKBENCH_UI.md`](WORKBENCH_UI.md)).
- Add a small `tests/linux-elf` fixture and wire it through the existing runner tests.
