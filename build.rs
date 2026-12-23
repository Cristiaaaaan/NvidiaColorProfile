// Incorpora icona, manifest e versione nell'exe.
use std::{env, fs, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=res");
    let folder = env::var("OUT_DIR").unwrap();
    let object = format!("{folder}/app.o");
    let status = Command::new("windres")
        .args(["res/app.rc", "-O", "coff", "-o", &object])
        .status()
        .expect("serve windres (incluso in MinGW-w64)");
    assert!(status.success(), "windres non ha compilato res/app.rc");
    println!("cargo:rustc-link-arg-bins={object}");
    // Il gcc di MinGW aggiunge da solo un secondo manifest: gliene facciamo trovare uno vuoto (script di ld).
    fs::write(format!("{folder}/default-manifest.o"), "/* vuoto */").unwrap();
    println!("cargo:rustc-link-arg-bins=-B{folder}");
}
