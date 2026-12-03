use std::{env, path::PathBuf, process::Command};

fn main() {
    for file in ["app-icon.rc", "estab.ico", "tray.manifest"] {
        println!("cargo:rerun-if-changed={file}");
    }
    if env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("msvc") {
        return;
    }

    let root = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap());
    let resource = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("app-icon.res");
    let compiler = find_msvc_tools::find_windows_sdk(env::consts::ARCH)
        .and_then(|sdk| {
            sdk.path()
                .map(|path| path.join("rc.exe"))
                .find(|path| path.is_file())
        })
        .unwrap_or_else(|| PathBuf::from("rc.exe"));
    let status = Command::new(compiler)
        .current_dir(&root)
        .args(["/nologo", "/fo"])
        .arg(&resource)
        .arg("app-icon.rc")
        .status()
        .expect("run the Windows SDK resource compiler (rc.exe)");
    assert!(
        status.success(),
        "compiling the EsTab icon failed: {status}"
    );
    for binary in ["estab-tray", "estab-host"] {
        println!("cargo:rustc-link-arg-bin={binary}={}", resource.display());
    }

    let manifest = root.join("tray.manifest");
    println!("cargo:rustc-link-arg-bin=estab-tray=/MANIFEST:EMBED");
    println!(
        "cargo:rustc-link-arg-bin=estab-tray=/MANIFESTINPUT:{}",
        manifest.display()
    );
}
