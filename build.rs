// Embeds assets/icon.res (exe icon for Explorer / taskbar) into the Windows exe. No crate: link.exe takes .res files.
fn main() {
    println!("cargo:rerun-if-changed=assets/icon.res");
    println!("cargo:rerun-if-changed=build.rs");
    let windows_msvc = std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows")
        && std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc");
    if windows_msvc {
        let dir = std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR");
        println!("cargo:rustc-link-arg-bins={dir}\\assets\\icon.res");
    }
}
