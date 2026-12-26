use std::env;
use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    let os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if os == "macos" {
        link_clang_runtime();
    }
    if os != "windows" {
        find_libraries_in_tests();
    }
}

/// ONNX Runtime asks for the version of macOS with a function from the
/// runtime of Clang, which Rust does not link on its own.
fn link_clang_runtime() {
    let folder = Command::new("clang")
        .arg("--print-resource-dir")
        .output()
        .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_owned())
        .expect("clang from the Xcode command line tools");
    let folder = Path::new(&folder).join("lib/darwin");
    println!("cargo:rustc-link-search=native={}", folder.display());
    println!("cargo:rustc-link-lib=clang_rt.osx");
}

/// The build of ONNX Runtime puts its graphics library into the profile's
/// folder (`target/debug`), where test programs do not look by themselves.
fn find_libraries_in_tests() {
    let out = PathBuf::from(env::var("OUT_DIR").expect("set by Cargo"));
    let profile = out
        .ancestors()
        .find(|folder| folder.ends_with("build"))
        .and_then(Path::parent);
    if let Some(profile) = profile {
        println!("cargo:rustc-link-arg=-Wl,-rpath,{}", profile.display());
    }
}
