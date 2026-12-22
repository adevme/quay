fn main() {
    println!("cargo:rerun-if-changed=assets/quay.ico");

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let out = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let ico = std::fs::canonicalize("assets/quay.ico").unwrap();
    let rc = out.join("app.rc");
    std::fs::write(
        &rc,
        format!(
            "1 ICON \"{}\"\n",
            ico.display().to_string().replace('\\', "/")
        ),
    )
    .unwrap();
    let res = out.join("app.res.o");
    let windres = if cfg!(windows) {
        "windres".to_string()
    } else {
        "x86_64-w64-mingw32-windres".to_string()
    };
    let ok = std::process::Command::new(windres)
        .arg(&rc)
        .arg("-O")
        .arg("coff")
        .arg("-o")
        .arg(&res)
        .status()
        .map(|s| s.success())
        .unwrap_or(false);

    if ok {
        println!("cargo:rustc-link-arg-bins={}", res.display());
    } else {
        println!("cargo:warning=windres not found, exe will have no icon");
    }
}
