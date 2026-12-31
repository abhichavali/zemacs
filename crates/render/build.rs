//! Compile the Objective-C half, on the one platform that has it.

fn main() {
    println!("cargo:rerun-if-changed=src/titlebar.m");
    // The target and not the host: this file is compiled for the host.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("macos") {
        return;
    }
    cc::Build::new().file("src/titlebar.m").flag("-fobjc-arc").flag("-Wno-unused-parameter").compile("zemacs_titlebar");
    println!("cargo:rustc-link-lib=framework=AppKit");
}
