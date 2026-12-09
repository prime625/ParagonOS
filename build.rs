use std::{env, fs, path::PathBuf};

fn main() {
    println!("cargo:rerun-if-env-changed=PARAGON_USER_ELF");
    let source = env::var_os("PARAGON_USER_ELF")
        .expect("PARAGON_USER_ELF must point to the separately compiled user ELF");
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("user_program.elf");
    fs::copy(source, &out).expect("failed to stage independently compiled user ELF");
}
