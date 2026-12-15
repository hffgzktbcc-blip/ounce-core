Evidence bundle for arXiv:2202.03401 (Ivshina and Winn, 2022)
=============================================================

This zip holds the tracked files under docs/paper-receipts/2202.03401/
from the ounce-core repository (receipt, claims, sweep, check scripts,
and the archive-crosscheck data and results), plus this README.txt and
verify.sh at the zip root. Nothing else is in the zip. There is no
emulator in the zip.

Three commands
--------------

1. Check the download itself. Compare the SHA-256 of the zip file you
   downloaded with the SHA-256 published for it in
   evidence-bundles/README.md in the ounce-core repository:

       shasum -a 256 2202.03401-evidence-bundle.zip

   (On Linux, sha256sum does the same job.) If the two hashes differ,
   stop: you do not have the published bundle.

2. Unzip it:

       unzip 2202.03401-evidence-bundle.zip

3. From the unzipped folder, run the checks in this bundle:

       bash verify.sh

   This takes about a minute on a small machine (the sweep is the slow
   part). It needs bash and python3 (standard library only), plus
   shasum or sha256sum. One step, the Sector 86 control, also needs
   numpy and scipy if you want that step run; verify.sh will not
   install anything.

What the results mean
---------------------

verify.sh prints one line per step, then a final count line.

- PASS: that step matched the recorded value in this bundle.
- FAIL: that step did not match. Details are printed under the line.
  The exit code is 1.
- COULD NOT CHECK: that step could not be run here (for example,
  numpy/scipy is not installed). It is not a pass. The exit code is 2
  when nothing failed but something could not be checked. Exit 0
  means every step passed.

The steps are: the two SHA-256 manifests (41 files, then 33 files);
the check.py hash and its output hash against the pinned values;
the sweep output against sweep.txt; the three archive-crosscheck
scripts against their *-rerun.txt files; the Sector 86 control
against sector86_control.txt; and rerun.sh --control, which checks
that the comparison in rerun.sh itself passes a good copy and fails
altered copies. check.py and sweep.py are run against the bundled
archive-crosscheck/data tables, so no download is needed; those tables
are covered by the manifests and carry the same SHA-256 values as the
paper release tables.

What this bundle cannot check
-----------------------------

- The machine check (emulator output compared with a real chip) is a
  record in RECEIPT.md only. No emulator and no chip run is in this
  zip, so verify.sh cannot re-check it.
- The full Sector 86 fit needs the raw TESS download and lightkurve.
  The control in this bundle only refits a saved window, and only
  when numpy and scipy are already installed.
- Light-curve detrending was not checked. The checks here start from
  the released mid-transit times.
- The other papers, and any claim not listed in CLAIMS.md, are not
  covered by this bundle.

A PASS here means the files and the recorded outputs in this bundle
agree with each other and with the pinned hashes. Matching the
recorded output is not, by itself, a statement that an orbit is
correct; see CLAIMS.md and RECEIPT.md for what was and was not shown.
