//! Generates Kotlin bindings from the `core-uniffi` library.
//!
//! ```text
//! cargo ndk -t arm64-v8a -o android/app/src/main/jniLibs build --release -p core-uniffi
//! cargo run -p core-uniffi --features cli --bin uniffi-bindgen -- \
//!     generate --library target/aarch64-linux-android/release/libcore_uniffi.so \
//!     --language kotlin --out-dir android/app/src/main/java
//! ```

fn main() {
    uniffi::uniffi_bindgen_main();
}
