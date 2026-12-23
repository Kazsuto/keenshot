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
        let (tag, data) = header(file, area.clone())?.ok_or(INVALID)?;
        area.start = data.end;
        visit(&tag, data)?;
    }
    Ok(())
}

// Only interrupted private recordings may stop at an incomplete box.
fn header(file: &File, area: Range<u64>) -> Result<Option<(Tag, Range<u64>)>, String> {
    let remaining = area.end.saturating_sub(area.start);
    if remaining < 8 {
        return Ok(None);
    }
    let raw = bytes::<8>(file, area.clone())?;
    let size = u32::from_be_bytes(raw[..4].try_into().map_err(text)?);
    let (size, len) = match size {
        1 if remaining < 16 => return Ok(None),
        1 => (
            u64::from_be_bytes(bytes(file, area.start + 8..area.end)?),
            16,
        ),
        _ => (u64::from(size), 8),
    };
    if size < len || size > remaining {
        return Ok(None);
    }
    Ok(Some((
        raw[4..].try_into().map_err(text)?,
        area.start + len..area.start + size,
    )))
}

// The fragmented sink writes a movie header followed by moof/mdat pairs.
// Never publish a dangling sample table or trust a partial final index.
pub(super) fn recorded_prefix(file: &File) -> Result<u64, String> {
    let end = file.metadata().map_err(text)?.len();
    let mut at = 24;
    let mut movie = false;
    let mut pending = false;
    let mut complete = None;
    while let Some((tag, data)) = header(file, at..end)? {
        match &tag {
            b"uuid" | b"pdin" if !movie => {}
            b"moov" if !movie => movie = true,
            b"moof" if movie && !pending => pending = true,
            b"mdat" if pending && !data.is_empty() => {
                complete = Some(data.end);
                pending = false;
            }
            b"mfra" if !pending => break,
            _ => return Err(INVALID.into()),
        }
        at = data.end;
    }
    complete.ok_or_else(|| "no complete recording fragment".into())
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

// Media Foundation can stop at a fragment whose track header straddles
// a 64 KiB read boundary, and leave out all that follows. Only repack our
// own takes, finalized or cut after a whole fragment by a recovery.
// Leave sample bytes and timestamps intact. The optional trailing index
// points at the old offsets, so let the reader index the new fragments.
// Reads `input` up to `end`.
pub(super) fn align_take(input: &File, end: u64, part: &Path) -> Result<Option<File>, String> {
    let mut at = 0;
    let mut shift = 0;
    let mut output = None;
    let mut previous = None;
    while at < end {
        let (tag, area) = header(input, at..end)?.ok_or(INVALID)?;
        if &tag == b"mfra" {
            break;
        }
        let limit = area.end;
        let offset = at + shift;
        let remaining = 65536 - offset % 65536;
        if &tag == b"moof" && remaining < limit - at {
            let (start, size) = previous.ok_or(INVALID)?;
            if output.is_none() {
                let mut file = storage::create(part)?;
                copy_bytes(input, &mut file, 0..at)?;
                output = Some(file);
            }
            let file = output.as_mut().ok_or(INVALID)?;
            let length = u32::try_from(size + remaining).map_err(text)?;
            file.seek(SeekFrom::Start(start)).map_err(text)?;
            file.write_all(&length.to_be_bytes()).map_err(text)?;
            file.seek(SeekFrom::Start(offset)).map_err(text)?;
            file.write_all(&vec![0; remaining as usize]).map_err(text)?;
            shift += remaining;
        }
        previous = (&tag == b"mdat" && area.start == at + 8).then_some((at + shift, limit - at));
        if let Some(file) = &mut output {
            copy_bytes(input, file, at..limit)?;
            if &tag == b"moof" {
                let (kind, samples) = header(input, limit..end)?.ok_or(INVALID)?;
                if &kind != b"mdat" {
                    return Err(INVALID.into());
                }
                boxes(input, area, |kind, data| {
                    if kind == b"traf" {
                        let field = child(input, data, b"tfhd", &[b"trun"])?;
                        if bytes::<4>(input, field.clone())? != [0, 0, 0, 1] {
                            return Err(INVALID.into());
                        }
                        let pos = field.start + 8;
                        let base = u64::from_be_bytes(bytes(input, pos..field.end)?);
                        if base != samples.start {
                            return Err(INVALID.into());
                        }
                        let adjusted = base.checked_add(shift).ok_or(INVALID)?;
                        file.seek(SeekFrom::Start(pos + shift)).map_err(text)?;
                        file.write_all(&adjusted.to_be_bytes()).map_err(text)?;
                    }
                    Ok(())
                })?;
                file.seek(SeekFrom::Start(limit + shift)).map_err(text)?;
            }
        }
        at = limit;
    }
    if let Some(file) = &output {
        file.sync_all().map_err(text)?;
        inspect(file)?;
    }
    Ok(output)
}

fn copy_bytes(mut input: &File, out: &mut File, area: Range<u64>) -> Result<(), String> {
    let n = area.end - area.start;
    input.seek(SeekFrom::Start(area.start)).map_err(text)?;
    if std::io::copy(&mut input.take(n), out).map_err(text)? != n {
        return Err(INVALID.into());
    }
    Ok(())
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
    #[ignore = "requires a local 30 fps recording with a split fragment header"]
    fn split_fragment_preserves_all_frames_and_both_tracks() {
        let input = File::open(std::env::var_os("KEENSHOT_VIDEO_REFERENCE").unwrap()).unwrap();
        let dir = scratch("split-header");
        let path = dir.join(SOURCE);
        let part = dir.join("aligned.part");
        let file = align_take(&input, input.metadata().unwrap().len(), &part)
            .unwrap()
            .unwrap();
        storage::replace_take(file, &part, &path).unwrap();
        assert_eq!(inspect(&File::open(&path).unwrap()).unwrap().1, 2);
        let mut frames = media::Frames::open(&path, None).unwrap();
        for i in 0..900 {
            let (time, _) = frames.next_bgra(0).unwrap().expect("missing source frame");
            assert!((time - media::boundary(i, 30)).abs() < 1000);
        }
        assert!(frames.next_bgra(0).unwrap().is_none());
        drop(frames);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_recovered_prefix_is_repacked_and_keeps_every_picture() {
        let dir = scratch("prefix");
        let path = dir.join(SOURCE);
        let size = (320, 180);
        let mut writer = media::Writer::recording(&path, size, size, 30, &[1]).unwrap();
        for n in 0..90 {
            let at = media::boundary(n, 30);
            writer.video(&vec![40; 320 * 180 * 4], at).unwrap();
            writer.audio(0, &[0; 1600], at).unwrap();
        }
        writer.finish().unwrap();
        // What a killed take leaves: whole fragments and no index.
        let end = recorded_prefix(&File::open(&path).unwrap()).unwrap();
        let mut data = fs::read(&path).unwrap();
        data.truncate(end as usize);
        let split = |data: &[u8]| {
            fs::write(&path, data).unwrap();
            let file = File::open(&path).unwrap();
            let (mut at, mut found) = (0, Vec::new());
            while at < data.len() as u64 {
                let (tag, area) = header(&file, at..data.len() as u64).unwrap().unwrap();
                found.push((tag, at as usize, area.end as usize));
                at = area.end;
            }
            found
        };
        // The last fragment starts 71 bytes before a boundary.
        let parts = split(&data);
        let [.., (_, media, _), (_, at, moof_end), _] = parts[..] else {
            panic!("one fragment")
        };
        let room = (65536 - 71 - at as i64).rem_euclid(65536) as usize;
        for tag in at..moof_end {
            if data[tag..].starts_with(b"tfhd") {
                let base = tag + 12..tag + 20;
                let moved = u64::from_be_bytes(data[base.clone()].try_into().unwrap());
                data[base].copy_from_slice(&(moved + room as u64).to_be_bytes());
            }
        }
        data[media..media + 4].copy_from_slice(&((at - media + room) as u32).to_be_bytes());
        data.splice(at..at, vec![0; room]);
        split(&data);

        // Read in place: what the stop left after the last whole fragment stays out.
        let end = data.len() as u64;
        data.extend(b"cut");
        fs::write(&path, &data).unwrap();
        let part = dir.join("aligned.part");
        let input = File::open(&path).unwrap();
        let file = align_take(&input, end, &part)
            .unwrap()
            .expect("left as it was");
        drop(input);
        storage::replace_take(file, &part, &path).unwrap();
        for (tag, at, end) in split(&fs::read(&path).unwrap()) {
            assert!(&tag != b"moof" || at / 65536 == (end - 1) / 65536);
        }
        let mut frames = media::Frames::open(&path, None).unwrap();
        for n in 0..90 {
            let (time, _) = frames.next_bgra(0).unwrap().expect("missing picture");
            assert!((time - media::boundary(n, 30)).abs() < 1000);
        }
        assert!(frames.next_bgra(0).unwrap().is_none());
        drop(frames);
        fs::remove_dir_all(dir).unwrap();
    }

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

    #[test]
    fn interrupted_movie_keeps_only_complete_pairs() {
        let dir = scratch("pairs");
        let movie = dir.join(SOURCE);
        let mut bytes = vec![0; 24];
        bytes.extend(b"\0\0\0\x08moov\0\0\0\x08moof\0\0\0\x09mdatA");
        let next = b"\0\0\0\x08moof\0\0\0\x01mdat\0\0\0\0\0\0\0\x12BC";
        for n in 0..next.len() {
            fs::write(&movie, [&bytes[..], &next[..n]].concat()).unwrap();
            assert_eq!(recorded_prefix(&File::open(&movie).unwrap()).unwrap(), 49);
        }
        fs::write(&movie, [&bytes[..], &[0; 16]].concat()).unwrap();
        assert_eq!(recorded_prefix(&File::open(&movie).unwrap()).unwrap(), 49);
        fs::write(&movie, &bytes[..48]).unwrap();
        assert!(recorded_prefix(&File::open(&movie).unwrap()).is_err());
        fs::remove_dir_all(dir).unwrap();
    }
}
