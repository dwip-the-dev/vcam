fn main() {
    println!("cargo:rerun-if-changed=src/c_kernels/vcam_kernels.c");
    println!("cargo:rerun-if-changed=src/c_kernels/vcam_kernels.h");
    let mut build = cc::Build::new();
    build
        .file("src/c_kernels/vcam_kernels.c")
        .include("src/c_kernels")
        .flag_if_supported("-std=c11")
        .opt_level(3)
        .warnings(true);
    let target_arch = std::env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default();
    if target_arch == "aarch64" || target_arch == "arm" {
        // NEON is baseline on aarch64; make sure the compiler emits it for armv7 too.
        build.flag_if_supported("-mfpu=neon");
    }
    build.compile("vcam_kernels");
    println!("cargo:rustc-link-lib=m");
}
