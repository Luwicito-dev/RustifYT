fn main() {
    println!("cargo:rerun-if-changed=src/connect/wire.proto");
    protobuf_codegen::Codegen::new()
        .pure()
        .include("src/connect")
        .input("src/connect/wire.proto")
        .cargo_out_dir("connect")
        .run_from_script();
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    // The "N" editions of Windows come without these: they're only looked for when a video
    // is going to be shown (see `native::has_media`).
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        for dll in ["mfplat.dll", "mfreadwrite.dll"] {
            println!("cargo:rustc-link-arg-bins=/DELAYLOAD:{dll}");
        }
        println!("cargo:rustc-link-arg-bins=delayimp.lib");
    }
    let manifest = std::env::var("CARGO_MANIFEST_DIR").expect("manifest dir");
    let icon = std::path::Path::new(&manifest)
        .join("../../assets/rustify.ico")
        .canonicalize()
        .expect("assets/rustify.ico");
    println!("cargo:rerun-if-changed={}", icon.display());

    let mut res = winresource::WindowsResource::new();
    res.set_language(0x0409);
    res.set_icon(icon.to_str().expect("icon path"));
    res.set("ProductName", "RustifYT");
    res.set("FileDescription", "RustifYT");
    res.set("OriginalFilename", "RustifYT.exe");
    res.set("InternalName", "RustifYT");
    res.set("CompanyName", "RustifYT");
    res.set("LegalCopyright", "Copyright (c) 2026 RustifYT");
    res.set("Comments", "RustifYT - Spotify and YouTube Music together");
    res.compile().expect("compile Windows resources");
}
