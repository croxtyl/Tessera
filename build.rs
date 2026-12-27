//! WebRTC's screen capture talks to the desktop portal through GLib, but its
//! crate doesn't ask for these libraries to be linked.
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=packaging/tessera.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("linux") {
        for library in ["gio-2.0", "gobject-2.0", "glib-2.0"] {
            println!("cargo:rustc-link-arg=-l{library}");
        }
    }
    // Windows doesn't start a program whose libraries are missing, and some editions
    // come without the ones for cameras. So these are loaded when they are needed.
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        for library in ["mf", "mfplat", "mfreadwrite"] {
            println!("cargo:rustc-link-arg=/DELAYLOAD:{library}.dll");
        }
        println!("cargo:rustc-link-arg=delayimp.lib");
    }
    // The icon that Windows shows for the program.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") { winresource::WindowsResource::new().set_icon("packaging/tessera.ico").set("ProductName", "Tessera").set("FileDescription", "Tessera").compile().expect("the icon goes into the program"); }
}
