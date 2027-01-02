use std::{env, path::PathBuf, process::Command};

fn main() {
    println!("cargo:rustc-check-cfg=cfg(sortie_dlss)");
    println!("cargo:rerun-if-env-changed=SORTIE_DLSS_SDK");
    println!("cargo:rerun-if-changed=src/dlss.cpp");
    let Some(sdk) = env::var_os("SORTIE_DLSS_SDK") else {
        return;
    };
    let sdk = PathBuf::from(sdk).canonicalize().expect("DLSS SDK");
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let obj = out.join("dlss.o");
    assert!(
        Command::new("c++")
            .args(["-std=c++17", "-fPIC", "-O2", "-c", "src/dlss.cpp", "-I"])
            .arg(sdk.join("include"))
            .arg("-o")
            .arg(&obj)
            .status()
            .unwrap()
            .success()
    );
    assert!(
        Command::new("ar")
            .arg("rcs")
            .arg(out.join("libsortie_dlss.a"))
            .arg(obj)
            .status()
            .unwrap()
            .success()
    );
    println!("cargo:rustc-cfg=sortie_dlss");
    println!("cargo:rustc-link-search=native={}", out.display());
    println!(
        "cargo:rustc-link-search=native={}/lib/Linux_x86_64",
        sdk.display()
    );
    for lib in [
        "static=sortie_dlss",
        "static=nvsdk_ngx",
        "stdc++",
        "GL",
        "vulkan",
    ] {
        println!("cargo:rustc-link-lib={lib}");
    }
}
