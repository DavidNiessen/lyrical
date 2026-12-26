use std::env;
use std::path::{Path, PathBuf};

/// Lets the tools find the graphics library of ONNX Runtime, which its build
/// puts into the profile's folder (`target/debug`).
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| os == "windows") {
        return;
    }
    let out = PathBuf::from(env::var("OUT_DIR").expect("set by Cargo"));
    let profile = out
        .ancestors()
        .find(|folder| folder.ends_with("build"))
        .and_then(Path::parent);
    if let Some(profile) = profile {
        println!("cargo:rustc-link-arg=-Wl,-rpath,{}", profile.display());
    }
}
