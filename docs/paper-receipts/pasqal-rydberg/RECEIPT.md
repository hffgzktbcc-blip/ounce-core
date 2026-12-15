# Receipt: Pasqal Fresnel 2-Atom Rydberg Blockade (`ounce-core` + `EMU_FREE`)

- **Date:** 2026-12-15 (SAST)
- **Workload:** 2-atom Rydberg blockade (`352 ns` constant pulse, `Omega = 2*pi*1.0 MHz`, `AnalogDevice` `C6 = 865723.02`), with a pre-registered negative control (`r = 15.0 um`).
- **Machine check (`ounce-core` Tier-3 vs native Python):** **MATCH** (byte-for-byte identical stdout)
  - Guest: `2,989,736,484` instructions, `7,517` syscalls
- **Results:**
  - `blockade` (`r = 5.0 um`, `V = 8.818 MHz`): `00 = 0.0017`, `01 = 0.4963`, `10 = 0.4963`, `11 = 0.0057` -> **PASS**
  - `control_far` (`r = 15.0 um`, `V = 0.012 MHz`): `00 = 0.0404`, `01 = 0.1606`, `10 = 0.1606`, `11 = 0.6383` -> **FAIL**
- **Outside Pasqal Cloud cross-check (`EMU_FREE`, Batch `8f9223cd-13b5-4201-8f32-0773a0d6136a`, 100 shots):**
  - `01 = 40 (40.0%)`, `10 = 60 (60.0%)`, `00 = 0`, `11 = 0`

## Honest limits

- `EMU_FREE` is Pasqal's free cloud simulator, not physical Fresnel QPU hardware.
- Inside `ounce-core`, the check used pure `numpy` (`np.linalg.eigh`) rather than installing `pulser-core` + `scipy` into the guest rootfs.
- See the matching `assay` check in `examples/pasqal-rydberg/`.
