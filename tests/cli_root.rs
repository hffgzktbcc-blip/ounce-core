//! `run-elf --root`, as started from the command line.

use std::process::Command;

/// `args.elf` prints its `argv`. Inside `--root` it must be named by its path there, not by the host path it was
/// started with, which the guest cannot open; outside `--root` the path is passed as given.
#[test]
fn a_program_inside_root_is_named_by_its_path_there() {
    let dir = std::env::temp_dir().join(format!("ounce_argv0_{}", std::process::id()));
    std::fs::create_dir_all(dir.join("root/usr/bin")).unwrap();
    for to in ["root/usr/bin/args", "outside"] {
        std::fs::copy("tests/linux-elf/bin/args.elf", dir.join(to)).unwrap();
    }
    let argv0 = |program: std::path::PathBuf| {
        let out = Command::new(env!("CARGO_BIN_EXE_ounce-core"))
            .arg("run-elf")
            .arg(program)
            .arg(format!("--root={}", dir.join("root").display()))
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&out.stdout).into_owned();
        text.lines().find_map(|l| l.strip_prefix("argv: ")).map(str::to_string)
    };
    let inside = argv0(dir.join("root/usr/bin/args"));
    let outside = argv0(dir.join("outside"));
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(inside.as_deref(), Some("/usr/bin/args"));
    assert_eq!(outside, Some(dir.join("outside").display().to_string()));
}
