//! Integrated, offline trial. The local driver supplies one short source or
//! the last three seconds of a virtual film. Only the test owns these paths.
use super::*;
use media::{ProjectTrial, TrackLevel, SECOND};
use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::time::Instant;

#[derive(Deserialize)]
struct Scenario {
    duration: i64,
    cuts: Vec<[i64; 2]>,
    masks: Vec<i64>,
    seeks: Vec<i64>,
    recorded: bool,
    system_shift_ms: i32,
    clicks: Vec<(i64, Option<i64>)>,
}

fn round_trip(folder: &Path, project: &mut Project, simulated: bool) {
    project.revision += 1;
    let read = if simulated {
        // A three-second excerpt is not a two-hour recording. Exercise the
        // real descriptor writer and parser separately from media admission.
        let path = folder.join("simulation.json");
        replace(&path, project, &serde_json::to_vec(project).unwrap()).unwrap();
        Project::read(&File::open(path).unwrap()).unwrap()
    } else {
        Slot::Saved.save(folder, project).unwrap();
        Slot::Saved.open(folder).unwrap()
    };
    assert_eq!(*project, read);
    *project = read;
}

#[test]
#[ignore = "requires a private scenario and an empty destination"]
fn edit_and_reopen() {
    let source = PathBuf::from(std::env::var_os("KEENSHOT_VIDEO_REFERENCE").unwrap());
    let root = PathBuf::from(std::env::var_os("KEENSHOT_VIDEO_OUTPUT").unwrap());
    let case: Scenario =
        serde_json::from_str(&std::env::var("KEENSHOT_VIDEO_CASE").unwrap()).unwrap();
    let simulated = case.duration != 30 * SECOND;
    fs::create_dir(&root).unwrap();
    let store = storage::Storage {
        data: &root.join("profile"),
        temp: &root.join("temp"),
    };
    fs::create_dir(store.data).unwrap();
    fs::create_dir(store.temp).unwrap();
    let start = Instant::now();
    let draft = if case.recorded {
        let (id, work) = store.receive(source.parent().unwrap()).unwrap();
        drop(work);
        store.draft(id)
    } else {
        store.draft(
            store
                .import(
                    source.parent().unwrap(),
                    source.file_name().unwrap().to_str().unwrap(),
                )
                .unwrap(),
        )
    };
    let slot = if case.recorded {
        Slot::Saved
    } else {
        Slot::Recovery
    };
    let mut project = slot.open(&draft).unwrap();
    assert_eq!(project.audio.len(), 2);
    assert!(project.cuts.is_empty());
    println!(
        "source duration {} tracks {:?} loaded {:?}",
        project.duration,
        project.audio,
        start.elapsed()
    );
    let origin = if simulated {
        project.duration = case.duration;
        case.duration - 3 * SECOND
    } else {
        // The container duration may include AAC padding or truncate a
        // fragment. Require every source slot before using the video clock.
        let media = draft.join(SOURCE);
        let mut reader = media::Frames::open(&media, None).unwrap();
        let fps = reader.fps.round() as i64;
        assert!(matches!(fps, 30 | 60));
        for i in 0..30 * fps {
            let (time, _) = reader.next_bgra(0).unwrap().unwrap();
            assert!((time - i * SECOND / fps).abs() * fps < SECOND / 2);
        }
        assert!(reader.next_bgra(0).unwrap().is_none());
        if !case.recorded {
            // Confirmed by the independent solo-tone test on the two references.
            project.audio[0].role = Role::System;
            project.audio[1].role = Role::Microphone;
        }
        project
            .audio
            .iter_mut()
            .find(|t| t.role == Role::System)
            .unwrap()
            .shift_ms = case.system_shift_ms;
        let (w, h) = project.size;
        for at in case.masks {
            project
                .masks
                .push((at..at + 1, [0., 0., w.into(), h.into()]));
        }
        0
    };
    let initial = project.clone();
    for [a, b] in case.cuts.iter().rev() {
        project.cuts.insert(0, *a..*b);
    }
    let marker = if simulated {
        case.duration - SECOND
    } else {
        21 * SECOND
    };
    let removed = if simulated { SECOND } else { 5 * SECOND };
    let check = |edit: &Timeline| {
        assert_eq!(edit.duration(), case.duration - removed);
        assert_eq!(edit.output_at(marker), Some(marker - removed));
        for &[a, b] in &case.cuts {
            assert_eq!(edit.output_at(a), None);
            assert_eq!(edit.output_at(b - 1), None);
        }
        for &t in case.seeks.iter().chain(case.seeks.iter().rev()) {
            if let Some(output) = edit.output_at(t) {
                assert_eq!(edit.source_at(output), Some(t));
            } else {
                assert!(case.cuts.iter().any(|&[a, b]| a <= t && t < b));
            }
        }
    };
    // Keep the exact container identity in both slots. Build the edit from
    // the reopened decisions on the independently verified picture clock.
    let timeline = |p: &Project| Timeline::from_cuts(case.duration, &p.cuts).unwrap();
    check(&timeline(&project));
    let first = project.cuts.remove(0);
    round_trip(&draft, &mut project, simulated);
    let restored = timeline(&project);
    assert_eq!(
        restored.duration(),
        if simulated {
            case.duration
        } else {
            27 * SECOND
        }
    );
    assert_eq!(
        restored.output_at(marker),
        Some(if simulated { marker } else { 18 * SECOND })
    );
    if !simulated {
        assert_eq!(restored.output_at(17 * SECOND), None);
    }
    project.cuts.insert(0, first);
    round_trip(&draft, &mut project, simulated);
    let edit = timeline(&project);
    check(&edit);
    if case.recorded {
        let mut track = gestures::checked(&draft, &project).unwrap().unwrap();
        track.rewind().unwrap();
        let mut clicks = case.clicks.iter();
        for line in BufReader::new(track).lines() {
            let event: gestures::Event = serde_json::from_str(&line.unwrap()).unwrap();
            if let Some((_, _, _, gestures::Motion::Click(_))) = event.1 {
                let expected = clicks.next().unwrap();
                assert_eq!((event.0, edit.output_at(event.0)), *expected);
                if let Some(output) = expected.1 {
                    assert_eq!(edit.source_at(output), Some(event.0));
                }
            }
        }
        assert!(clicks.next().is_none());
        println!("chart clicks {:?}", case.clicks);
    }
    assert_eq!(slot.open(&draft).unwrap().sha256, initial.sha256);
    let media = draft.join(SOURCE);
    let settings = ProjectTrial {
        masks: project.masks.clone(),
        silence: project.silence.clone(),
        shifts: project
            .audio
            .iter()
            .map(|t| (t.stream, t.shift_ms))
            .collect(),
        ..Default::default()
    };
    println!("edited and reopened {:?}", start.elapsed());
    for name in if simulated {
        &["mix"][..]
    } else {
        &["mix", "mic"][..]
    } {
        let levels: Vec<_> = project
            .audio
            .iter()
            .map(|t| TrackLevel {
                stream: t.stream,
                percent: if *name == "mic" && t.role != Role::Microphone {
                    0
                } else {
                    t.percent
                },
            })
            .collect();
        let start = Instant::now();
        store
            .export(
                &root,
                name,
                "mp4",
                0,
                |path| media::render_trial(&media, path, &edit, &levels, origin, &settings),
                || Ok(()),
            )
            .unwrap();
        println!("render {name} {} ms", start.elapsed().as_millis());
    }
    // The same edit with a zoom across a cut and a mask inside it.
    let (w, h) = (f64::from(project.size.0), f64::from(project.size.1));
    let zoom = |span, center, factor, enter, smooth| crate::timeline::Zoom {
        span,
        center,
        factor,
        enter,
        exit: SECOND / 2,
        smooth,
        follow: None,
        whole: false,
    };
    if simulated {
        // The only bright picture is the first one after the late cut. The
        // mask holds it alone, during a zoom that never rests: a frame of
        // difference shows in the place or in the width of the black box.
        let span = marker - 11 * SECOND / 10..marker + 9 * SECOND / 10;
        let middle = [w / 2., h / 2.];
        project
            .zooms
            .push(zoom(span, middle, 4., 6 * SECOND / 5, false));
        let hidden = [w / 2. - 30., h / 2. - 30., w / 2. + 30., h / 2. + 30.];
        project.masks.push((marker..marker + 1, hidden));
    } else {
        // Held on the lower right quarter, with one more mask in it.
        let span = 3 * SECOND..10 * SECOND;
        project.zooms.push(zoom(span, [w, h], 2., SECOND / 2, true));
        let hidden = [w * 0.6, h * 0.6, w * 0.7, h * 0.7];
        project.masks.push((8 * SECOND..9 * SECOND, hidden));
    }
    round_trip(&draft, &mut project, simulated);
    let (options, levels) = project.render_settings(None);
    let start = Instant::now();
    let out = root.join("zoom.mp4");
    if simulated {
        media::render_trial(&media, &out, &edit, &levels, origin, &options).unwrap();
    } else {
        // The application's own export.
        media::export_project(&media, &out, &edit, &levels, &options, None, || false).unwrap();
    }
    println!("render zoom {} ms", start.elapsed().as_millis());
}
