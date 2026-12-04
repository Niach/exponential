//! exponential-cloud-host (#EXP-2364, cloud devices package 3): one daemon
//! per box. It runs Firecracker v1.18 under the jailer for every cloud
//! device placed on the box and reports to apps/web over an outbound,
//! signed WebSocket. The guest-facing contract (MMDS, vsock, drives, boot
//! args) is [`guest_contract`], shared with the image (#EXP-2365).

pub mod abuse;
pub mod client;
pub mod backup;
pub mod config;
pub mod fc_api;
pub mod guest_contract;
pub mod jail;
pub mod network;
pub mod platform;
pub mod protocol;
pub mod resolver;
pub mod secret;
pub mod storage;
pub mod tier;
pub mod uffd;
pub mod vm;

#[cfg(test)]
pub(crate) mod testing;
