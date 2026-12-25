//! Gives the Windows executable the Autbot icon and file details. A missing resource compiler only
//! costs the icon in Explorer; the build carries on.

/// A fingerprint of the engine's source, for caches of what it generates (the procedural textures): FNV-1a over
/// every file under src/ and the photo scans, in name order.
fn source_hash() -> u64 {
    fn walk(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        if let Ok(rd) = std::fs::read_dir(dir) {
            for e in rd.flatten() {
                let p = e.path();
                if p.is_dir() { walk(&p, out) } else { out.push(p) }
            }
        }
    }
    let mut files = vec![];
    walk(std::path::Path::new("src"), &mut files);
    walk(std::path::Path::new("assets/scans"), &mut files);
    files.sort();
    let mut h: u64 = 0xcbf29ce484222325;
    for f in files {
        for b in f.to_string_lossy().replace('\\', "/").bytes().chain(std::fs::read(&f).unwrap_or_default()) {
            // (line endings differ between checkouts of the same source)
            if b == b'\r' {
                continue;
            }
            h = (h ^ b as u64).wrapping_mul(0x100000001b3);
        }
    }
    h
}

/// The photo scans (assets/scans) as a table of names and bytes, for src/scans.rs.
fn list_scans() {
    println!("cargo:rerun-if-changed=assets/scans");
    let root = std::path::PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("assets/scans");
    let mut names = vec![];
    for area in std::fs::read_dir(&root).into_iter().flatten().flatten().filter(|a| a.path().is_dir()) {
        for f in std::fs::read_dir(area.path()).into_iter().flatten().flatten() {
            let name = f.file_name().to_string_lossy().to_string();
            if name.ends_with(".jpg") {
                names.push(format!("{}/{name}", area.file_name().to_string_lossy()));
            }
        }
    }
    names.sort();
    let rows: String = names.iter().map(|n| format!("    ({n:?}, include_bytes!({:?})),\n", root.join(n).to_string_lossy())).collect();
    let out = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("scans.rs");
    std::fs::write(out, format!("pub static FILES: &[(&str, &[u8])] = &[\n{rows}];\n")).expect("write the list of scans");
}

fn main() {
    println!("cargo:rerun-if-changed=src");
    list_scans();
    println!("cargo:rustc-env=AUTBOT_SRC_HASH={:016x}", source_hash());
    println!("cargo:rerun-if-changed=assets/branding/autbot.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        // Windows gives the main thread 1 MB of stack where Linux and macOS give 8; the engine is tested with 8
        let flag = if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") { "/STACK:8388608" } else { "-Wl,--stack,8388608" };
        println!("cargo:rustc-link-arg-bins={flag}");
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/branding/autbot.ico");
        res.set("FileDescription", "Made with Autbot Engine");
        res.set("ProductName", "Autbot Engine");
        if let Err(e) = res.compile() {
            println!("cargo:warning=The Windows icon was not added ({e}). The engine works without it.");
        }
    }
}
