# Receipt: Pasqal Fresnel Rydberg Blockade (`ounce-core` + `EMU_FREE`)

- **Date:** 2026-12-15 (SAST)
- **Reference:** `AnalogDevice` (`C6 = 865723.02 rad/us * um^6`), `Omega = 2*pi*1.0 MHz`, pure `numpy` (`np.linalg.eigh`) inside `ounce-core`, cross-checked against Pasqal Cloud `EMU_FREE`.

## 2-Atom Handshake (4 states, `352 ns` pulse)

- **Machine check (`ounce-core` Tier-3 vs native Python):** **MATCH** (byte-for-byte identical stdout)
  - Guest: `2,989,736,484` instructions, `7,517` syscalls
- **Results:**
  - `blockade` (`r = 5.0 um`, `V = 8.818 MHz`): `00 = 0.0017`, `01 = 0.4963`, `10 = 0.4963`, `11 = 0.0057` -> **PASS**
  - `control_far` (`r = 15.0 um`, `V = 0.012 MHz`): `00 = 0.0404`, `01 = 0.1606`, `10 = 0.1606`, `11 = 0.6383` -> **FAIL**
- **Outside Pasqal Cloud (`EMU_FREE`, Batch `8f9223cd-13b5-4201-8f32-0773a0d6136a`, 100 shots):**
  - `01 = 40 (40.0%)`, `10 = 60 (60.0%)`, `00 = 0`, `11 = 0`

## 6-Atom Chain (64 states, `400 ns` pulse)

- **Machine check (`ounce-core` Tier-3 vs native Python):** **MATCH** (4-decimal values identical; mirror-symmetric ties at `1e-16`)
  - Guest: `3,006,524,816` instructions, `7,524` syscalls
- **Results:**
  - `chain_blockade` (`r = 5.5 um`): `P(any_11) = 0.0274` -> **PASS**; top-4: `010101=0.2069`, `101010=0.2069`, `100101=0.1340`, `101001=0.1340`
  - `control_far` (`r = 15.0 um`): `P(any_11) = 0.9967` -> **FAIL** (`111111=0.5474`)
- **Outside Pasqal Cloud (`EMU_FREE`, Batch `9e337202-da90-45da-804f-0907d78f2b08`, 200 shots):**
  - `P(any_11) = 0.0450` (`9/200`, **PASS**); top-4: `010101=45 (22.5%)`, `101010=40 (20.0%)`, `101001=26 (13.0%)`, `100101=21 (10.5%)`

## Scripts and rerun

The scripts, the pass rules and the recorded outputs are in the Assay repository,
[`examples/pasqal-rydberg/`](https://github.com/hffgzktbcc-blip/assay/tree/5da5ea279993e7889ada8921cb0ed126a132cdbb/examples/pasqal-rydberg)
at commit `5da5ea2`.

| File | SHA-256 |
|---|---|
| `check.py` | `f1523e15be943e876b13e99383ff99822d5d915814cc6f24d0c7fdaf10482acc` |
| `check_6atom.py` | `1a518e1ed427529861e94a337a325c2ead16eaf1dbef95262918191cdadb600e` |
| `expected-out.txt` | `308faa88ecbd0dd38babc68e3cbe1098c3d205a92b7b50f01394dcdd4b710456` |
| `expected-6atom-out.txt` | `7c3ac941d07dc44b3da22977e976772711c1d97f283c83bfa851bbc1ab128085` |

Native rerun, from that folder: `python3 -I check.py | diff expected-out.txt -` and
`python3 -I check_6atom.py | diff expected-6atom-out.txt -`. Both matched on 26 Dec 2026 (x86-64, Python 3.13.18,
NumPy 2.5.3). That is not an emulator run.

Since 26 Dec 2026 the Arm CI job
[`real-workloads-arm.yml`](../../../../.github/workflows/real-workloads-arm.yml) fetches the four files, checks these
hashes and runs both scripts natively and under ounce-core (Tier-4) with NumPy 1.26.4: the outputs must match each
other and the recorded files. A run names the ounce-core commit that it tested.

The ounce-core commit of the 15 Dec emulator runs was not recorded, and no script here rebuilds the guest's Python
folder, so those two Machine Checks cannot be rerun from this repository.

## Honest limits

- `EMU_FREE` is Pasqal's free cloud simulator, not physical Fresnel QPU hardware.
- Inside `ounce-core`, the check used pure `numpy` rather than installing `pulser-core` + `scipy` into the guest rootfs.
- The 6-atom pass rule (`P(any_11) < 0.05`) was **not** fixed in advance: the script, the rule and the result arrived in
  the same commit, so it describes what was seen and predicts nothing. The 2-atom rule was fixed in advance.
