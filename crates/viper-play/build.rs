fn main() {
    println!("cargo::rerun-if-changed=assets/viper.ico");
    println!("cargo::rerun-if-changed=build.rs");

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        println!("cargo::rustc-link-arg-bins=/EXPORT:D3D12SDKVersion,DATA");
        println!("cargo::rustc-link-arg-bins=/EXPORT:D3D12SDKPath,DATA");
    }

    let mut res = winresource::WindowsResource::new();
    res.set_icon("assets/viper.ico");
    res.set("ProductName", "VIper");
    res.set("FileDescription", "VIper Mod Loader");
    res.set("CompanyName", "VIper Community");
    res.set("LegalCopyright", "VIper Community (GPL-3.0-or-later)");
    res.set("OriginalFilename", "viper.exe");
    res.set("InternalName", "viper");
    res.set_manifest(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <assemblyIdentity type="win32" name="VIperCommunity.VIper" version="1.0.0.0" processorArchitecture="amd64"/>
  <description>VIper Mod Loader</description>
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3">
    <security>
      <requestedPrivileges>
        <requestedExecutionLevel level="asInvoker" uiAccess="false"/>
      </requestedPrivileges>
    </security>
  </trustInfo>
  <compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1">
    <application>
      <supportedOS Id="{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}"/>
      <supportedOS Id="{1f676c76-80e1-4239-95bb-83d0f6d0da78}"/>
    </application>
  </compatibility>
  <application xmlns="urn:schemas-microsoft-com:asm.v3">
    <windowsSettings>
      <dpiAware xmlns="http://schemas.microsoft.com/SMI/2005/WindowsSettings">true/pm</dpiAware>
      <dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2</dpiAwareness>
    </windowsSettings>
  </application>
</assembly>
"#,
    );

    if let Err(e) = res.compile() {
        // On non-Windows cross-check hosts without windres/rc.exe, don't fail `cargo check`.
        if cfg!(windows) {
            panic!("failed to compile Windows resources: {e}");
        } else {
            println!("cargo::warning=skipped Windows resource compilation on non-Windows host: {e}");
        }
    }
}
