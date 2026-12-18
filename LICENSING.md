# Licence scope

Each document's source and terms are shown in the app (`i`, source information) and kept in that document's folder in the release. The conditions of each licence and how they are met are in [LICENSES/CONTENT.md](LICENSES/CONTENT.md). Original material, edited guidance and the app code can each carry different terms.

The Rust app and the project's own verification code are provided under **AGPL-3.0-only**. The full text is in [LICENSES/AGPL-3.0-only.txt](LICENSES/AGPL-3.0-only.txt).

The notices and terms of [pleasereadthisforme](https://github.com/pleasereadthisforme/pleasereadthisforme), where the earlier search module came from, are kept. The earlier Python implementation that first ported that module is not part of the public repository; its port record and provenance are kept in [attribution/](https://github.com/finddme/global-sos-atlas-kit/blob/main/attribution/SEARCH-NOTICE.md). The active app is not presented as running or linking that module. The original project's licence and brand notices are also kept in `LICENSES/pleasereadthisforme/`. None of this is a permissive relicensing or a grant of additional use.

The licence texts of the Rust packages in the app are in `LICENSES/THIRD-PARTY-RUST.txt` in the release. Cargo dependencies, llama.cpp, model weights and documents each follow their own terms. They are not relicensed under the app's licence. Local `dev/` material, models and engines are not part of the public source distribution. A binary release must come with the source that matches that version and with each component's notices and distribution terms.

The Windows inference engine folder (`runtime/llama.cpp-win-x64`) holds llama.cpp (MIT, `LICENSE-llama.cpp`; the libraries bundled in it, `LICENSE-llama.cpp-vendor.txt`) and the llvm-mingw runtime DLLs (`libc++.dll`, `libunwind.dll`, `libomp.dll`: Apache-2.0 WITH LLVM-exception; `libwinpthread-1.dll`: MinGW-w64 notice), with their notices in `LICENSE-llvm-mingw.txt`. The build method and versions are in `BUILD-INFO.txt` in the same folder and in `integrations/llama.cpp/build-windows.sh`.
