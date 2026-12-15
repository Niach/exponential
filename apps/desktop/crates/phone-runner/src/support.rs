//! Whether this phone can run the on-device model at all.
//!
//! llama.cpp's Android build picks its CPU kernels at compile time
//! (`GGML_CPU_ARM_ARCH`, read by llama-cpp-sys-2; unset = plain `armv8-a`).
//! `armv8.2-a+dotprod` is much faster on quantized models, but a phone
//! without those instructions (2017 and older) would crash in it. Choosing
//! at run time (`GGML_CPU_ALL_VARIANTS`) is not open to an app with ONE
//! native library: it needs llama.cpp, ggml and one library per CPU variant
//! as separate shared objects, the shared C++ runtime, and native libraries
//! extracted to a directory ggml can list. So a build that asks for more
//! than the phone has says so before any of llama.cpp runs.

/// What a person reads on a phone that cannot run the model.
pub const TOO_OLD: &str = "This phone is too old for the on-device agent";

/// [`TOO_OLD`] when this build's llama.cpp needs instructions this phone
/// does not have. Ask before offering a download.
pub fn unsupported() -> Option<&'static str> {
    #[cfg(all(target_os = "android", target_arch = "aarch64"))]
    let missing = lacks(option_env!("GGML_CPU_ARM_ARCH"), &|feature| match feature {
        "dotprod" => std::arch::is_aarch64_feature_detected!("dotprod"),
        "fp16" => std::arch::is_aarch64_feature_detected!("fp16"),
        "i8mm" => std::arch::is_aarch64_feature_detected!("i8mm"),
        // An extension this list does not know cannot be vouched for.
        _ => false,
    });
    #[cfg(not(all(target_os = "android", target_arch = "aarch64")))]
    let missing = false;
    missing.then_some(TOO_OLD)
}

/// Whether `arch` (`armv8.2-a+dotprod`) asks for an extension `has` denies.
#[cfg(any(test, all(target_os = "android", target_arch = "aarch64")))]
fn lacks(arch: Option<&str>, has: &dyn Fn(&str) -> bool) -> bool {
    arch.is_some_and(|arch| arch.split('+').skip(1).any(|feature| !has(feature)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_missing_extension_refuses_the_phone() {
        let has = |feature: &str| feature == "dotprod";
        assert!(!lacks(None, &has));
        assert!(!lacks(Some("armv8-a"), &has));
        assert!(!lacks(Some("armv8.2-a+dotprod"), &has));
        assert!(lacks(Some("armv8.2-a+dotprod+i8mm"), &has));
        assert!(lacks(Some("armv8.2-a+dotprod"), &|_| false));
        assert_eq!(unsupported(), None);
    }
}
