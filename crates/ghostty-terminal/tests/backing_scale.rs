#![cfg(target_os = "macos")]

use std::{fs, path::PathBuf, process::Command};

#[test]
fn moving_to_another_display_rescales_the_ghostty_layer() {
    let temporary = Command::new("mktemp")
        .args(["-d", "-t", "drost-backing-scale.XXXXXXXX"])
        .output()
        .expect("create isolated backing scale regression directory");
    assert!(temporary.status.success(), "mktemp failed: {temporary:?}");
    struct Scratch(PathBuf);
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    let scratch = Scratch(PathBuf::from(
        String::from_utf8(temporary.stdout)
            .expect("temporary path is UTF-8")
            .trim_end(),
    ));
    let executable = scratch.0.join("backing-scale");
    let source = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/backing_scale.m");
    let compile = Command::new("cc")
        .args(["-Wall", "-Wextra", "-Werror", "-fno-objc-arc"])
        .arg(source)
        .args(["-framework", "AppKit", "-framework", "QuartzCore"])
        .arg("-o")
        .arg(&executable)
        .output()
        .expect("compile backing scale regression harness");
    assert!(compile.status.success(), "{compile:?}");
    let result = Command::new(executable)
        .output()
        .expect("run backing scale regression harness");
    assert!(result.status.success(), "{result:?}");
}
