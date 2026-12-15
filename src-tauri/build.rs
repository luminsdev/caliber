fn main() {
    #[cfg(target_os = "windows")]
    let attrs = tauri_build::Attributes::new()
        .windows_attributes(tauri_build::WindowsAttributes::new_without_app_manifest());

    #[cfg(not(target_os = "windows"))]
    let attrs = tauri_build::Attributes::new();

    if let Err(err) = tauri_build::try_build(attrs) {
        let _ = std::io::Write::write_all(
            &mut std::io::stderr(),
            format!("tauri-build failed: {err}\n").as_bytes(),
        );
        std::process::exit(1);
    }

    embed_windows_manifest();
}

#[cfg(target_os = "windows")]
fn embed_windows_manifest() {
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("msvc") {
        return;
    }

    let out_dir = match std::env::var("OUT_DIR") {
        Ok(dir) => dir,
        Err(err) => {
            let _ = std::io::Write::write_all(
                &mut std::io::stderr(),
                format!("Failed to resolve OUT_DIR for Windows asInvoker manifest: {err}\n")
                    .as_bytes(),
            );
            std::process::exit(1);
        }
    };

    let manifest_path = std::path::PathBuf::from(out_dir).join("caliber.manifest");
    const MANIFEST_XML: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3">
    <security>
      <requestedPrivileges>
        <requestedExecutionLevel level="asInvoker" uiAccess="false" />
      </requestedPrivileges>
    </security>
  </trustInfo>
  <dependency>
    <dependentAssembly>
      <assemblyIdentity
        type="win32"
        name="Microsoft.Windows.Common-Controls"
        version="6.0.0.0"
        processorArchitecture="*"
        publicKeyToken="6595b64144ccf1df"
        language="*"
      />
    </dependentAssembly>
  </dependency>
</assembly>
"#;

    if let Err(err) = std::fs::write(&manifest_path, MANIFEST_XML) {
        let _ = std::io::Write::write_all(
            &mut std::io::stderr(),
            format!(
                "Failed to write Windows asInvoker manifest to {}: {err}\n",
                manifest_path.display()
            )
            .as_bytes(),
        );
        std::process::exit(1);
    }

    println!("cargo:rustc-link-arg=/MANIFEST:EMBED");
    println!(
        "cargo:rustc-link-arg=/MANIFESTINPUT:{}",
        manifest_path.display()
    );
}

#[cfg(not(target_os = "windows"))]
fn embed_windows_manifest() {}
