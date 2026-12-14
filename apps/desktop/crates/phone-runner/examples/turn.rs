//! One real turn on the Mac/Linux host, the same code the phones run:
//!   cargo run --release -p phone-runner --example turn -- <data dir> [model id] [prompt…]
//! Downloads the model on first use (this command line is the consent).

use std::sync::mpsc;
use std::sync::Arc;

use phone_runner::{PhoneRunner, RunnerConfig, RunnerEvent, TurnListener};

struct Print(mpsc::Sender<()>);

impl TurnListener for Print {
    fn on_event(&self, event: RunnerEvent) {
        match event {
            RunnerEvent::Text(text) => eprint!("{text}"),
            RunnerEvent::Ended { reply } => {
                eprintln!("\n[ended] reply = {reply:?}");
                let _ = self.0.send(());
            }
            other => eprintln!("[{other:?}]"),
        }
    }
}

fn main() -> Result<(), String> {
    let mut args = std::env::args().skip(1);
    let dir = args.next().ok_or("usage: turn <data dir> [model id] [prompt…]")?;
    let model = args.next().unwrap_or_else(|| "qwen3.5-0.8b".to_string());
    let prompt = args.collect::<Vec<_>>().join(" ");
    let prompt = if prompt.is_empty() {
        "What time is it right now?".to_string()
    } else {
        prompt
    };

    let runner = PhoneRunner::new(RunnerConfig {
        data_dir: dir.into(),
        session_id: "local:host".to_string(),
        system: None,
    })?;
    runner.accept(&model, 0)?;
    let mut last = 0;
    runner.download(&model, &mut |done, total| {
        if done - last > 50 << 20 || done == total {
            eprintln!("download {} / {} MB", done >> 20, total >> 20);
            last = done;
        }
        true
    })?;
    let started = std::time::Instant::now();
    runner.load(&model)?;
    eprintln!("loaded in {:?}", started.elapsed());
    let (tx, rx) = mpsc::channel();
    let started = std::time::Instant::now();
    runner.send(&prompt, Arc::new(Print(tx)))?;
    rx.recv().map_err(|err| err.to_string())?;
    eprintln!("turn took {:?}", started.elapsed());
    Ok(())
}
