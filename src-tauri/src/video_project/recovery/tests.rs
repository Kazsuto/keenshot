use super::*;
use crate::video_project::tests::{fixture, scratch};
use std::io::{self, Cursor, SeekFrom};

fn profile(root: &Path) {
    fs::create_dir(root.join("temp")).unwrap();
    fs::create_dir(root.join("profile")).unwrap();
}

#[test]
fn interrupted_save_and_export_preserve_the_last_readable_state() {
    let root = scratch("fails");
    profile(&root);
    let store = Storage {
        data: &root.join("profile"),
        temp: &root.join("temp"),
    };
    let (id, folder) = store.begin(0).unwrap();
    let mut project = fixture(&folder);
    project.cuts.clear();
    Slot::Saved.save(&folder, &project).unwrap();
    let saved = project.clone();
    project.revision += 1;
    project.cuts.push(media::SECOND..media::SECOND * 3 / 2);
    Slot::Recovery.save(&folder, &project).unwrap();
    let last = project.clone();
    let reason = text(io::Error::from(io::ErrorKind::StorageFull));
    project.revision += 1;
    for slot in [Slot::Saved, Slot::Recovery] {
        let path = folder.join(slot.name());
        let before = fs::read(&path).unwrap();
        full_after(0);
        assert_eq!(slot.save(&folder, &project).unwrap_err(), reason);
        assert_eq!(fs::read(&path).unwrap(), before);
        let lock = member(&folder, slot.name()).unwrap();
        assert!(slot.save(&folder, &project).is_err());
        assert_eq!(fs::read(&path).unwrap(), before);
        drop(lock);
    }
    assert_eq!(fs::read_dir(&folder).unwrap().count(), 3);
    assert_eq!(store.recover(id).unwrap(), Recovery::Current(last.clone()));

    let path = folder.join(SOURCE);
    let render = |dest: &Path| {
        media::render_project(
            &path,
            dest,
            &last.timeline()?,
            &retouch::project_levels(&path)?,
        )
    };
    let target = root.join("export.mp4");
    full_after(12);
    assert_eq!(
        store
            .export(&root, "export", "mp4", 0, render, || Ok(()))
            .unwrap_err(),
        reason
    );
    assert!(!target.exists());
    assert_eq!(fs::read_dir(&root).unwrap().count(), 2);
    let name = store
        .export(&root, "export", "mp4", 0, render, || Ok(()))
        .unwrap();
    assert_eq!(name, "export.mp4");
    assert!(decode(&target).unwrap() > 12);
    let exported = fs::read(&target).unwrap();
    let lock = member(&root, "export.mp4").unwrap();
    // Even while another program holds it, the file there stays, and the next one goes beside it.
    let other = |path: &Path| fs::write(path, b"other").map_err(text);
    let name = store
        .export(&root, "export", "mp4", 0, other, || Ok(()))
        .unwrap();
    assert_eq!(name, "export-2.mp4");
    assert_eq!(fs::read(&target).unwrap(), exported);
    fs::remove_file(root.join(name)).unwrap();
    drop(lock);
    assert_eq!(store.recover(id).unwrap(), Recovery::Current(last));
    assert!(!store.resume(id).unwrap().older);

    fs::write(folder.join(Slot::Recovery.name()), b"{").unwrap();
    assert!(store.resume(id).unwrap().older);
    fs::remove_file(folder.join(Slot::Recovery.name())).unwrap();
    Slot::Recovery.save(&folder, &saved).unwrap();
    assert!(store.resume(id).unwrap().older, "edited since, still told");
    fs::write(folder.join(Slot::Recovery.name()), b"{").unwrap();
    assert_eq!(store.recover(id).unwrap(), Recovery::Current(saved));
    assert_eq!(fs::read(folder.join(Slot::Recovery.name())).unwrap(), b"{");
    println!("Both slots unchanged after short writes and locks. Failed export after 12 frames left no file. Busy target intact. Saved revision reopened after torn recovery.");
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn interrupted_discard_or_missing_manual_provenance_never_offers_a_take() {
    let root = scratch("retire");
    profile(&root);
    let store = Storage {
        data: &root.join("profile"),
        temp: &root.join("temp"),
    };
    let (id, folder) = store.begin(0).unwrap();
    let project = fixture(&folder);
    // Even a perfectly readable recording without the positive manual note
    // must not be offered as a salvage candidate.
    assert!(store.recover(id).is_err());
    store
        .note_manual_take(id, &[(2, Role::Microphone), (3, Role::System)])
        .unwrap();
    Slot::Saved.save(&folder, &project).unwrap();
    let (other, neighbor) = store.begin(0).unwrap();
    fs::copy(folder.join(SOURCE), neighbor.join(SOURCE)).unwrap();
    Slot::Recovery.save(&neighbor, &project).unwrap();

    // What a stop inside `replace` and an alignment leaves, holding the edits and the recording.
    for name in ["project.4321.part", "recovery.7.part", ALIGNED] {
        fs::write(folder.join(name), b"private").unwrap();
    }
    let lock = member(&folder, Slot::Saved.name()).unwrap();
    assert!(store.abandon(id).is_err());
    assert!(!store.sweep());
    assert!(folder.join(DISCARD).exists());
    drop(lock);
    assert!(Slot::Saved.open(&folder).is_err());
    assert!(store.recover(id).is_err());
    assert!(store.save_as(id, &root, "revived", |_| panic!()).is_err());
    assert!(!root.join("revived").exists());
    // The next launch finishes, except for a file the app did not name.
    let unknown = folder.join("project.old.part");
    fs::write(&unknown, b"keep").unwrap();
    assert!(!store.sweep());
    assert_eq!(fs::read_dir(&folder).unwrap().count(), 2);
    assert_eq!(fs::read(&unknown).unwrap(), b"keep");
    fs::remove_file(unknown).unwrap();
    assert!(store.sweep());
    assert!(!folder.exists());
    assert!(store.recover(id).is_err());
    assert_eq!(store.recover(other).unwrap(), Recovery::Current(project));
    println!("No recovery without manual note, during blocked discard or after retry. Neighbor reopened.");
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn interrupted_copy_uses_64_bit_read_and_write_positions() {
    // Simulate a window into a large file without allocating its prefix.
    const BASE: u64 = (1 << 32) - 8;
    struct Window(Cursor<[u8; 32]>);
    impl Seek for Window {
        fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
            let at = match pos {
                SeekFrom::Start(n) => {
                    SeekFrom::Start(n.checked_sub(BASE).ok_or(io::ErrorKind::InvalidInput)?)
                }
                other => other,
            };
            self.0.seek(at).map(|p| p + BASE)
        }
    }
    impl Read for Window {
        fn read(&mut self, data: &mut [u8]) -> io::Result<usize> {
            self.0.read(data)
        }
    }
    impl Write for Window {
        fn write(&mut self, data: &[u8]) -> io::Result<usize> {
            self.0.write(data)
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let mut input = Window(Cursor::new([42; 32]));
    let mut output = Window(Cursor::new([0; 32]));
    for range in [BASE..BASE + 12, BASE + 12..BASE + 24] {
        copy_range(&mut input, &mut output, range).unwrap();
    }
    assert_eq!(input.stream_position().unwrap(), 4_294_967_312);
    assert_eq!(output.stream_position().unwrap(), 4_294_967_312);
    assert_eq!(&output.0.get_ref()[..24], &[42; 24]);
    assert_eq!(&output.0.get_ref()[24..], &[0; 8]);
    assert!(copy_range(&mut input, &mut output, BASE + 24..BASE + 33).is_err());
    println!("Read and write at 4294967312, 32 bytes per window, short copy rejected.");
}
