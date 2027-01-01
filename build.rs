use std::{env, fs, path::Path};

const MANIFEST: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <dependency><dependentAssembly>
    <assemblyIdentity type="win32" name="Microsoft.Windows.Common-Controls" version="6.0.0.0" processorArchitecture="*" publicKeyToken="6595b64144ccf1df" language="*"/>
  </dependentAssembly></dependency>
  <application xmlns="urn:schemas-microsoft-com:asm.v3"><windowsSettings>
    <dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2</dpiAwareness>
  </windowsSettings></application>
</assembly>"#;

// Hand-written .res: the toolchain ships no resource compiler, but LLD links .res files directly.
fn resource(kind: u16, name: u16, data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend((data.len() as u32).to_le_bytes());
    out.extend(32u32.to_le_bytes());
    for v in [0xFFFF, kind, 0xFFFF, name] {
        out.extend(v.to_le_bytes());
    }
    out.extend([0; 16]);
    out.extend(data);
    out.resize(out.len().next_multiple_of(4), 0);
    out
}

/// Splits an .ico file into one resource per image and the group that lists them.
fn icon(ico: &[u8]) -> Vec<u8> {
    let count = ico[4] as usize;
    let mut out = Vec::new();
    let mut group = ico[..6].to_vec();
    for i in 0..count {
        let entry = &ico[6 + 16 * i..][..16];
        let field = |at: usize| u32::from_le_bytes(entry[at..at + 4].try_into().unwrap()) as usize;
        let id = i as u16 + 1;
        out.extend(resource(3, id, &ico[field(12)..][..field(8)]));
        group.extend(&entry[..12]);
        group.extend(id.to_le_bytes());
    }
    out.extend(resource(14, 1, &group));
    out
}

fn main() {
    let path = Path::new(&env::var("OUT_DIR").unwrap()).join("app.res");
    let res = [resource(0, 0, &[]), resource(24, 1, MANIFEST.as_bytes()), icon(&fs::read("assets/icon.ico").unwrap())].concat();
    fs::write(&path, res).unwrap();
    println!("cargo:rustc-link-arg-bins={}", path.display());
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=assets/icon.ico");
}
