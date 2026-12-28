//! Compile the Objective-C half, on the one platform that has it.

fn main() {
    println!("cargo:rerun-if-changed=src/drag.m");
    // The target and not the host: this file is compiled for the host.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("macos") {
        return;
    }
    let mut build = cc::Build::new();
    build.file("src/drag.m").flag("-fobjc-arc").flag("-Wno-unused-parameter");
    if std::env::var_os("CARGO_FEATURE_PROBE").is_some() {
        build.define("ZEMACS_DRAG_PROBE", None);
    }
    build.compile("zemacs_drag");
    for framework in ["AppKit", "ImageIO", "CoreGraphics", "UniformTypeIdentifiers"] {
        println!("cargo:rustc-link-lib=framework={framework}");
    }
}
