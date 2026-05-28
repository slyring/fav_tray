fn main() {
    println!("cargo:warning=build.rs running on {}", std::env::consts::OS);

    #[cfg(target_os = "windows")]
    {
        println!("cargo:rerun-if-changed=assets/icon.ico");

        let icon_exists = std::path::Path::new("assets/icon.ico").exists();
        println!("cargo:warning=icon.ico exists: {}", icon_exists);

        if icon_exists {
            let mut res = winres::WindowsResource::new();
            res.set_icon_with_id("assets/icon.ico", "tray-default");

            let sdk_dirs = [
                r"C:\Program Files (x86)\Windows Kits\10\bin\10.0.22621.0\x64",
                r"C:\Program Files (x86)\Windows Kits\10\bin\10.0.19041.0\x64",
                r"C:\Program Files (x86)\Windows Kits\10\bin\10.0.18362.0\x64",
                r"C:\Program Files\Windows Kits\10\bin\10.0.22621.0\x64",
                r"C:\Program Files\Windows Kits\10\bin\10.0.19041.0\x64",
            ];
            let mut found = false;
            for dir in &sdk_dirs {
                let rc = std::path::Path::new(dir).join("rc.exe");
                if rc.exists() {
                    println!("cargo:warning=using rc.exe at {}", dir);
                    res.set_toolkit_path(dir);
                    found = true;
                    break;
                }
            }
            if !found {
                println!("cargo:warning=rc.exe not found in any SDK dir");
            }

            match res.compile() {
                Ok(_) => println!("cargo:warning=winres compile succeeded"),
                Err(e) => println!("cargo:warning=winres compile failed: {}", e),
            }
        }
    }
}
