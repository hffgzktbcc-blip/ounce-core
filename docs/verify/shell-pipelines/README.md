# Shell pipelines of real programs

`scripts/verify/shell_pipelines.sh` runs eight shell commands (pipelines, and background jobs that the shell waits for) of a distribution's static `busybox` and
`bash` under `run-elf` on the interpreter, Tier-3 and Tier-4, and compares standard output and exit
status with the same binaries run natively. The input is a real text file, the GPL version 3 that the
distribution ships.

Each pipeline runs several processes with two different program images. That is what found that one
process could run another's cached code after a third had exited, which a run with a single image does
not exercise.

The workflow `verify-shell-pipelines` runs it on a GitHub `ubuntu-24.04-arm` runner, on pull requests
that touch the Linux runner. The binaries are the runner distribution's and are not pinned: the script
prints their sha256, and the reference is always the native run of the same files.
