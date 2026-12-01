//! Embeds the piano sample sets into the executable so the app runs from a
//! single file with no installation.
use std::fmt::Write;
use std::path::PathBuf;

fn main() {
    let root = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("../../assets/samples");
    let mut out = String::from("pub static SAMPLE_SETS: &[(&str, &str, &[(&str, &[u8])])] = &[\n");
    let mut sets: Vec<_> = std::fs::read_dir(&root)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    sets.sort();
    for set in sets {
        let id = set.file_name().unwrap().to_string_lossy().to_string();
        let manifest = set.join("set.toml");
        println!("cargo:rerun-if-changed={}", manifest.display());
        let mut files: Vec<_> = std::fs::read_dir(&set)
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == "ogg"))
            .collect();
        files.sort();
        writeln!(out, "    (\"{id}\", include_str!(r\"{}\"), &[", manifest.display()).unwrap();
        for f in files {
            let name = f.file_name().unwrap().to_string_lossy().to_string();
            writeln!(out, "        (\"{name}\", include_bytes!(r\"{}\")),", f.display()).unwrap();
        }
        out.push_str("    ]),\n");
    }
    out.push_str("];\n");
    let dest = PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("samples.rs");
    std::fs::write(dest, out).unwrap();
    println!("cargo:rerun-if-changed={}", root.display());
}
