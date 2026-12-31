# Third-Party Notices — zonos3-rs

This file describes the licensing of the zonos3-rs repository and the
third-party sources it builds upon. It is provided for information only:
no rights in any third-party code, data, or models are claimed or granted
here, and all third-party components remain the property of their
respective copyright holders under their own licenses.

## 1. What the MIT license in this repository covers

The MIT license in [LICENSE](LICENSE) ("Copyright (c) 2026 TTSBard
contributors") applies **only to the original parts of the wrapper written
for the zonos3-rs project**:

- the Rust crates `crates/zonos3` and `crates/zonos3-sys` (both declared as
  `license = "MIT"` in their `Cargo.toml`);
- the native C ABI shim `crates/zonos3-sys/native/zonos3_capi.cpp`,
  `zonos3_capi.h`, and its `CMakeLists.txt`.

It does **not** apply to the upstream ZONOS3-Mini sources (not part of this
repository — see section 2), to the Fel's Voice Lab patches under
`patches/`, or to any other third-party component listed below. Those
remain under their own licenses. The local patches `0003` and `0004` are
original parts of this project and are covered by [LICENSE](LICENSE) like
the rest of it.

## 2. Upstream: Zyphra ZONOS3-Mini (MIT)

zonos3-rs builds against the Zyphra ZONOS3-Mini tree, pinned at revision
`9d9dfaae33f8b8303f22966e7b047fb976f261b2`. That tree is **not** part of
this repository: `/vendor/` is excluded from this project's git
(`.gitignore`), and the checkout is prepared at build time —
`crates/zonos3-sys/build.rs` expects the upstream tree cloned locally at
exactly this revision together with its submodules (`servers/ggml/ggml`,
`third_party/zyphra-textnorm`).

The upstream code is distributed by Zyphra under the upstream MIT license,
reproduced below in full, verbatim. It does not cover the modifications
under `patches/`, whose authorship and licensing are described in
section 3.

References at the pinned revision:

- LICENSE:
  <https://github.com/Zyphra/ZONOS3-Mini/blob/9d9dfaae33f8b8303f22966e7b047fb976f261b2/LICENSE>
- NOTICE:
  <https://github.com/Zyphra/ZONOS3-Mini/blob/9d9dfaae33f8b8303f22966e7b047fb976f261b2/NOTICE>
- `third_party/licenses` (full texts of the upstream third-party licenses):
  <https://github.com/Zyphra/ZONOS3-Mini/tree/9d9dfaae33f8b8303f22966e7b047fb976f261b2/third_party/licenses>

The upstream NOTICE and the upstream `third_party/licenses/` directory are
authoritative for the other third-party components bundled in the upstream
tree; that documentation is not reproduced here.

Upstream license text (SPDX-License-Identifier: MIT):

```
MIT License

Copyright (c) 2026 Zyphra, Inc.

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

## 3. Patches (`patches/`)

The files under `patches/` are diffs against the upstream ZONOS3-Mini tree
described above. Their authorship differs, and none of them is attributed
to Zyphra:

- `0001-read-a-ready-wav-without-ffmpeg.patch` (included for reference
  only) and `0002-retake-an-ending-left-unread.patch` come from
  **Fel's Voice Lab**:

  - Source:
    <https://github.com/Fel101/fels-voice-lab/tree/main/native/zonos3>
  - License: MIT — Copyright (c) 2026 Pete Hudson
    (<https://github.com/Fel101/fels-voice-lab/blob/main/LICENSE>;
    license text reproduced below)

- `0003-textnorm-staticlib-artifact-path.patch` and
  `0004-engine-options.patch` are local changes made in zonos3-rs;
  `0004` applies on top of `0002`. They are original parts of this
  project, covered by [LICENSE](LICENSE) like the rest of it.

Fel's Voice Lab license text (SPDX-License-Identifier: MIT):

```
MIT License

Copyright (c) 2026 Pete Hudson

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

## 4. ggml

- Source: <https://github.com/ggml-org/ggml>
- Pinned revision (per the local submodule pin): `a05c9922613c6a2230dbb1d0de679519ecafb4f0`
  — <https://github.com/ggml-org/ggml/tree/a05c9922613c6a2230dbb1d0de679519ecafb4f0>
- License: MIT — Copyright (c) 2023-2026 The ggml authors
  (license text at the pinned revision:
  <https://github.com/ggml-org/ggml/blob/a05c9922613c6a2230dbb1d0de679519ecafb4f0/LICENSE>;
  local copy: `vendor/ZONOS3-Mini/servers/ggml/ggml/LICENSE`)
- Present in the build-time checkout as the submodule
  `vendor/ZONOS3-Mini/servers/ggml/ggml` and linked statically by the
  native build. The upstream submodule's own patch set under
  `vendor/ZONOS3-Mini/servers/ggml/patches/` is applied to that worktree at
  configure time (see the upstream `patches/README.md`); it does not change
  the ggml licensing.

## 5. zyphra-textnorm

- Source: <https://github.com/Zyphra/zyphra-textnorm>
- Pinned revision (per the local submodule pin): `bc3157c0e213bed7ee608c36c4e102f76994383b`
  — <https://github.com/Zyphra/zyphra-textnorm/tree/bc3157c0e213bed7ee608c36c4e102f76994383b>
- License: MIT — Copyright (c) 2026 Zyphra, Inc.
  (license text at the pinned revision:
  <https://github.com/Zyphra/zyphra-textnorm/blob/bc3157c0e213bed7ee608c36c4e102f76994383b/LICENSE>;
  local copy: `vendor/ZONOS3-Mini/third_party/zyphra-textnorm/LICENSE`)
- Present in the build-time checkout as the submodule
  `vendor/ZONOS3-Mini/third_party/zyphra-textnorm`
  and linked into the ggml server by the native build.
- Its own NOTICE and `licenses/` directory cover the third-party components
  it includes (per the local data): NVIDIA NeMo-text-processing
  (Apache-2.0), sacremoses (MIT), and Unicode data (Unicode License v3).
  Its NOTICE at the pinned revision:
  <https://github.com/Zyphra/zyphra-textnorm/blob/bc3157c0e213bed7ee608c36c4e102f76994383b/NOTICE>

## 6. Model weights and voices

No model weights and no voice data are included in or distributed with this
repository. They are obtained separately from their own sources under their
own terms, and neither [LICENSE](LICENSE) nor this file covers them.

## 7. No rights asserted in third-party material

Nothing in this repository asserts ownership of, or grants rights in, the
third-party code, data, or models referenced above. All copyrights and
licenses of the listed projects belong to their respective owners. The
references and links in this file are given solely to identify the sources
and point to the applicable license texts.
