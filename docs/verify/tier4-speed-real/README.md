# Run time on real programs and real data

`scripts/verify/tier4-speed-real.sh` times this build against a baseline commit on three programs from large projects, fed real public data. It replaces no correctness check: it fails when any run's output differs from the reference run's, and otherwise only reports times.

| Workload | Program (pinned commit) | Data |
|---|---|---|
| `webp` | `cwebp` from [webmproject/libwebp](https://github.com/webmproject/libwebp) (Google) | six photographs (01, 05, 08, 13, 19, 23) of the [Kodak lossless true color image suite](https://r0k.us/graphics/kodak/), converted from PNG to PPM |
| `zstd-c`, `zstd-d` | [facebook/zstd](https://github.com/facebook/zstd) (Meta) | eleven files of the [Silesia compression corpus](https://sun.aei.polsl.pl/~sdeor/index.php?page=silesia); `osdb` is left out because it is a generated benchmark database |
| `simdjson` | [simdjson/simdjson](https://github.com/simdjson/simdjson) behind `sj_loop.cpp` | the `twitter.json`, `citm_catalog.json` and `amazon_cellphones.ndjson` it ships in `jsonexamples/` |

No data file is stored in this repository. `inputs.sha256` pins each download; the source commits pin the rest.

The workflow `verify-tier4-speed-real` runs it on a GitHub `ubuntu-24.04-arm` runner, where the reference is the same program run natively.
