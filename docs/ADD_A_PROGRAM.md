# Add a program as a differential test

**Test a supported ARM64 program and compare what it prints with a separately built reference.** This is how Ounce-Core has exposed incorrect instruction decoding, floating-point sign errors, and missing vector operations. A mismatch tells you something differs; it does not automatically identify which component caused the difference.

## How it works

Compile the same C test twice: once for your host as the reference, and once as a static AArch64 Linux ELF. Run the ELF on Ounce-Core's engines and compare the outputs byte for byte. If they differ, record the first differing output and use targeted tests to investigate where the calculation diverged. You need no ARM64 machine, console SDK or console files; for a quick check of your own program without registering a harness, the [community verification guide](COMMUNITY_VERIFICATION_GUIDE.md) is shorter. Only a bounded subset of Linux programs can run ([limits](verify/linux-elf/README.md)).

A match between emulator engines alone is not hardware validation. Add `--qemu qemu-aarch64` to compare against an independent AArch64 reference.

### You need
- A Rust toolchain and this repository (`cargo build --release`).
- A host C compiler and an AArch64 Linux C compiler; zig provides both (`python3 -m pip install ziglang==0.17.1`).
- An open-source program whose licence permits this, pinned to a commit or release.

## Steps
1. **Pick the program.** Small and deterministic is best: a compression or hash library, a JSON parser, an interpreter. See `docs/verify/` for finished examples (LZ4, xxHash, cJSON, Lua).
2. **Copy the template.** `cp -r docs/verify/_template docs/verify/<name>-harness`. Do not commit the program's sources; the harness entry pins them.
3. **Write `cases.c`.** Call the program on varied inputs (empty, tiny, large, malformed, edge values). Print results as text. Fix any random seed. Print nothing that varies between runs.
4. **Register the harness** in [`docs/verify/differential.json`](verify/differential.json): copy the `lz4` entry and set `name`, `dir`, `files`, the `upstream` repository and commit, and the files to copy from it. The same `host/host_main.c` builds both the host reference and the ELF.
5. **Run it:**
   ```sh
   python3 scripts/verify_linux_elf.py --harness <name> --work target/harness/<name> \
     --engines interpreter tier3 --host-cc 'python3 -m ziglang cc' \
     --elf-cc 'python3 -m ziglang cc -target aarch64-linux-musl'
   ```
   Add `tier4` to `--engines` with a `--features native-jit` build. Raise `--budget` for a large program.
6. **If it differs,** `report.json` in the work directory has each engine's output. An unimplemented instruction stops the run with `unimplemented_insn` and the opcode; an unsupported system call stops with `unhandled_svc` and the syscall number. A silent difference with no stop is a wrong result: run `ounce-core diverge` on the built ELF, or write a tiny test of one instruction with inline assembly and run it on both the host and Ounce-Core, as `docs/verify/fp-instructions` does.
7. **Fix it and add a unit test.** Decoder tests are in `src/cpu/decoder.rs`, semantics tests in `src/cpu/simd.rs` and `src/cpu/interpreter.rs`. Run `scripts/gate.sh`.
8. **Open a PR.** Include the harness, the `differential.json` entry, the pinned version and licence, the result per engine, and what the test does not cover.

## Rules
Commit no keys, firmware, retail software or dumps, and no third-party source you are not allowed to redistribute. Test inputs must be synthetic or from the program's own test data. See [CONTRIBUTING.md](../CONTRIBUTING.md) and [docs/CLEAN_ROOM.md](CLEAN_ROOM.md).
