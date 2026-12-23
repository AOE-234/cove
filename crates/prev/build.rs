//! Gives the program its icon, version and manifest.

/// What Explorer and the taskbar show of the program, and what Windows is
/// to know before it starts: that it draws sharply on every display, takes
/// long paths and UTF-8, and wants the modern controls in its boxes.
#[allow(
    clippy::disallowed_methods,
    reason = "Only create generated files in Cargo's OUT_DIR"
)]
fn main() {
    let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    let version = include_str!("COVE_VERSION");
    println!("cargo:rerun-if-changed=COVE_VERSION");
    let [shown, build] = version
        .split_whitespace()
        .collect::<Vec<_>>()
        .try_into()
        .expect("COVE_VERSION must contain the release and build numbers");
    let mut numbers: Vec<u16> = shown.split('.').map(|n| n.parse().unwrap()).collect();
    numbers.push(build.rsplit('.').next().unwrap().parse().unwrap());
    let four = numbers
        .iter()
        .map(u16::to_string)
        .collect::<Vec<_>>()
        .join(",");

    std::fs::write(out.join("cove.ico"), icon()).unwrap();
    std::fs::write(out.join("cove.manifest"), MANIFEST).unwrap();
    let text = format!(
        r#"1 ICON "cove.ico"
1 24 "cove.manifest"
1 VERSIONINFO
FILEVERSION {four}
PRODUCTVERSION {four}
FILEOS 0x40004
FILETYPE 0x1
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904b0"
    BEGIN
      VALUE "FileDescription", "Cove"
      VALUE "FileVersion", "{shown}"
      VALUE "ProductName", "Cove"
      VALUE "ProductVersion", "{shown}"
      VALUE "InternalName", "Cove"
      VALUE "OriginalFilename", "Cove.exe"
      VALUE "LegalCopyright", "Built on prev by Scramble Tools. Free software under the GNU AGPL-3.0"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END
"#
    );
    std::fs::write(out.join("cove.rc"), text).unwrap();
    let object = out.join("cove-resources.o");
    let done = std::process::Command::new("x86_64-w64-mingw32-windres")
        .current_dir(&out)
        .args(["-i", "cove.rc", "-O", "coff", "-o"])
        .arg(&object)
        .status();
    assert!(
        done.is_ok_and(|status| status.success()),
        "could not embed Cove's icon and version: llvm-mingw's windres is needed"
    );
    println!("cargo:rustc-link-arg-bin=prev={}", object.display());
    // Windows looks for most libraries beside the program first, which for an
    // installer is the folder of downloads. This has those the program is
    // linked to come from Windows' own folder (LOAD_LIBRARY_SEARCH_SYSTEM32);
    // `main` sees to the others.
    println!("cargo:rustc-link-arg-bin=prev=-Wl,-Xlink=-dependentloadflag:0x800");
}

/// One icon file of every size Windows asks for on its usual displays, each
/// kept as its PNG.
fn icon() -> Vec<u8> {
    let sizes = [16_u32, 20, 24, 32, 40, 48, 64, 96, 128, 256];
    let pictures = sizes.map(|size| {
        let path = format!("icon/{size}.png");
        println!("cargo:rerun-if-changed={path}");
        std::fs::read(&path).unwrap_or_else(|error| panic!("{path}: {error}"))
    });
    let mut icon = Vec::from([0, 0, 1, 0, sizes.len() as u8, 0]);
    let mut at = 6 + 16 * sizes.len() as u32;
    for (size, picture) in sizes.iter().zip(&pictures) {
        // 256 is written as 0.
        icon.extend([*size as u8, *size as u8, 0, 0, 1, 0, 32, 0]);
        icon.extend((picture.len() as u32).to_le_bytes());
        icon.extend(at.to_le_bytes());
        at += picture.len() as u32;
    }
    icon.extend(pictures.concat());
    icon
}

const MANIFEST: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <dependency><dependentAssembly>
    <assemblyIdentity type="win32" name="Microsoft.Windows.Common-Controls" version="6.0.0.0" processorArchitecture="*" publicKeyToken="6595b64144ccf1df" language="*"/>
  </dependentAssembly></dependency>
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3"><security><requestedPrivileges>
    <requestedExecutionLevel level="asInvoker" uiAccess="false"/>
  </requestedPrivileges></security></trustInfo>
  <compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1"><application>
    <supportedOS Id="{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}"/>
  </application></compatibility>
  <application xmlns="urn:schemas-microsoft-com:asm.v3"><windowsSettings>
    <dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2</dpiAwareness>
    <longPathAware xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">true</longPathAware>
    <activeCodePage xmlns="http://schemas.microsoft.com/SMI/2019/WindowsSettings">UTF-8</activeCodePage>
    <heapType xmlns="http://schemas.microsoft.com/SMI/2020/WindowsSettings">SegmentHeap</heapType>
  </windowsSettings></application>
</assembly>
"#;
