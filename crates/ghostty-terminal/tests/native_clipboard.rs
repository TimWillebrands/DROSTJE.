#![cfg(any(target_os = "macos", target_os = "linux"))]

use std::{fs, path::PathBuf, process::Command};

#[test]
fn clipboard_preserves_lengths_and_permission_results() {
    let temporary = Command::new("mktemp")
        .args(["-d", "-t", "drost-native-clipboard.XXXXXXXX"])
        .output()
        .expect("create isolated native clipboard regression directory");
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
    let executable = scratch.0.join("native-clipboard");
    let source = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/native_clipboard.c");
    let compile = Command::new("cc")
        .args(["-std=c11", "-Wall", "-Wextra", "-Werror"])
        .arg(source)
        .arg("-o")
        .arg(&executable)
        .output()
        .expect("compile native clipboard regression harness");
    assert!(compile.status.success(), "{compile:?}");
    let result = Command::new(executable)
        .output()
        .expect("run native clipboard regression harness");
    assert!(result.status.success(), "{result:?}");
}
