//! Compiles `proto/linkforge.proto` into Rust with a pure-Rust compiler,
//! so the build needs no external `protoc` binary on Windows, Linux, macOS
//! or Android.

use std::path::PathBuf;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let proto_dir = PathBuf::from("proto");
    let proto_file = proto_dir.join("linkforge.proto");

    println!("cargo:rerun-if-changed={}", proto_file.display());

    let file_descriptor_set = protox::compile([&proto_file], [&proto_dir])
        .map_err(|err| format!("failed to compile {}: {err}", proto_file.display()))?;

    let mut config = prost_build::Config::new();
    config.compile_fds(file_descriptor_set)?;

    Ok(())
}
