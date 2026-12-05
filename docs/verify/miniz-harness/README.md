# miniz differential harness

Differential verification harness for [richgel999/miniz](https://github.com/richgel999/miniz) (MIT), testing deflate/inflate round-trips across compression levels 0, 1, 6, and 9, CRC-32, Adler-32, and in-memory ZIP archive write/read across native host and Ounce-Core (`interpreter`, `tier3`, `tier4`).

Run via:

```sh
python3 scripts/verify_linux_elf.py --harness miniz --work target/harness/miniz \
  --engines interpreter tier3 tier4
```
