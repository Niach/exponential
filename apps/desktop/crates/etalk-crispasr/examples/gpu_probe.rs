//! #EXP-2308: what the speech worker sees of this machine's GPUs BEFORE it
//! loads anything (no runtime, nothing on the GPU):
//!
//!   cargo run -p etalk-crispasr --example gpu_probe

fn main() {
    use etalk_crispasr::{gpu_probe, platform};
    for gpu in gpu_probe::found_gpus() {
        println!("found: {:?} {}", gpu.vendor, gpu.name);
    }
    println!("runtime supported: {}", platform::supported());
    println!("GPU driver present ({}): {}", platform::gpu_backend(), platform::gpu_driver_present());
    println!("driver version: {:?}", platform::driver_version());
    println!("if the driver were missing: {}", platform::no_driver_reason());
}
