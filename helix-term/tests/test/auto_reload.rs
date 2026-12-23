use std::{
    fs::{self, FileTimes},
    time::{Duration, SystemTime},
};

use helix_core::file_watcher::{events_from_paths, FileSystemDidChange};
use helix_view::doc;

use super::helpers::{test_config, test_key_sequence, AppBuilder};

#[tokio::test(flavor = "multi_thread")]
async fn reloads_buffer_from_canonical_event_path() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().canonicalize()?.join("reload.txt");
    fs::write(&path, "before")?;
    fs::File::options()
        .write(true)
        .open(&path)?
        .set_times(FileTimes::new().set_modified(SystemTime::now() - Duration::from_secs(60)))?;

    let mut config = test_config();
    config.editor.file_watcher.enable = false;
    config.editor.auto_reload.poll.enable = false;
    let mut app = AppBuilder::new()
        .with_config(config)
        .with_file(&path, None)
        .build()?;

    fs::write(&path, "after")?;
    helix_event::dispatch(FileSystemDidChange {
        fs_events: events_from_paths([path]),
    });

    test_key_sequence(
        &mut app,
        None,
        Some(&|app| assert_eq!(doc!(app.editor).text(), "after")),
        false,
    )
    .await
}
