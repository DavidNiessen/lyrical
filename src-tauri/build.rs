use std::path::{Path, PathBuf};
use std::{env, fs};

/// Libraries the speech models need next to the app.
const LIBRARIES: [&str; 4] = [
    "webgpu_dawn.dll",
    "dxcompiler.dll",
    "libwebgpu_dawn.dylib",
    "libwebgpu_dawn.so",
];

fn main() {
    collect_libraries();
    let os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if os == "linux" {
        // Beside the binary while developing, in the app's folder once installed.
        println!("cargo:rustc-link-arg-bins=-Wl,-rpath,$ORIGIN:$ORIGIN/../lib/Lyrical");
    }
    if os != "windows" && env::var("PROFILE").is_ok_and(|profile| profile == "debug") {
        // Test programs are further away. Releases must not name this folder.
        let folder = fs::canonicalize("gen/libraries").expect("just created");
        println!("cargo:rustc-link-arg-bins=-Wl,-rpath,{}", folder.display());
    }
    tauri_build::build();
}

/// Copies the libraries out of the build folder to a fixed place, because the
/// bundler needs paths that do not depend on the target.
fn collect_libraries() {
    let target = Path::new("gen/libraries");
    fs::create_dir_all(target).expect("the project folder is writable");
    let out = PathBuf::from(env::var("OUT_DIR").expect("set by Cargo"));
    let Some(folder) = out
        .ancestors()
        .find(|folder| LIBRARIES.iter().any(|name| folder.join(name).exists()))
    else {
        println!("cargo:warning=the libraries of the speech models were not found");
        return;
    };
    for name in LIBRARIES {
        let (from, to) = (folder.join(name), target.join(name));
        let Ok(about) = fs::metadata(&from) else {
            continue;
        };
        // Writing an unchanged file would make Cargo build again and again.
        if fs::metadata(&to).is_ok_and(|old| old.len() == about.len()) {
            continue;
        }
        fs::copy(&from, &to).expect("the library can be copied");
    }
}
