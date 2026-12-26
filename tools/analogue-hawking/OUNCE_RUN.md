# Running `hawking_tw.py` under ounce-core (small config)

`ounce_twa_small.py` imports `hawking_tw.py` (unchanged) and runs `make_cfg(tmax=4.0, nsnap=3)`: a noise-free
stationarity check, then two noisy batches of 4 trajectories from `SeedSequence(2026).spawn(2)`. It prints shapes and
sha256 of every result array, with no timings, so outputs can be compared with `cmp`. No multiprocessing.

**Machine Check:** ounce-core (interpreter/tier3/tier4, one shared decoder) printed same output to the same Ubuntu 24.04 arm64 rootfs on a real Apple M3 (docker linux/arm64), live 2026-12-09, small config (N=512, 8 trajectories, t=4).

**Science Check:** Not re-checked here. The 2 Dec run (x86-64, outside ounce-core, recorded: analogue-hawking/2026-12-02) compared the model with Bogoliubov theory and dispersion kinematics. It checks the model and numerics only, not real black holes.

## What was run

- Reference: native Python in `ubuntu:24.04` (linux/arm64, digest `sha256:168a88cc...c7391`) on a real Apple M3, Python 3.12.3, numpy 1.26.4, scipy 1.11.4,
  `OPENBLAS_NUM_THREADS=1 OMP_NUM_THREADS=1 OPENBLAS_CORETYPE=ARMV8`. stdout saved as `m3.txt`.
- ounce-core at `3759bf0`, `cargo build --release --features native-jit`, `run-elf <rootfs>/usr/bin/python3.12 --cpu=<engine> --root=<rootfs> --deterministic --inherit-env --max-insns=1000000000000 -- /work/ounce_twa_small.py`, same env.
- Result: `cmp m3.txt out_<engine>.txt` exited 0 for interpreter, tier3 and tier4 (sha256 `a1bc6d24...91a65`). Each engine reported 5,153,264,108 instructions and 16,907 system calls.
- The noise-free residual `max |dens/n - 1|` was 1.641e-13 (mark: below 1e-10).

## Notes

- Without `--features native-jit`, `--cpu=tier4` falls back to Tier-3, so the Tier-4 run needs that build.
- The default instruction budget (2,000,000,000) stopped every engine (exit 73), so `--max-insns` is given to all three.
- The stationarity line mirrors `selftest()` check 2 (`noise=False, wigner=False`). With the Wigner flag on and no noise, nothing compensates the `g/dx` Wigner shift, so that flow is not stationary (residual 3.088e-03, printed as an info line).
- Python asked for epoll once; ounce-core returned `ENOSYS` and Python carried on.
- The engines ran at the same time on 8 cores (132 s, 137 s, 150 s), so those times are not a speed comparison.
- The shared decoder means engine agreement is regression evidence only. The M3 run is the reference.
- Not compared with the 2026-12-02 archive: different CPU, libraries and config.

Archive: `analogue-hawking/2026-12-09-ounce-core/` in `hffgzktbcc-blip/ounce-artifacts`.

## The full-length run (t = 150)

`ounce_twa_full.py` runs `hawking_tw.py`'s own simulation, unchanged, one batch of 250 trajectories at a time with the
seeds of its `run` command, and prints one sha256 per trajectory. The [verify-hawking workflow](../../.github/workflows/verify-hawking.yml)
uses it on an ARM64 runner with Ubuntu's own Python, NumPy and SciPy:

- every batch of the three cases (horizon and two no-horizon controls) runs natively;
- the first 20 trajectories of each batch run again under ounce-core (Tier-3, the default) and must be identical, one
  by one: 480 of the 6,000, each to t = 150;
- the window statistic of `hawking_tw.py` is computed for the 2,000 trajectories per case of seed 2026, and again for
  8,000 per case of seed 2028, natively. The pass mark is written in the script: the horizon value at least 3 sigma
  below zero and both controls within 2 sigma of zero.

On another ARM64 Ubuntu 24.04 machine, one slice of one batch:

```bash
python3 -B tools/analogue-hawking/ounce_twa_full.py batch horizon 0 2026 --rows 20 > native.txt
ounce-core run-elf /usr/bin/python3.12 --root=/ --inherit-env --max-insns=1000000000000 -- \
  -B "$PWD/tools/analogue-hawking/ounce_twa_full.py" batch horizon 0 2026 --rows 20 > ounce-core.txt
cmp native.txt ounce-core.txt
```

It checks a computer model and the emulator. It is not a measurement of any black hole.
