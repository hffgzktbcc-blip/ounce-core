# Third-party material

`THIRD_PARTY_NOTICES.txt` collects 206 available notice records from the
locked default release dependency graph and exact upstream revisions.
`docs/RELEASE_NOTICE_REVIEW.json` identifies the input hashes and remaining
questions. Release packaging includes these records and checks their
identity. Public release packaging requires a completed review record.
The Objective-C MIT grant/attribution supplement is retained in
`licenses/objc2-MIT.txt` and `licenses/objc2-upstream-MIT.txt`. The
206-record aggregate is supplemented by these separate archive entries. Runtime release packaging also
requires notices from the actual Rust toolchain, bound to the binary hash.
Collecting a notice does not supply an absent third-party redistribution grant.

The Switch test fixtures, and the record of their rebuilds (`tests/fixtures/rebuild-evidence.json`), left
the tree with the Switch runtime on 29 November 2026. The libnx, newlib, deko3d and GCC notes below
describe those removed fixtures and stay for the history and earlier releases.

- **libnx**: fixture Makefiles explicitly link `-lnx`. Upstream project and notices: [switchbrew/libnx](https://github.com/switchbrew/libnx).
- **newlib**: identified in the recorded devkitA64 toolchain metadata. Its notices are per-file; see [newlib](https://sourceware.org/newlib/). Selected archive members are recorded in the fixture rebuild evidence; redistribution review is separate.
- **deko3d and `uam`**: the deko3d fixture Makefile links `-ldeko3d` and invokes `uam` to compile shaders. Exact versions, notices, and generated-output status are not recorded.
- **GCC runtime**: GCC is used by the fixture Makefiles. Selected runtime members are recorded in the fixture rebuild evidence; applicable per-file notices and runtime exceptions must follow the selected inputs. No libstdc++ linkage is established by the current C fixture Makefiles.
- **Rust crates**: see `Cargo.lock` and `docs/DEPENDENCY_LICENSE_AUDIT.md`. That inventory records declared Cargo licence metadata; it is not a redistribution review.

## Ported or cross-checked source code (MIT)

`src/gpu/sass` uses SASS field positions and small semantic formulas read from the projects below
(that directory left the tree with the Switch runtime; the notices stay for the history and earlier releases). Each is MIT licensed; the notice applies to the portions taken.

- **Mesa NAK** (`src/nouveau/compiler/nak`): Copyright © 2022–2025 Collabora, Ltd., Valve Corporation and
  other Mesa contributors. SPDX-License-Identifier: MIT. <https://gitlab.freedesktop.org/mesa/mesa>
- **envytools** (`envydis/gm107.c`): Copyright © the envytools contributors. MIT.
  <https://github.com/envytools/envytools>
- **Ryujinx** (`Ryujinx.Graphics.Shader`): Copyright © Ryujinx Team and Contributors. MIT.
- **nxnative** (`dm/tools/patch_nso.py`, `dm/tools/nso_asm.py`, `dm/host/loader.c`): Copyright (c) 2026 seedds. MIT.
  <https://github.com/seedds/nxnative>. The native-execution rewriter in `crates/ounce-nce/src/patch.rs` is
  ported from it.

MIT licence text (as in each project):

> Permission is hereby granted, free of charge, to any person obtaining a copy of this software and associated
> documentation files (the "Software"), to deal in the Software without restriction, including without limitation
> the rights to use, copy, modify, merge, publish, distribute, sublicense, and/or sell copies of the Software, and to
> permit persons to whom the Software is furnished to do so, subject to the following conditions:
>
> The above copyright notice and this permission notice shall be included in all copies or substantial portions of
> the Software.
>
> THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO
> THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
> AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT,
> TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
> SOFTWARE.

### Ported files

Every Rust file that carries a "Ported from" comment must be listed here. `scripts/check_legal_guardrails.sh` fails otherwise.

| Ported into | Upstream | Licence | What was taken |
|---|---|---|---|
| `crates/ounce-nce/src/patch.rs` | [seedds/nxnative](https://github.com/seedds/nxnative) `dm/tools/patch_nso.py` and `dm/tools/nso_asm.py` at commit `abd5ac2cce8e164f455188e4984281d14161d4cb` | MIT | Native-execution rewrite rules (SVC and timer reads to host gates, thread-pointer registers to thread context, `x18` users to a scratch register), instruction encoders, and 16 KiB host page sealing (`dm/host/loader.c`). Re-implemented in Rust; game-specific patches omitted. |

### Verification harness sources

- **Shewchuk robust predicates** (`docs/verify/shewchuk-kat/predicates.c`): "Placed in the public domain by
  Jonathan Richard Shewchuk, School of Computer Science, Carnegie Mellon University."
  <https://www.cs.cmu.edu/afs/cs/project/quake/public/code/predicates.c>, sha256
  `f8662c3f407d1c1c5dcd4dd49ea8b8ddd801a71827d65734206ddc3741792029` (pinned in
  `docs/verify/differential.json`). Used verbatim by the `shewchuk-kat` harness; the driver
  `shewchuk_kat.c` is original, written for ounce-core, MIT.
