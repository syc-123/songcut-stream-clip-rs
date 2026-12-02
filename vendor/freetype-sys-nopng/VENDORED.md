# Vendored freetype-sys-nopng

The crates.io package `freetype-sys-nopng` 0.24.0 (MIT, by crumblingstatue): Rust bindings
plus a `cc` build of FreeType without PNG / zlib dependencies, which builds on Windows MSVC.

Changed here: `freetype2/` holds FreeType **2.14.3** (tag `VER-2-14-3` of
https://github.com/freetype/freetype; only `include/` and the `src/` modules that `build.rs`
compiles) instead of the bundled 2.13.2. Pillow 12 ships FreeType 2.14.x, and hinted glyph
shapes and boxes change between FreeType versions, so this keeps text identical to the Python
studio. FreeType is distributed under the FreeType License (see `freetype2/LICENSE.TXT`).
Also: `src/lib.rs` starts with `#![allow(unpredictable_function_pointer_comparisons)]` to keep builds free of warnings from the derived comparisons on FreeType's callback structs.
