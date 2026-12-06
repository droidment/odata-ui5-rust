fn main() {
    println!("cargo:rerun-if-env-changed=FIORI_RUNTIME_STUBS_ZIP");
    println!("cargo:rustc-check-cfg=cfg(has_embedded_runtime_stubs)");

    if let Ok(path) = std::env::var("FIORI_RUNTIME_STUBS_ZIP") {
        let p = std::path::Path::new(&path);
        if p.is_file() {
            println!("cargo:rerun-if-changed={}", p.display());
            println!("cargo:rustc-cfg=has_embedded_runtime_stubs");
        }
    }
}
