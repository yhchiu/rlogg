//! Adds the icon, the version and the manifest to the Windows program.

fn main() {
    println!("cargo::rerun-if-changed=../../assets");
    let variable = |name| std::env::var(name).unwrap_or_default();
    if variable("CARGO_CFG_TARGET_OS") == "windows" {
        let mut resource = winresource::WindowsResource::new();
        // winresource knows the names of the cross tools for other targets only.
        if variable("TARGET") == "x86_64-win7-windows-gnu" && !variable("HOST").contains("windows")
        {
            resource
                .set_windres_path("x86_64-w64-mingw32-windres")
                .set_ar_path("x86_64-w64-mingw32-ar");
        }
        resource
            .set_icon("../../assets/rlogg.ico")
            .set_manifest_file("../../assets/rlogg.manifest")
            .set("ProductName", "rlogg")
            .set("FileDescription", &variable("CARGO_PKG_DESCRIPTION"));
        if let Err(e) = resource.compile() {
            panic!("cannot compile the Windows resources: {e}");
        }
    }
}
