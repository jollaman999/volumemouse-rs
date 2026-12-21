//! Builds the Windows resources into volumemouse-rs.exe: the speaker icon
//! (drawn by src/icon.rs), the manifest (Per-Monitor V2 DPI awareness, so
//! cursor and window positions are in physical pixels) and the version
//! information. Fails the build when windres fails, so an exe never ships
//! without its manifest.

use std::path::Path;
use std::process::Command;

#[allow(dead_code)]
#[path = "src/icon.rs"]
mod icon;

/// The year in the copyright notice of the version information.
const COPYRIGHT_YEAR: &str = "2026";

/// Icon sizes in the file icon. The tray icon is drawn at run time.
const ICON_SIZES: [u32; 7] = [16, 20, 24, 32, 40, 48, 64];
/// The file icon's colour, a blue that reads on light and dark backgrounds.
const ICON_RGB: [u8; 3] = [0x00, 0x78, 0xd4];

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=src/icon.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let out = std::env::var("OUT_DIR").expect("set by cargo");
    let out = Path::new(&out);
    let ico = out.join("volumemouse-rs.ico");
    let manifest = out.join("volumemouse-rs.manifest");
    let rc = out.join("volumemouse-rs.rc");
    let obj = out.join("volumemouse-rs-res.o");
    std::fs::write(&ico, icon::ico(&ICON_SIZES, ICON_RGB)).expect("write the icon");
    std::fs::write(&manifest, manifest_xml()).expect("write the manifest");
    let script = format!(
        "1 ICON {}\n1 24 {}\n{}",
        rc_string(&ico.to_string_lossy()),
        rc_string(&manifest.to_string_lossy()),
        version_info()
    );
    std::fs::write(&rc, script).expect("write the resource script");
    let windres =
        std::env::var("WINDRES").unwrap_or_else(|_| "x86_64-w64-mingw32-windres".to_string());
    let status = Command::new(&windres)
        .arg(&rc)
        .args(["-O", "coff", "-o"])
        .arg(&obj)
        .status()
        .unwrap_or_else(|e| panic!("run {windres}: {e}"));
    assert!(status.success(), "{windres} failed: {status}");
    println!("cargo:rustc-link-arg-bins={}", obj.display());
}

fn manifest_xml() -> String {
    let v = version_numbers().join(".");
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <assemblyIdentity type="win32" name="volumemouse-rs" version="{v}"/>
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3">
    <security>
      <requestedPrivileges>
        <requestedExecutionLevel level="asInvoker" uiAccess="false"/>
      </requestedPrivileges>
    </security>
  </trustInfo>
  <compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1">
    <application>
      <supportedOS Id="{{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}}"/>
    </application>
  </compatibility>
  <application xmlns="urn:schemas-microsoft-com:asm.v3">
    <windowsSettings>
      <dpiAware xmlns="http://schemas.microsoft.com/SMI/2005/WindowsSettings">true/pm</dpiAware>
      <dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2</dpiAwareness>
    </windowsSettings>
  </application>
</assembly>
"#
    )
}

/// major, minor, patch and 0, as the manifest and VERSIONINFO want four.
fn version_numbers() -> [String; 4] {
    let get = |k: &str| std::env::var(k).unwrap_or_else(|_| "0".to_string());
    [
        get("CARGO_PKG_VERSION_MAJOR"),
        get("CARGO_PKG_VERSION_MINOR"),
        get("CARGO_PKG_VERSION_PATCH"),
        "0".to_string(),
    ]
}

/// The VERSIONINFO resource: US English strings in Unicode (0409, 04B0).
/// FILEOS 0x40004 is VOS_NT_WINDOWS32, FILETYPE 1 is VFT_APP.
fn version_info() -> String {
    let numbers = version_numbers().join(",");
    let version = std::env::var("CARGO_PKG_VERSION").unwrap_or_default();
    let description = std::env::var("CARGO_PKG_DESCRIPTION").unwrap_or_default();
    // Cargo joins several authors with a colon.
    let authors = std::env::var("CARGO_PKG_AUTHORS")
        .unwrap_or_default()
        .replace(':', ", ");
    let license = std::env::var("CARGO_PKG_LICENSE").unwrap_or_default();
    let copyright = format!("Copyright (c) {COPYRIGHT_YEAR} {authors}. {license}");
    let strings = [
        ("CompanyName", authors),
        ("FileDescription", description),
        ("FileVersion", version.clone()),
        ("InternalName", "volumemouse-rs".to_string()),
        ("LegalCopyright", copyright),
        ("OriginalFilename", "volumemouse-rs.exe".to_string()),
        ("ProductName", "volumemouse-rs".to_string()),
        ("ProductVersion", version),
    ];
    let mut values = String::new();
    for (key, value) in strings {
        values.push_str(&format!("VALUE {}, {}\n", rc_string(key), rc_string(&value)));
    }
    format!(
        "1 VERSIONINFO\n\
         FILEVERSION {numbers}\n\
         PRODUCTVERSION {numbers}\n\
         FILEFLAGSMASK 0x3f\n\
         FILEFLAGS 0x0\n\
         FILEOS 0x40004\n\
         FILETYPE 0x1\n\
         FILESUBTYPE 0x0\n\
         BEGIN\n\
         BLOCK \"StringFileInfo\"\n\
         BEGIN\n\
         BLOCK \"040904B0\"\n\
         BEGIN\n\
         {values}\
         END\n\
         END\n\
         BLOCK \"VarFileInfo\"\n\
         BEGIN\n\
         VALUE \"Translation\", 0x0409, 0x04B0\n\
         END\n\
         END\n"
    )
}

/// A string literal of a resource script: a quote is doubled and a
/// backslash escaped, as windres reads both as escapes.
fn rc_string(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\"\""))
}
