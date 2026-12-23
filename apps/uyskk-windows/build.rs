use std::env;

fn main() {
    println!("cargo:rerun-if-changed=resources.rc");
    println!("cargo:rerun-if-changed=../../assets/icon.ico");
    if env::var_os("CARGO_CFG_WINDOWS").is_some() {
        embed_resource::compile_for_cdylib("resources.rc", embed_resource::NONE)
            .manifest_required()
            .unwrap();
    }
}
