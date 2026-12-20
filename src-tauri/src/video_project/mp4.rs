//! Narrow admission profile for the final and fragmented MP4s written by
//! the prototype. Walk only fixed-depth structures before invoking a reader.
//! Skip payloads by checked 64-bit offsets. Never allocate from a box length.

use super::*;
use std::io::SeekFrom;

const INVALID: &str = "unsupported or external video data";
type Tag = [u8; 4];

fn bytes<const N: usize>(mut file: &File, area: Range<u64>) -> Result<[u8; N], String> {
    if area.end.saturating_sub(area.start) < N as u64 {
        return Err(INVALID.into());
    }
    file.seek(SeekFrom::Start(area.start)).map_err(text)?;
    let mut buffer = [0; N];
    file.read_exact(&mut buffer).map_err(text)?;
    Ok(buffer)
}

fn boxes(
    file: &File,
    mut area: Range<u64>,
    mut visit: impl FnMut(&Tag, Range<u64>) -> Result<(), String>,
) -> Result<(), String> {
    while !area.is_empty() {
        let header = bytes::<8>(file, area.clone())?;
        let size = u32::from_be_bytes(header[..4].try_into().map_err(text)?);
        let (size, header_len) = if size == 1 {
            (
                u64::from_be_bytes(bytes(file, area.start + 8..area.end)?),
                16,
            )
        } else {
            (u64::from(size), 8)
        };
        if size < header_len || size > area.end - area.start {
            return Err(INVALID.into());
        }
        let end = area.start + size;
        visit(
            header[4..].try_into().map_err(text)?,
            area.start + header_len..end,
        )?;
        area.start = end;
    }
    Ok(())
}

fn child(
    file: &File,
    area: Range<u64>,
    wanted: &Tag,
    others: &[&Tag],
) -> Result<Range<u64>, String> {
    let mut found = None;
    boxes(file, area, |tag, data| {
        if tag == wanted && found.is_none() {
            found = Some(data);
        } else if !others.contains(&tag) {
            return Err(INVALID.into());
        }
        Ok(())
    })?;
    found.ok_or_else(|| INVALID.into())
}

fn fragment(file: &File, area: Range<u64>) -> Result<(), String> {
    let mut tracks = 0;
    boxes(file, area, |tag, data| {
        match tag {
            b"mfhd" => {}
            b"traf" if tracks < MAX_AUDIO + 1 => {
                tracks += 1;
                child(file, data, b"tfhd", &[b"trun"])?;
            }
            _ => return Err(INVALID.into()),
        }
        Ok(())
    })
}

enum Entry {
    Video((u32, u32)),
    Audio { es_id_offset: u64 },
}

