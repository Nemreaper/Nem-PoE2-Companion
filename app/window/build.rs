fn main() {
    let manifest_dir = std::path::PathBuf::from(
        std::env::var_os("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR not set"),
    );
    let ico_path = manifest_dir.join("../../assets/AppIcon.ico");
    let png_path = manifest_dir.join("../../assets/AppIcon.png");
    let rgba_path = manifest_dir.join("../../assets/icon_64.rgba");
    println!("cargo:rerun-if-changed={}", ico_path.display());
    println!("cargo:rerun-if-changed={}", png_path.display());
    println!("cargo:rerun-if-changed={}", rgba_path.display());

    #[cfg(feature = "embed-pob2-runtime")]
    embed_pob2_runtime(&manifest_dir);

    #[cfg(windows)]
    {
        let mut res = winresource::WindowsResource::new();
        res.set_icon(
            ico_path
                .to_str()
                .expect("AppIcon.ico path must be valid UTF-8"),
        );
        res.set("CompanyName", "Nemreaper");
        res.set("ProductName", "Nem PoE2 Companion");
        res.set("FileDescription", "Nem PoE2 Companion");
        res.compile()
            .expect("failed to compile Windows icon resource");
    }
}

#[cfg(feature = "embed-pob2-runtime")]
fn embed_pob2_runtime(manifest_dir: &std::path::Path) {
    use sha2::{Digest, Sha256};

    println!("cargo:rerun-if-env-changed=POB2_RUNTIME_ZIP");
    let raw_path = match std::env::var_os("POB2_RUNTIME_ZIP") {
        Some(v) if !v.is_empty() => std::path::PathBuf::from(v),
        _ => manifest_dir.join("../target/pob2-runtime.zip"),
    };
    let abs_path = std::fs::canonicalize(&raw_path).unwrap_or_else(|e| {
        panic!(
            "embed-pob2-runtime requires pob2-runtime.zip at '{}' (set POB2_RUNTIME_ZIP or run Scripts/Build-PoB2-Runtime.py): {e}",
            raw_path.display()
        )
    });
    println!("cargo:rerun-if-changed={}", abs_path.display());

    let bytes = std::fs::read(&abs_path)
        .unwrap_or_else(|e| panic!("failed reading '{}': {e}", abs_path.display()));
    let digest = Sha256::digest(&bytes);
    let mut sha256_16 = String::with_capacity(16);
    for b in digest.iter().take(8) {
        use std::fmt::Write;
        let _ = write!(&mut sha256_16, "{b:02x}");
    }

    let out_dir = std::path::PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR not set"));
    let generated = out_dir.join("embedded_pob2_runtime.rs");
    let path_str = abs_path
        .to_str()
        .expect("POB2_RUNTIME_ZIP path must be valid UTF-8");
    let content = format!(
        "pub const EMBEDDED_POB2_RUNTIME_ZIP: &[u8] = include_bytes!({path_str:?});\n\
         pub const EMBEDDED_POB2_RUNTIME_SHA256_16: &str = {sha256_16:?};\n"
    );
    std::fs::write(&generated, content).expect("failed writing embedded_pob2_runtime.rs");
}
