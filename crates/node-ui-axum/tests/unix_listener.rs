// SPDX-License-Identifier: MIT

#![cfg(unix)]

use std::fs;
use std::os::unix::fs::{DirBuilderExt as _, FileTypeExt as _, MetadataExt as _, symlink};
use std::os::unix::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::time::Duration;

use bfte_node_ui_axum::get_unix_listener;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::UnixStream;

const SOCKET_NAME: &str = "ui.sock";

/// Owns an isolated directory and removes its test entries on drop.
struct TestDir {
    /// Directory containing only this test's paths.
    path: PathBuf,
}

impl TestDir {
    fn new() -> Self {
        let name = format!("bfte-ui-{:016x}", rand::random::<u64>());
        let candidate = std::env::temp_dir().join(&name);
        let path = if SocketAddr::from_pathname(candidate.join(SOCKET_NAME)).is_ok() {
            candidate
        } else {
            Path::new("/tmp").join(name)
        };
        fs::DirBuilder::new()
            .mode(0o700)
            .create(&path)
            .expect("create isolated test directory");
        Self { path }
    }

    fn entry(&self, name: &str) -> PathBuf {
        self.path.join(name)
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.path).expect("remove isolated test directory");
    }
}

fn entry_identity(path: &Path) -> (u64, u64) {
    let metadata = fs::symlink_metadata(path).expect("read entry metadata");
    (metadata.dev(), metadata.ino())
}

#[tokio::test]
async fn fresh_path_binds() {
    let dir = TestDir::new();
    let path = dir.entry(SOCKET_NAME);

    let listener = get_unix_listener(&path).await.expect("bind fresh path");

    assert_eq!(
        listener.local_addr().unwrap().as_pathname(),
        Some(path.as_path())
    );
    assert!(fs::symlink_metadata(&path).unwrap().file_type().is_socket());
}

#[tokio::test]
async fn regular_file_is_preserved() {
    let dir = TestDir::new();
    let path = dir.entry(SOCKET_NAME);
    let contents = b"existing data\0\xff\n";
    fs::write(&path, contents).unwrap();
    let identity = entry_identity(&path);

    assert!(get_unix_listener(&path).await.is_err());

    assert_eq!(fs::read(&path).unwrap(), contents);
    assert!(fs::symlink_metadata(&path).unwrap().file_type().is_file());
    assert_eq!(entry_identity(&path), identity);
}

#[tokio::test]
async fn live_listener_remains_reachable() {
    let dir = TestDir::new();
    let path = dir.entry(SOCKET_NAME);
    let listener = get_unix_listener(&path).await.unwrap();
    let identity = entry_identity(&path);

    assert!(get_unix_listener(&path).await.is_err());
    assert_eq!(entry_identity(&path), identity);

    tokio::time::timeout(Duration::from_secs(5), async {
        let mut client = UnixStream::connect(&path).await.unwrap();
        let (mut server, _) = listener.accept().await.unwrap();
        client.write_all(b"original listener").await.unwrap();
        let mut received = [0; 17];
        server.read_exact(&mut received).await.unwrap();
        assert_eq!(&received, b"original listener");
    })
    .await
    .expect("original listener remains reachable");
}

#[tokio::test]
async fn stale_socket_entry_is_preserved() {
    let dir = TestDir::new();
    let path = dir.entry(SOCKET_NAME);
    let listener = get_unix_listener(&path).await.unwrap();
    drop(listener);
    let identity = entry_identity(&path);

    assert!(get_unix_listener(&path).await.is_err());

    assert!(fs::symlink_metadata(&path).unwrap().file_type().is_socket());
    assert_eq!(entry_identity(&path), identity);
}

#[tokio::test]
async fn dangling_symlink_is_preserved() {
    let dir = TestDir::new();
    let path = dir.entry(SOCKET_NAME);
    let target = dir.entry("missing");
    symlink(&target, &path).unwrap();
    let identity = entry_identity(&path);

    assert!(get_unix_listener(&path).await.is_err());

    assert_eq!(fs::read_link(&path).unwrap(), target);
    assert_eq!(entry_identity(&path), identity);
    assert_eq!(
        fs::symlink_metadata(&target).unwrap_err().kind(),
        std::io::ErrorKind::NotFound
    );
}

#[tokio::test]
async fn symlink_and_existing_target_are_preserved() {
    let dir = TestDir::new();
    let path = dir.entry(SOCKET_NAME);
    let target = dir.entry("data");
    let contents = b"target data\0\xff\n";
    fs::write(&target, contents).unwrap();
    symlink(&target, &path).unwrap();
    let link_identity = entry_identity(&path);
    let target_identity = entry_identity(&target);

    assert!(get_unix_listener(&path).await.is_err());

    assert_eq!(fs::read_link(&path).unwrap(), target);
    assert_eq!(entry_identity(&path), link_identity);
    assert_eq!(entry_identity(&target), target_identity);
    assert_eq!(fs::read(&target).unwrap(), contents);
}
