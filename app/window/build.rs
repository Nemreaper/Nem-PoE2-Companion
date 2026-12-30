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
