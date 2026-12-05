//! Gives the Windows executable the Autbot icon and file details. A missing resource compiler only
//! costs the icon in Explorer; the build carries on.

fn main() {
    println!("cargo:rerun-if-changed=assets/branding/autbot.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/branding/autbot.ico");
        res.set("FileDescription", "Made with Autbot Engine");
        res.set("ProductName", "Autbot Engine");
        if let Err(e) = res.compile() {
            println!("cargo:warning=The Windows icon was not added ({e}). The engine works without it.");
        }
    }
}
