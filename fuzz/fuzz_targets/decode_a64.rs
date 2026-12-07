#![no_main]

use libfuzzer_sys::fuzz_target;
use ounce_core::decode_oracle_hook::decode;

fuzz_target!(|data: &[u8]| {
    for chunk in data.chunks_exact(4) {
        let word = u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
        let insn = decode(word);
        let _ = std::hint::black_box(format!("{insn:?}"));
    }
});
