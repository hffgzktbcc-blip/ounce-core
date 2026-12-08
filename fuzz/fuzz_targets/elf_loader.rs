#![no_main]

use libfuzzer_sys::fuzz_target;
use ounce_core::{run_elf, EngineKind, RunOptions, StopClass};

fuzz_target!(|data: &[u8]| {
    if data.len() > 256 * 1024 {
        return;
    }
    let interp = run_elf(
        data,
        &RunOptions {
            engine: EngineKind::Interpreter,
            max_instructions: 64,
            deterministic: true,
            guest_args: Vec::new(),
        },
    );
    if interp.stop_class() != StopClass::LoaderError {
        let _ = run_elf(
            data,
            &RunOptions {
                engine: EngineKind::Tier3,
                max_instructions: 64,
                deterministic: true,
                guest_args: Vec::new(),
            },
        );
    }
});