fn track(file: &File, area: Range<u64>) -> Result<Entry, String> {
    let mdia = child(file, area, b"mdia", &[b"tkhd"])?;
    let minf = child(file, mdia, b"minf", &[b"mdhd", b"hdlr"])?;
    let dinf = child(file, minf.clone(), b"dinf", &[b"vmhd", b"smhd", b"stbl"])?;
    // Exactly one same-file URL entry with no location or following bytes.
    if dinf.end - dinf.start != 28
        || &bytes::<28>(file, dinf)? != b"\0\0\0\x1cdref\0\0\0\0\0\0\0\x01\0\0\0\x0curl \0\0\0\x01"
    {
        return Err(INVALID.into());
    }
    let table = child(file, minf, b"stbl", &[b"vmhd", b"smhd", b"dinf"])?;
    let desc = child(
        file,
        table,
        b"stsd",
        &[
            b"stts", b"ctts", b"stsc", b"stsz", b"stco", b"co64", b"stss",
        ],
    )?;
    if u64::from_be_bytes(bytes(file, desc.clone())?) != 1 {
        return Err(INVALID.into());
    }
    let mut entry = None;
    boxes(file, desc.start + 8..desc.end, |tag, data| {
        // Single sample entry, reference index 1 into the checked table.
        if entry.is_some() || u64::from_be_bytes(bytes(file, data.clone())?) != 1 {
            return Err(INVALID.into());
        }
        match tag {
            b"avc1" => {
                let [a, b, c, d] = bytes(file, data.start + 24..data.end)?;
                let size = (
                    u16::from_be_bytes([a, b]) as u32,
                    u16::from_be_bytes([c, d]) as u32,
                );
                if !valid_size(size) {
                    return Err(INVALID.into());
                }
                child(file, data.start + 78..data.end, b"avcC", &[])?;
                entry = Some(Entry::Video(size));
            }
            b"mp4a" => {
                let esds = child(file, data.start + 28..data.end, b"esds", &[])?;
                // Writer's four-byte ES descriptor length, no URL or dependency flags.
                let es = bytes::<12>(file, esds.clone())?;
                if es[..8] != [0, 0, 0, 0, 3, 128, 128, 128]
                    || es[8] > 127
                    || u64::from(es[8]) + 9 != esds.end - esds.start
                    || es[11] != 0
                {
                    return Err(INVALID.into());
                }
                entry = Some(Entry::Audio {
                    es_id_offset: esds.start + 9,
                });
            }
            _ => return Err(INVALID.into()),
        }
        Ok(())
    })?;
    entry.ok_or_else(|| INVALID.into())
}

pub(super) fn check(file: &File, project: &Project) -> Result<(), String> {
    if inspect(file)? != (project.size, project.audio.len()) {
        return Err(INVALID.into());
    }
    Ok(())
}

pub(super) fn inspect(file: &File) -> Result<((u32, u32), usize), String> {
    inspect_tracks(file, |_, _| Ok(()))
}

// Only for the newly encoded, exclusively held draft, before its first
// sync and digest. The sink leaves each ES_ID at zero. Fill it with the
// MP4 track id so that the reader can identify even two silent tracks.
pub(super) fn finish_audio(mut file: &File, ids: &[u32]) -> Result<(u32, u32), String> {
    let mut fields = Vec::new();
    let (size, count) = inspect_tracks(file, |area, offset| {
        let header = child(file, area, b"tkhd", &[b"mdia"])?;
        let track = match bytes::<1>(file, header.clone())? {
            [0] => header.start + 12,
            [1] => header.start + 20,
            _ => return Err(INVALID.into()),
        };
        let id = u32::from_be_bytes(bytes(file, track..header.end)?);
        if !(1..=65535).contains(&id)
            || !ids.contains(&id)
            || fields.iter().any(|&(_, other)| id == other)
        {
            return Err("unrecognized recorded track".into());
        }
        fields.push((offset, id));
        Ok(())
    })?;
    if count != ids.len() {
        return Err("incomplete recorded tracks".into());
    }
    for (offset, id) in fields {
        file.seek(SeekFrom::Start(offset)).map_err(text)?;
        file.write_all(&u16::try_from(id).map_err(text)?.to_be_bytes())
            .map_err(text)?;
    }
    Ok(size)
}

