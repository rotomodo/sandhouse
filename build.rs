//! The iOS app's entitlements in the simulator (Sign in with Apple, the
//! Keychain): build/ios/simulator.entitlements, linked into the app binary's
//! __entitlements section, as Xcode does. Not in the signature: dx signs
//! simulator builds ad hoc, and macOS won't launch an ad-hoc app that claims
//! restricted entitlements there. Devices and the App Store get theirs from a
//! profile (build/ios/release.sh). Every other build: nothing.

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    let target = std::env::var("TARGET").unwrap_or_default();
    if target != "aarch64-apple-ios-sim" {
        return;
    }
    let manifest = std::env::var("CARGO_MANIFEST_DIR").expect("cargo sets CARGO_MANIFEST_DIR");
    let entitlements = std::path::Path::new(&manifest).join("build/ios/simulator.entitlements");
    println!("cargo::rerun-if-changed={}", entitlements.display());
    // Only the app binary: the flag has no place in other crates' links.
    println!(
        "cargo::rustc-link-arg-bins=-Wl,-sectcreate,__TEXT,__entitlements,{}",
        entitlements.display()
    );
}
