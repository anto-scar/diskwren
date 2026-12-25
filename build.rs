fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut r = winresource::WindowsResource::new();
        r.set_icon("risorse/icona.ico").set("ProductName", "DiskWren").set("FileDescription", "DiskWren");
        if std::env::var("HOST").is_ok_and(|h| !h.contains("windows")) {
            r.set_ar_path("x86_64-w64-mingw32-ar").set_windres_path("x86_64-w64-mingw32-windres");
        }
        r.compile().expect("icona del programma");
    }
}
