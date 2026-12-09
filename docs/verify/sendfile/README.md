# sendfile between two files, against the chip

`sendfile(out_fd, in_fd, &offset, count)` used to return `EINVAL` for everything, so a program that copies one file to another with it stopped working here although it works on the Apple M3. It now copies between two files in the scratch area, and `--root` files can be read.

Check: [`sendfile_probe.c`](sendfile_probe.c) (static arm64 musl, built with `zig cc -target aarch64-linux-musl -O2 -static`) makes 16 calls. [`chip-output.txt`](chip-output.txt) is what it printed in an arm64 Docker container on an Apple M3 (the real chip). [`ounce-core-output.txt`](ounce-core-output.txt) is what the same program printed on this build; the output was the same on the interpreter, Tier-3 and Tier-4.

- 15 of the 16 lines match the chip on all three engines: an explicit offset, no offset (both file positions move), copying a file onto itself, append-mode output, read-only and write-only descriptors, bad descriptors, a directory as input, a pipe as input, an offset past the end, a count of 0 and a negative offset.
- 1 of the 16 does not match: `sendfile` into a pipe works on the chip (3 bytes) and still returns `EINVAL` here (`6 pipe out`). The same goes for the terminal as output. Callers that fall back to `read`/`write` keep working.
- Limits: one Mac, one run per engine, the numbers are one run of the probe each, and nothing here says every `sendfile` use matches.

The unit test `sendfile_between_files_matches_the_chip` in `src/linux/tests.rs` pins the same numbers.
