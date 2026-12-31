use super::*;

#[test]
fn each_format_round_trips_a_mixed_selection() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path();
    let paths = [dir.join("资料.v2"), dir.join("notes.txt")];
    fs::create_dir_all(paths[0].join("空目录")).unwrap();
    fs::write(paths[0].join("nested.bin"), [0, 1, 255]).unwrap();
    fs::write(paths[0].join(".hidden"), []).unwrap();
    fs::write(&paths[1], "hello").unwrap();

    for format in Format::ALL {
        let base = format!("项目-{}", format.extension());
        compress(&paths, &base, format).unwrap();
        let archive = dir.join(format!("{base}.{}", format.extension()));
        extract(&archive, Destination::Folder).unwrap();
        let out = dir.join(base);
        assert!(out.join("资料.v2/空目录").is_dir());
        assert_eq!(
            fs::read(out.join("资料.v2/nested.bin")).unwrap(),
            [0, 1, 255]
        );
        assert_eq!(fs::read(out.join("资料.v2/.hidden")).unwrap(), b"");
        assert_eq!(fs::read(out.join("notes.txt")).unwrap(), b"hello");
        assert!(archive.is_file());
        assert_eq!(fs::read(&paths[1]).unwrap(), b"hello");
    }
}

#[test]
fn numbered_names_keep_compound_extensions_and_never_merge() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path();
    let paths = [dir.join("part.one"), dir.join("a.txt")];
    fs::create_dir(&paths[0]).unwrap();
    fs::write(paths[0].join("old"), b"data").unwrap();
    fs::write(&paths[1], "original").unwrap();
    fs::write(dir.join("test.tar.gz"), "existing").unwrap();
    compress(&paths, "test", Format::TarGz).unwrap();
    assert_eq!(fs::read(dir.join("test.tar.gz")).unwrap(), b"existing");
    let archive = dir.join("test (1).tar.gz");
    fs::write(&paths[1], "new").unwrap();
    fs::write(paths[0].join("old"), b"changed").unwrap();
    extract(&archive, Destination::Here).unwrap();
    assert_eq!(fs::read(&paths[1]).unwrap(), b"new");
    assert_eq!(fs::read(dir.join("a (1).txt")).unwrap(), b"original");
    assert_eq!(fs::read(paths[0].join("old")).unwrap(), b"changed");
    assert_eq!(fs::read(dir.join("part.one (1)/old")).unwrap(), b"data");

    let tgz = dir.join("Backup.V2.TGZ");
    fs::rename(archive, &tgz).unwrap();
    fs::create_dir(dir.join("Backup.V2")).unwrap();
    extract(&tgz, Destination::Folder).unwrap();
    assert!(dir.join("Backup.V2 (1)/part.one/old").is_file());
}

#[test]
fn unsafe_or_colliding_entries_discard_the_whole_staged_tree() {
    for name in [
        "../escaped",
        "dir/../../escaped",
        "..\\escaped",
        "/absolute",
        "C:/escaped",
        "./ok",
        "link",
    ] {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("bad.ZIP");
        let mut zip = ZipWriter::new(File::create_new(&path).unwrap());
        let options = SimpleFileOptions::default();
        zip.start_file("ok", options).unwrap();
        zip.write_all(b"first").unwrap();
        if name == "link" {
            zip.add_symlink("link", "../escaped", options).unwrap();
        } else {
            zip.start_file(name, options).unwrap();
            zip.write_all(b"bad").unwrap();
        }
        zip.finish().unwrap();
        assert!(extract(&path, Destination::Here).is_err(), "{name}");
        assert_eq!(fs::read_dir(root.path()).unwrap().count(), 1);
    }
}

#[test]
fn broken_gzip_trailer_does_not_publish_tar_contents() {
    let root = tempfile::tempdir().unwrap();
    let file = root.path().join("item");
    fs::write(&file, b"hello").unwrap();
    compress(&[file], "bad", Format::TarGz).unwrap();
    let path = root.path().join("bad.tar.gz");
    let mut bytes = fs::read(&path).unwrap();
    bytes.pop();
    fs::write(&path, bytes).unwrap();
    assert!(extract(&path, Destination::Folder).is_err());
    assert_eq!(fs::read_dir(root.path()).unwrap().count(), 2);
}

#[cfg(unix)]
#[test]
fn compression_does_not_follow_links_or_publish_partial_output() {
    let root = tempfile::tempdir().unwrap();
    let folder = root.path().join("folder");
    fs::create_dir(&folder).unwrap();
    std::os::unix::fs::symlink(root.path(), folder.join("loop")).unwrap();
    assert!(compress(&[folder], "bad", Format::Zip).is_err());
    assert_eq!(fs::read_dir(root.path()).unwrap().count(), 1);
}

#[test]
fn invalid_archive_names_and_unsupported_formats() {
    assert!(supported(Path::new("log.Tar.GZ")));
    assert!(supported(Path::new("photo.ZIP")));
    for name in ["photo.zip.txt", ".zip", "..zip", "...tar", "note"] {
        assert!(!supported(Path::new(name)));
    }
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("item");
    fs::write(&path, b"x").unwrap();
    assert!(compress(&[path], "../bad", Format::Zip).is_err());
}

#[test]
fn tar_links_and_oversized_entries_are_rejected_before_writing() {
    for kind in [
        tar::EntryType::Link,
        tar::EntryType::Symlink,
        tar::EntryType::Regular,
    ] {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("bad.tar");
        let mut header = tar::Header::new_gnu();
        header.set_path("item").unwrap();
        header.set_entry_type(kind);
        header.set_size(if kind.is_file() {
            65 * 1024 * 1024 * 1024
        } else {
            0
        });
        if !kind.is_file() {
            header.set_link_name("../outside").unwrap();
        }
        header.set_cksum();
        fs::write(&path, header.as_bytes()).unwrap();
        let error = extract(&path, Destination::Here).unwrap_err();
        if kind.is_file() {
            assert!(error.to_string().contains("64 GiB"));
        }
        assert_eq!(fs::read_dir(root.path()).unwrap().count(), 1);
    }
}

#[test]
fn compression_requires_a_nonempty_selection_from_one_folder() {
    let root = tempfile::tempdir().unwrap();
    let first = root.path().join("first");
    let second = root.path().join("other/second");
    fs::create_dir(root.path().join("other")).unwrap();
    fs::write(&first, "one").unwrap();
    fs::write(&second, "two").unwrap();
    assert_eq!(
        compression_folder(std::slice::from_ref(&first)),
        Some(root.path())
    );
    let mixed = [first, second];
    for paths in [&[][..], &mixed] {
        assert!(compression_folder(paths).is_none());
        assert_eq!(
            compress(paths, "invalid", Format::Zip).unwrap_err().kind(),
            io::ErrorKind::InvalidInput
        );
    }
    assert!(!root.path().join("invalid.zip").exists());
}
