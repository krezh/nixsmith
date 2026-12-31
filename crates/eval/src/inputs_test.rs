use std::cell::Cell;

use tokio::io::repeat;

use super::*;

const LONG: u64 = 40 * 1024 * 1024;

#[tokio::test]
async fn a_very_long_line_is_passed_on_in_pieces() {
    let (passed_on, longest) = (Cell::new(0), Cell::new(0));
    let log = |text: &str| {
        passed_on.set(passed_on.get() + text.len());
        longest.set(longest.get().max(text.len()));
    };
    let printed = repeat(b'x').take(LONG).chain(&b"\nerror: it failed\n"[..]);
    pass_on(printed, &log).await.unwrap();
    assert_eq!(passed_on.get() as u64, LONG + 18);
    assert!(longest.get() <= MAX_PRINTED);
}

#[tokio::test]
async fn a_lock_file_that_leads_elsewhere_is_not_read() {
    let repo = std::env::temp_dir().join(format!("nixsmith-lock-{}", std::process::id()));
    std::fs::create_dir(&repo).unwrap();
    std::os::unix::fs::symlink("/dev/zero", repo.join("flake.lock")).unwrap();
    let found = fetched_inputs(&repo).await;
    std::fs::remove_dir_all(&repo).unwrap();
    assert!(found.unwrap().is_empty());
}

#[test]
fn only_locked_inputs_have_a_path() {
    let hash = "sha256-47DEQpj8HBSa+/TImW+5JCeuQeRkm5NMpJWZG3hSuFU=";
    let lock = format!(
        r#"{{"nodes": {{
            "a": {{"locked": {{"narHash": "{hash}", "type": "github"}}}},
            "again": {{"locked": {{"narHash": "{hash}", "type": "tarball"}}}},
            "part": {{"locked": {{"path": "./part", "type": "path"}}, "parent": []}},
            "wrong": {{"locked": {{"narHash": "sha256-no"}}}},
            "root": {{"inputs": {{"a": "a"}}}}
        }}}}"#
    );
    assert_eq!(
        locked_paths(lock.as_bytes()),
        [source_path(hash.parse().unwrap())]
    );
    assert!(locked_paths(b"{}").is_empty());
    assert!(locked_paths(b"not a lock file").is_empty());
}
