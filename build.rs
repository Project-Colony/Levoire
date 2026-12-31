//! What Windows shows of `levoire.exe`: its icon in Explorer and in the taskbar, its
//! name and its version.

fn main() {
    println!("cargo::rerun-if-changed=assets/icons/icon.ico");
    // The system it is built for: `cfg!(windows)` would be the one that builds.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        // The two versions are those of Cargo.toml. The names would be the one of
        // the package, in small letters.
        winresource::WindowsResource::new()
            .set("ProductName", "Levoire")
            .set("FileDescription", "Levoire")
            .set_icon("assets/icons/icon.ico")
            .compile()
            .expect("cannot write the icon and the version of the program");
    }
}
