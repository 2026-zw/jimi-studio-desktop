use std::{env, path::PathBuf, process::Command};

fn main() {
    let target = env::var("TARGET").expect("Cargo target");
    if !target.contains("windows") {
        return;
    }
    println!("cargo:rerun-if-changed=assets/windows.rc");
    println!("cargo:rerun-if-changed=assets/jimi-studio.ico");
    let directory = PathBuf::from(env::var_os("OUT_DIR").expect("Cargo output directory"));
    let (compiler, output) = if target.ends_with("msvc") {
        let output = directory.join("jimi-studio.res");
        let mut command = Command::new("rc.exe");
        command
            .args(["/nologo", "/fo"])
            .arg(&output)
            .arg("assets/windows.rc");
        (command, output)
    } else {
        let output = directory.join("jimi-studio.o");
        let mut command = Command::new("windres");
        command
            .args([
                "--input",
                "assets/windows.rc",
                "--output-format=coff",
                "--output",
            ])
            .arg(&output);
        (command, output)
    };
    let mut compiler = compiler;
    let status = compiler
        .status()
        .expect("Windows resource compiler (rc.exe or windres) is required");
    assert!(
        status.success(),
        "failed to embed the JimiStudio application icon"
    );
    println!(
        "cargo:rustc-link-arg-bin=jimi-serial-prototype={}",
        output.display()
    );
}
