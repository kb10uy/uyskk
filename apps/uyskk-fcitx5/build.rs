use std::env;

fn main() {
    println!("cargo:rerun-if-changed=cpp");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("linux") {
        return;
    }
    let fcitx = pkg_config::Config::new()
        .atleast_version("5.1.13")
        .cargo_metadata(false)
        .probe("Fcitx5Module")
        .unwrap();

    // A debug and a release build can be loaded by the same Fcitx, where names have to be unique.
    let name = if env::var("PROFILE").as_deref() == Ok("release") {
        "\"uyskk\""
    } else {
        "\"uyskk-dev\""
    };
    let mut build = cc::Build::new();
    build
        .cpp(true)
        .std("c++20")
        .define("UYSKK_NAME", name)
        .includes(&fcitx.include_paths);
    build.clone().file("cpp/addon.cpp").compile("uyskk_addon");
    // Only the tests link this one, with an attribute in `src/tests.rs`.
    build
        .cargo_metadata(false)
        .file("cpp/harness.cpp")
        .compile("uyskk_harness");

    // The libraries have to follow the objects that use them.
    for path in &fcitx.link_paths {
        println!("cargo:rustc-link-search=native={}", path.display());
    }
    for library in &fcitx.libs {
        println!("cargo:rustc-link-lib={library}");
    }
}
