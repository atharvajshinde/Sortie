//! Sets the Windows icon and optional GUI subsystem for `sortie-setup.exe`.

fn main() -> std::io::Result<()> {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=SORTIE_WINDOWED");
    #[cfg(windows)]
    windows()?;
    Ok(())
}

#[cfg(windows)]
fn windows() -> std::io::Result<()> {
    const ICON: &str = "../../packaging/windows/sortie.ico";
    println!("cargo:rerun-if-changed={ICON}");
    winresource::WindowsResource::new()
        .set_icon(ICON)
        .set("ProductName", "Sortie")
        .set("FileDescription", "Sortie Setup")
        .set("LegalCopyright", "The Sortie contributors")
        .compile()?;
    if std::env::var_os("SORTIE_WINDOWED").is_some() {
        println!("cargo:rustc-link-arg-bins=/SUBSYSTEM:WINDOWS");
        println!("cargo:rustc-link-arg-bins=/ENTRY:mainCRTStartup");
    }
    Ok(())
}
