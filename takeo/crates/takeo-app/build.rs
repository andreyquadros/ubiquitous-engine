//! Gives the Windows program the icon and the version that Explorer, the taskbar and the list of installed programs
//! show. The other systems keep them outside the program.

const ICON: &str = "../../packaging/windows/takeo.ico";

fn main() -> std::io::Result<()> {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed={ICON}");
    println!("cargo:rerun-if-env-changed=TAKEO_VERSION");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return Ok(());
    }
    let version = std::env::var("TAKEO_VERSION").ok().filter(|v| !v.is_empty());
    let version = version.unwrap_or_else(|| env!("CARGO_PKG_VERSION").into());
    // Four numbers of 16 bits, the last one unused.
    let number = version
        .split('.')
        .chain(std::iter::repeat("0"))
        .take(4)
        .fold(0, |n, part| n << 16 | u64::from(part.parse::<u16>().unwrap_or(0)));
    winresource::WindowsResource::new()
        .set_icon(ICON)
        .set("ProductName", "Takeo")
        .set("FileDescription", "Takeo")
        .set("LegalCopyright", "Andrey Quadros")
        .set("ProductVersion", &version)
        .set("FileVersion", &version)
        .set_version_info(winresource::VersionInfo::PRODUCTVERSION, number)
        .set_version_info(winresource::VersionInfo::FILEVERSION, number)
        .compile_for("takeo-app")
}
