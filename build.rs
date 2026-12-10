use std::{env, fs, path::PathBuf};

fn main() {
    for (key, filename) in [
        ("PARAGON_USER_ELF", "user_program.elf"),
        ("PARAGON_INIT_ELF", "init.elf"),
        ("PARAGON_SERVICE_ELF", "service.elf"),
        ("PARAGON_SHELL_ELF", "shell.elf"),
        ("PARAGON_HELLO_ELF", "hello.elf"),
    ] {
        println!("cargo:rerun-if-env-changed={key}");
        let source = PathBuf::from(
            env::var_os(key)
                .unwrap_or_else(|| panic!("{key} must point to a separately compiled AArch64 ELF")),
        );
        println!("cargo:rerun-if-changed={}", source.display());
        let out = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join(filename);
        fs::copy(&source, out).unwrap_or_else(|e| panic!("failed to stage {filename}: {e}"));
    }
}