fn inspect_tracks(
    file: &File,
    mut audio: impl FnMut(Range<u64>, u64) -> Result<(), String>,
) -> Result<((u32, u32), usize), String> {
    let size = file.metadata().map_err(text)?.len();
    if &bytes::<12>(file, 0..size)? != b"\0\0\0\x18ftypmp42" {
        return Err(INVALID.into());
    }
    let mut tracks = 0;
    let mut dimensions = None;
    let mut media = false;
    let mut movie = false;
    boxes(file, 24..size, |tag, area| {
        if tag != b"mdat" && area.end - area.start > 64 << 20 {
            return Err(INVALID.into());
        }
        match tag {
            b"mdat" => media |= !area.is_empty(),
            b"uuid"
                if area.end - area.start == 31
                    && bytes::<16>(file, area.clone())?
                        == [
                            92, 167, 8, 251, 50, 142, 66, 5, 168, 97, 101, 14, 202, 10, 149, 150,
                        ] => {}
            b"pdin" => {}
            b"moof" => fragment(file, area)?,
            b"mfra" => {
                child(file, area, b"mfro", &[b"tfra"])?;
            }
            b"moov" if !movie => {
                movie = true;
                boxes(file, area, |tag, data| {
                    match tag {
                        b"mvhd" => {}
                        b"mvex" => boxes(file, data, |tag, _| {
                            if tag == b"trex" {
                                Ok(())
                            } else {
                                Err(INVALID.into())
                            }
                        })?,
                        b"udta" => {
                            let meta = child(file, data, b"meta", &[b"Xtra"])?;
                            let list = child(file, meta.start + 4..meta.end, b"ilst", &[b"hdlr"])?;
                            if !list.is_empty() {
                                return Err(INVALID.into());
                            }
                        }
                        b"trak" if tracks < MAX_AUDIO + 1 => {
                            tracks += 1;
                            match track(file, data.clone())? {
                                Entry::Audio { es_id_offset } => audio(data, es_id_offset)?,
                                Entry::Video(size) => {
                                    if dimensions.replace(size).is_some() {
                                        return Err(INVALID.into());
                                    }
                                }
                            }
                        }
                        _ => return Err(INVALID.into()),
                    }
                    Ok(())
                })?;
            }
            _ => return Err(INVALID.into()),
        }
        Ok(())
    })?;
    if !media || tracks == 0 {
        return Err(INVALID.into());
    }
    Ok((dimensions.ok_or(INVALID)?, tracks - 1))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::video_project::tests::{fixture, scratch};

    #[test]
    fn recording_ids_only_fill_the_two_audio_descriptors() {
        let dir = scratch("track-ids");
        fixture(&dir);
        let path = dir.join(SOURCE);
        let mut expected = fs::read(&path).unwrap();
        let file = File::options().read(true).write(true).open(&path).unwrap();
        for ids in [&[2, 2][..], &[2], &[1, 2]] {
            assert!(finish_audio(&file, ids).is_err());
            assert_eq!(fs::read(&path).unwrap(), expected);
        }
        finish_audio(&file, &[3, 2]).unwrap();
        drop(file);
        let fields: Vec<_> = expected
            .windows(4)
            .enumerate()
            .filter_map(|(i, tag)| (tag == b"esds").then_some(i + 14))
            .collect();
        assert_eq!(fields.len(), 2);
        expected[fields[0]] = 2;
        expected[fields[1]] = 3;
        assert_eq!(fs::read(&path).unwrap(), expected);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn reject_external_references_and_broken_boundaries_before_probing() {
        let dir = scratch("atoms");
        let project = fixture(&dir);
        let path = dir.join(SOURCE);
        let original = fs::read(&path).unwrap();
        check(&File::open(&path).unwrap(), &project).unwrap();
        for (tag, offset, value) in [
            (b"url ", 7, 0),
            (b"url ", 2, b'n'),
            (b"avc1", 11, 2),
            (b"mp4a", 11, 0),
            (b"esds", 15, 64),
            (b"dref", 11, 2),
            (b"trak", 0, b'x'),
            (b"avc1", 28, 255),
        ] {
            let mut changed = original.clone();
            let pos = changed.windows(4).position(|k| k == tag).unwrap();
            assert_ne!(changed[pos + offset], value);
            changed[pos + offset] = value;
            fs::write(&path, changed).unwrap();
            assert!(
                check(&File::open(&path).unwrap(), &project).is_err(),
                "{tag:?}"
            );
        }
        fs::write(&path, &original[..original.len() - 1]).unwrap();
        assert!(check(&File::open(&path).unwrap(), &project).is_err());
        let mut malformed = original;
        malformed.extend_from_slice(b"\0\0\0\x10moof\0\0\0\x08dref");
        fs::write(&path, malformed).unwrap();
        assert!(check(&File::open(&path).unwrap(), &project).is_err());
        fs::remove_dir_all(dir).unwrap();
    }
}
