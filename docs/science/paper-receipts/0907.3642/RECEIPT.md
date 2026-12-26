# Receipt: H2 ground-state energy (STO-3G) from the integrals OpenFermion ships (arXiv:0907.3642)

| Box | Result |
| --- | --- |
| **Machine Check** | **Matched (Tier-3).** ounce-core printed the same 1829 bytes as `qemu-aarch64` running the same script on the same guest root (`cmp` exit 0). The reference is another emulator on an x86-64 host, not a real Arm chip. |
| **Science Check** | **Within tolerance.** Total energy −1.137270 Ha against a published −1.137314 Ha: difference 4.4e-5 Ha, tolerance 1e-4 Ha. |

The script builds the 4-qubit Jordan-Wigner Hamiltonian (15 Pauli terms) with OpenFermion, reading
its data file with h5py, and diagonalises the 16 by 16 matrix with numpy. The ground state holds
2 electrons.

## Pass mark

Committed with the script in `d89f8dbde`, before the first run. The value and tolerance were not
changed afterwards.

- Source read: J. Du, N. Xu, X. Peng, P. Wang, S. Wu, D. Lu,
  [arXiv:0907.3642v2](https://arxiv.org/abs/0907.3642v2), the matrix in Eq. (1) and the line under
  it: minimal STO-3G basis, nucleus distance 1.4 a.u., electron energy only, theoretical eigenvalue
  −1.8516 a.u. The journal version was not read.
- Compared quantity: total energy, −1.8516 + 1/1.4 = −1.137314 Ha.
- Tolerance 1e-4 Ha: 5e-5 is half a unit of the last printed digit; the rest allows for the data
  file being at 0.7414 Å = 1.40104 a0.

The electron-only energies differ by 5.8e-4 Ha (−1.851024 here, −1.8516 printed), more than the
tolerance, because the two distances differ and that part of the energy changes quickly with
distance. The total does not, which is why the pass mark, set before the run, compares totals.

## Rerun it

```
bash docs/science/paper-receipts/0907.3642/rerun.sh GUEST_ROOT OUNCE_BINARY
```

`GUEST_ROOT` is an Ubuntu 24.04 arm64 root with `python3.12`; the script does not build it. It
also needs `curl`, `python3` and `qemu-aarch64` on the host. It downloads the 29 wheels in
[wheels.lock](wheels.lock) from files.pythonhosted.org and checks each SHA-256 before unpacking.
The first run took about 31 minutes under qemu and 22 minutes under ounce-core on a busy 4-CPU
machine; every Python module is compiled from source in each run.

## What ran

- Date: 2026-12-26 (UTC).
- ounce-core 1.3.0 built from `main` at `65369cb77`, default engine (Tier-3), with
  `--max-insns=10000000000000 --deterministic --inherit-env`. Binary SHA-256
  `daea16f7fc1f46f037d7149135a3a8df7fcff1ca095ef9c535228d704510a7d5`.
- Instructions: 39,189,663,260; system calls: 99,711; clean exit, status 0.
- Reference: qemu-aarch64 8.2.2 (Debian `1:8.2.2+ds-0ubuntu1.20`), exit status 0.
- Guest: Ubuntu 24.04.5, glibc 2.39-0ubuntu8.8, CPython 3.12.3. SHA-256 of `usr/bin/python3.12`
  `77832184a9edb53ff4ad1610b22239791a593307586fce3594daaf748f74ad66`.
- Packages: openfermion 1.8.1, cirq-core 1.8.0, numpy 2.5.5, scipy 1.18.1, h5py 3.16.0
  (HDF5 2.0.0), and 24 more, all in `wheels.lock`.
- Both runs: `PYTHONHASHSEED=0`, one OpenBLAS thread, `OPENBLAS_CORETYPE=ARMV8`.
- `h2.py` SHA-256 `18d9e56d714701dd987b612cd04a4e89dc2139d9324b09164edbe4832113efcc` (unchanged
  since `d89f8dbde`). After the run only the header comment of `rerun.sh` changed.
- `wheels.lock` SHA-256 `e192a4fdcc92e1e7caa3d45c1a9dcfd06e89cd5d2cc2d6e71b68ad60268d2b89`.
- Data file `H2_sto-3g_singlet_0.7414.hdf5` SHA-256
  `16a524893cc91d31cb4b017615e5628f148f0af415d974f081ecd9813a95bcfd`.
- Output of both runs, saved as [output.txt](output.txt), SHA-256
  `904eb717b0b74a018ce1050755ebb54e18447c1feab17ca672a128a67b33732c`.

## Limits of this check

- A classical simulation. No quantum hardware was used.
- The molecular integrals come from the data file OpenFermion ships; they were not recomputed. The
  energy stored in that file agrees with the one computed here, which is not an independent check.
- One molecule, one distance, a minimal basis. −1.137 Ha is the STO-3G value, not the exact energy
  of H2.
- One run under each emulator. Only Tier-3; the interpreter and Tier-4 were not run.
- The fixed BLAS kernel set means other CPU-specific OpenBLAS paths were not exercised.
- Not independently reviewed.
