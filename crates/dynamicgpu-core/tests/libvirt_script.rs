//! Tests that start real processes, kept apart from the tests that take
//! DynamicGPU's lock.
//!
//! Tests in one binary share one process. A process started by one test copies
//! every open file of the others until it runs its program, the lock file
//! included, so a lock another test has just released can still look taken.
//! That made `tests/setup.rs` fail once, when this test still lived there.

use std::fs;
use std::path::Path;

#[test]
fn the_libvirt_script_only_acts_before_a_start() {
    let script = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../host/libvirt/50-dynamicgpu"
    );
    for operation in ["start", "started", "stopped", "release", "reconnect"] {
        let status = std::process::Command::new("sh")
            .args([script, "vm", operation, "begin", "-"])
            .stdin(std::process::Stdio::null())
            .status()
            .unwrap();
        assert!(status.success(), "{operation}");
    }
}

/// Keeps it that way: no test binary that switches, checks or reads status
/// (all of which take or test the lock) also starts processes.
#[test]
fn tests_that_take_the_lock_start_no_processes() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
    let mut files = vec![dir.join("common/mod.rs"), dir.join("common/sim.rs")];
    for entry in fs::read_dir(&dir).unwrap() {
        files.push(entry.unwrap().path());
    }
    let mut checked = 0;
    for path in files
        .iter()
        .filter(|p| p.extension().is_some_and(|e| e == "rs"))
    {
        let text = fs::read_to_string(path).unwrap();
        let locks = ["mod common", "StateStore", "status::read", "setup::check"]
            .iter()
            .any(|w| text.contains(w));
        if !locks || path.ends_with("libvirt_script.rs") {
            continue;
        }
        checked += 1;
        for spawn in ["Command::new", "process::Command", ".spawn()"] {
            assert!(
                !text.contains(spawn),
                "{} takes the lock and starts processes ({spawn}); move that test into its own binary",
                path.display()
            );
        }
    }
    assert!(checked >= 8, "{checked}");
}
