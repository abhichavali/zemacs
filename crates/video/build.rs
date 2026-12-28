//! Compile the Objective-C half, on the one platform that has it.

fn main() {
    println!("cargo:rerun-if-changed=src/player.m");
    // The target and not the host: this file is compiled for the host.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("macos") {
        return;
    }
    cc::Build::new().file("src/player.m").flag("-fobjc-arc").compile("zemacs_player");
    for framework in ["AVFoundation", "CoreMedia", "CoreVideo", "CoreGraphics", "Foundation"] {
        println!("cargo:rustc-link-lib=framework={framework}");
    }
}
