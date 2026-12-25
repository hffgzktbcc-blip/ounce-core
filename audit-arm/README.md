# Throwaway audit tests, 25 Dec 2026

Lives only on the `audit/arm-2026-12-25` branch and is deleted with it. The workflow
`.github/workflows/audit-arm.yml` runs these on GitHub's Linux ARM runner:

- `arm_drive.py` and `gen.py`: random programs run on the real chip and on each ounce-core engine.
- `special.py`: page-crossing 16-byte stores, self-modifying code, a fault in a hot loop, the aux
  vector, sandbox escapes, fork memory and Tier-4 compile time, each against the chip where it can be.
- `elffuzz.py` and `scfuzz.py`: malformed ELF files and system-call storms, on an ARM host.
