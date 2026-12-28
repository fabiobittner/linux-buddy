# Third-party notices

## Clicky

The arrow's flight path and timing in `extension/extension.js` and `prototypes/gnome-probe/extension/extension.js` are adapted from `OverlayWindow.swift` in [farzaa/clicky](https://github.com/farzaa/clicky).

```text
MIT License

Copyright (c) 2026 Farza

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

## Speech library and models

The app links to [sherpa-onnx](https://github.com/k2-fsa/sherpa-onnx) (Apache License 2.0), which uses [ONNX Runtime](https://github.com/microsoft/onnxruntime) (Copyright (c) Microsoft Corporation, under the same MIT License as above). The packages of a release include both. The app downloads two models, which are not part of this repository:

- **Parakeet TDT 0.6b v3** by NVIDIA, converted by the sherpa-onnx project. License: [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/).
- **Supertonic 3** by Supertone, converted by the sherpa-onnx project. License: MIT, the file is part of the download.

## Rust packages

`Cargo.lock` names the Rust packages in the app. The packages of a release have their license texts in `/usr/share/doc/linux-buddy/licenses`.
