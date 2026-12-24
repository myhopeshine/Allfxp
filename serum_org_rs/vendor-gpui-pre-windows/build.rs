// PATCHED for Linux -> x86_64-pc-windows-gnu cross builds (route A).
//
// Upstream build.rs compiles HLSL with fxc.exe, but only under
// `cfg(all(target_os = "windows", not(debug_assertions)))` of the *host*, so
// cross builds never produce OUT_DIR/shaders_bytes.rs (gpui-kit issue #3902).
// This patch copies a pregenerated shaders_bytes_pregen.rs (baked once on a
// Windows machine with the same fxc invocations as upstream, see
// gpui_spike/gen-shaders.ps1) into OUT_DIR, so the Docker build needs no
// fxc.exe, no wine and no Windows SDK.

fn main() {
    println!("cargo:rerun-if-changed=shaders_bytes_pregen.rs");
    let out_dir = std::env::var("OUT_DIR").expect("OUT_DIR");
    let dest = std::path::Path::new(&out_dir).join("shaders_bytes.rs");
    std::fs::copy("shaders_bytes_pregen.rs", &dest)
        .expect("copy pregenerated shaders_bytes_pregen.rs to OUT_DIR");
}
