//! `eengine-provider-worker`: one provider call over stdio JSON-RPC
//! (eengine_provider::rpc). The host starts it with an empty environment;
//! nothing but the protocol goes to stdout; its heap is capped at the job's
//! `max_memory_mb`.

#[global_allocator]
static ALLOC: eengine_provider::worker::CappedAlloc = eengine_provider::worker::CappedAlloc;

fn main() {
    std::process::exit(eengine_provider::worker::worker_main());
}
