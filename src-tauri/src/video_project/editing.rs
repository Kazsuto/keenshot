use super::*;
use crate::timeline::{fitted, Follow, Segment};
use std::collections::VecDeque;
use std::sync::Arc;
use suggestions::Moment;

#[derive(Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub enum Change {
    Split(i64),
    Remove(Range<i64>),
    Restore {
        index: usize,
        left: bool,
        ticks: i64,
    },
    Level {
        stream: u32,
        percent: u16,
    },
    Shift {
        stream: u32,
        ms: i32,
    },
    /// Makes the voice of a track cleaner, or leaves it as it was recorded.
    Clean {
        stream: u32,
        clean: Option<Clean>,
    },
    // Spans use the edited clock. An index replaces that item, none adds one.
    Zoom {
        index: Option<usize>,
        span: Range<i64>,
        center: [f64; 2],
        factor: f64,
        enter: i64,
        exit: i64,
        smooth: bool,
        #[serde(default)]
        follow: Option<Follow>,
        #[serde(default)]
        whole: bool,
    },
    ZoomFactor(f64),
    RemoveZoom(usize),
    AcceptZooms,
    /// One suggestion, or all of them.
    RefuseZoom(Option<usize>),
    /// Forgets what was settled.
    SuggestAgain,
    Mask {
        index: Option<usize>,
        span: Range<i64>,
        rect: [f64; 4],
    },
    RemoveMask(usize),
    Silence {
        index: Option<usize>,
        span: Range<i64>,
    },
    RemoveSilence(usize),
    Speed {
        index: Option<usize>,
        span: Range<i64>,
        percent: u16,
        muted: bool,
        #[serde(default)]
        enter: i64,
        #[serde(default)]
        exit: i64,
    },
    RemoveSpeed(usize),
    /// What a search has just found, in the source.
    Waits(Vec<Range<i64>>),
    /// Speeds up all of those suggested.
    AcceptWaits,
    /// One of them, or all.
    RefuseWait(Option<usize>),
    /// The same for the silences, which leave the film.
    Pauses(Vec<Range<i64>>),
    AcceptPauses(Option<usize>),
    RefusePause(Option<usize>),
    RemoveMark(usize),
    /// `picture` is a record the page has just added.
    Drawing {
        index: Option<usize>,
        span: Range<i64>,
        picture: String,
        #[serde(default)]
        enter: i64,
        #[serde(default)]
        exit: i64,
    },
    RemoveDrawing(usize),
    /// Takes the whole row out of the film, or puts it back.
    HideDrawings(bool),
    /// `clip` starts with `at`, on the clock of the film. Its sound is a record just added, or one of another clip.
    Sound {
        index: Option<usize>,
        at: i64,
        clip: sounds::Clip,
    },
    RemoveSound(usize),
    /// Lowers the music.
    Dip {
        index: Option<usize>,
        span: Range<i64>,
        percent: u16,
    },
    RemoveDip(usize),
    /// The whole of it, for the whole film.
    Reframe(reframe::Reframe),
    /// What surrounds the whole film, or nothing. Its picture is a record just added, or the one it has.
    Backdrop(Option<backdrop::Backdrop>),
    /// Only in a film that has one to draw.
    Pointer(pointer::Look),
    /// The look of a profile, in one edit: `backdrop` as above, and `pointer` when the film has one to draw. Without
    /// `movie` or `gif`, those of the film stay.
    Profile {
        id: String,
        backdrop: Option<backdrop::Backdrop>,
        pointer: Option<pointer::Look>,
        #[serde(default)]
        movie: Option<delivery::Movie>,
        #[serde(default)]
        gif: Option<delivery::Gif>,
    },
    /// How the film is exported.
    Movie(delivery::Movie),
    Gif(delivery::Gif),
    /// The whole of it, or none any more.
    Guide(Option<guide::Guide>),
    Undo,
    Redo,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EditView {
    duration: i64,
    /// Each part of the source, then where it shows.
    parts: Vec<(Range<i64>, Range<i64>)>,
    audio: Vec<Track>,
    cuts: Vec<(i64, Range<i64>)>,
    splits: Vec<i64>,
    // Where each item shows, or nowhere once its passage is all cut.
    zooms: Vec<(Option<Range<i64>>, Zoom)>,
    /// Whether they can follow the pointer: its journal is there.
    follows: bool,
    /// With the first moment each one answers, on the same clock.
    suggestions: Vec<(Range<i64>, Zoom, i64)>,
    /// Whether `SuggestAgain` would bring any back.
    settled: bool,
    masks: Vec<(Option<Range<i64>>, [f64; 4])>,
    silence: Vec<Option<Range<i64>>>,
    speeds: Vec<(Option<Range<i64>>, Speed)>,
    /// Where each wait shows, the speed it could have, and how much shorter that makes the film.
    waits: Vec<(Range<i64>, Speed, i64)>,
    /// Where each silence shows.
    pauses: Vec<Range<i64>>,
    marks: Vec<Option<i64>>,
    drawings: Vec<(Option<Range<i64>>, drawings::Drawing)>,
    drawings_hidden: bool,
    /// Where each one plays, and how much of the source its start was moved by, when that moment is cut.
    sounds: Vec<(Option<Range<i64>>, sounds::Clip, i64)>,
    dips: Vec<(Option<Range<i64>>, sounds::Dip)>,
    reframe: reframe::Reframe,
    backdrop: Option<backdrop::Backdrop>,
    /// The part of the source the two keep: left, top, right and bottom.
    kept: [f64; 4],
    /// The size they give the film.
    film: (u32, u32),
    profile: Option<String>,
    pointer: Option<pointer::Look>,
    /// What can be a step of the guide, in the order of the film.
    clicks: Vec<guide::Click>,
    guide: Option<guide::GuideView>,
    undo: bool,
    redo: bool,
}

#[derive(Clone, Default)]
struct State {
    cuts: Vec<Range<i64>>,
    audio: Vec<Track>,
    // Split marks are selection aids and do not alter the rendered movie.
    splits: Vec<i64>,
    zooms: Vec<Zoom>,
    masks: Vec<(Range<i64>, [f64; 4])>,
    silence: Vec<Range<i64>>,
    speeds: Vec<Speed>,
    marks: Vec<i64>,
    settled: Vec<i64>,
    waits: Vec<Range<i64>>,
    pauses: Vec<Range<i64>>,
    drawings: Vec<drawings::Drawing>,
    drawings_hidden: bool,
    sounds: Vec<sounds::Clip>,
    dips: Vec<sounds::Dip>,
    reframe: reframe::Reframe,
    backdrop: Option<backdrop::Backdrop>,
    profile: Option<String>,
    movie: Option<delivery::Movie>,
    gif: Option<delivery::Gif>,
    pointer: Option<pointer::Pointer>,
    guide: Option<guide::Guide>,
}

/// The source span for a span on the edited clock. A side the user did not
/// move keeps its own source time, even inside a removed passage.
fn placed(
    timeline: &Timeline,
    span: &Range<i64>,
    old: Option<&Range<i64>>,
) -> Result<Range<i64>, String> {
    let mut source = timeline.covered(span).ok_or("invalid selection")?;
    if let Some((old, shown)) = old.and_then(|old| Some((old, timeline.shown(old)?))) {
        if shown.start == span.start {
            source.start = old.start;
        }
        if shown.end == span.end {
            source.end = old.end;
        }
    }
    Ok(source)
}

fn put<T>(items: &mut Vec<T>, index: Option<usize>, item: T) -> Result<(), String> {
    match index {
        Some(index) => *items.get_mut(index).ok_or("unknown item")? = item,
        None => items.push(item),
    }
    Ok(())
}

fn take<T>(items: &mut Vec<T>, index: usize) -> Result<(), String> {
    if index >= items.len() {
        return Err("unknown item".into());
    }
    items.remove(index);
    Ok(())
}

#[derive(Clone)]
pub struct Editor {
    state: Arc<State>,
    undo: VecDeque<Arc<State>>,
    redo: Vec<Arc<State>>,
    moments: Arc<[Moment]>,
}

impl Editor {
    pub fn new(project: &Project) -> Self {
        Self {
            state: Arc::new(State {
                cuts: project.cuts.clone(),
                audio: project.audio.clone(),
                zooms: project.zooms.clone(),
                masks: project.masks.clone(),
                silence: project.silence.clone(),
                speeds: project.speeds.clone(),
                marks: project.marks.clone(),
                settled: project.settled.clone(),
                waits: project.waits.clone(),
                pauses: project.pauses.clone(),
                drawings: project.drawings.clone(),
                drawings_hidden: project.drawings_hidden,
                sounds: project.sounds.clone(),
                dips: project.dips.clone(),
                reframe: project.reframe.clone(),
                backdrop: project.backdrop.clone(),
                profile: project.profile.clone(),
                movie: project.movie,
                gif: project.gif,
                pointer: project.pointer.clone(),
                guide: project.guide.clone(),
                ..Default::default()
            }),
            undo: VecDeque::new(),
            redo: Vec::new(),
            moments: Arc::default(),
        }
    }

    /// Suggests zooms and steps over these moments.
    pub fn over(mut self, moments: Vec<Moment>) -> Self {
        self.moments = moments.into();
        self
    }

    pub fn moments(&self) -> &[Moment] {
        &self.moments
    }

    /// The records an undo or a redo can bring back, and those of now.
    pub fn records(&self) -> impl Iterator<Item = &str> {
        let past = self.undo.iter().chain(&self.redo).chain([&self.state]);
        past.flat_map(|state| {
            let pictures = state.drawings.iter().map(|d| d.picture.as_str());
            let backdrop = state.backdrop.as_ref();
            pictures
                .chain(state.sounds.iter().map(|clip| clip.sound.as_str()))
                .chain(backdrop.and_then(|b| b.picture.as_deref()))
        })
    }

    pub fn view(&self, project: &Project) -> Result<EditView, String> {
        let timeline = project.timeline()?;
        // Never send a rounded position through the JS bridge.
        if project.duration.max(timeline.duration()) > (1_i64 << 53) - 1 {
            return Err("unsupported time precision".into());
        }
        let propose = |settled| suggestions::propose(&self.moments, project, &timeline, settled);
        let settled = |at: &i64| project.settled.binary_search(at).is_ok();
        let [x, y, w, h] = project.kept();
        Ok(EditView {
            duration: timeline.duration(),
            parts: timeline
                .segments()
                .iter()
                .flat_map(Segment::steps)
                .collect(),
            audio: project.audio.clone(),
            cuts: project
                .cuts
                .iter()
                .map(|cut| (timeline.reached(cut.start), cut.clone()))
                .collect(),
            splits: self
                .state
                .splits
                .iter()
                .filter_map(|&t| timeline.output_at(t))
                .collect(),
            zooms: project
                .zooms
                .iter()
                .map(|zoom| (timeline.shown(&zoom.span), zoom.clone()))
                .collect(),
            follows: project.gestures.is_some(),
            suggestions: propose(&project.settled)
                .into_iter()
                .map(|s| (s.shown, s.zoom, s.at))
                .collect(),
            settled: propose(&[]).iter().any(|s| s.moments.iter().any(settled)),
            masks: project
                .masks
                .iter()
                .map(|(span, rect)| (timeline.shown(span), *rect))
                .collect(),
            silence: project.silence.iter().map(|s| timeline.shown(s)).collect(),
            speeds: project
                .speeds
                .iter()
                .map(|speed| (timeline.shown(&speed.span), speed.clone()))
                .collect(),
            waits: waits::propose(project, &timeline)
                .into_iter()
                .map(|s| (s.shown, s.speed, s.saved))
                .collect(),
            pauses: waits::silences(project, &timeline)
                .iter()
                .filter_map(|pause| timeline.shown(pause))
                .collect(),
            marks: project
                .marks
                .iter()
                .map(|&at| timeline.output_at(at))
                .collect(),
            drawings: project
                .drawings
                .iter()
                .map(|d| (timeline.shown(&d.span), d.clone()))
                .collect(),
            drawings_hidden: project.drawings_hidden,
            sounds: project
                .sounds
                .iter()
                .map(|clip| {
                    let join = timeline.source_at(timeline.reached(clip.at));
                    let moved = join.filter(|_| timeline.output_at(clip.at).is_none());
                    let moved = moved.map_or(0, |join| join - clip.at);
                    (clip.shown(&timeline), clip.clone(), moved)
                })
                .collect(),
            dips: project
                .dips
                .iter()
                .map(|dip| (timeline.shown(&dip.span), dip.clone()))
                .collect(),
            reframe: project.reframe.clone(),
            backdrop: project.backdrop.clone(),
            kept: [x, y, x + w, y + h],
            film: project.film(),
            profile: project.profile.clone(),
            pointer: project.pointer.as_ref().map(|pointer| pointer.look.clone()),
            clicks: guide::clicks(project, &self.moments, &timeline),
            guide: guide::view(project, &self.moments, &timeline),
            undo: !self.undo.is_empty(),
            redo: !self.redo.is_empty(),
        })
    }

    /// Changes now, and all that an undo or a redo can bring back.
    fn each(&mut self, change: impl Fn(&mut State)) {
        let past = self.undo.iter_mut().chain(&mut self.redo);
        past.chain([&mut self.state])
            .for_each(|state| change(Arc::make_mut(state)));
    }

    // Work on a snapshot. Publish its history only after the recovery write succeeds.
    pub fn apply(&mut self, current: &Project, change: Change) -> Result<Project, String> {
        let timeline = current.timeline()?;
        let mut next = (*self.state).clone();
        match change {
            Change::Undo => {
                self.redo.push(self.state.clone());
                self.state = self.undo.pop_back().ok_or("no undo")?;
            }
            Change::Redo => {
                self.undo.push_back(self.state.clone());
                self.state = self.redo.pop().ok_or("no redo")?;
            }
            // Not a step: going back through the edits keeps what was chosen for the file.
            Change::Movie(movie) => self.each(|state| state.movie = Some(movie)),
            Change::Gif(gif) => self.each(|state| state.gif = Some(gif)),
            _ => {
                match change {
                    Change::Split(at) => {
                        let time = timeline.source_at(at).ok_or("outside movie")?;
                        if at == 0
                            || timeline.segments().iter().any(|s| s.output.start == at)
                            || next.splits.len() >= MAX_EDITS
                        {
                            return Err("invalid split".into());
                        }
                        let i = next
                            .splits
                            .binary_search(&time)
                            .err()
                            .ok_or("already split")?;
                        next.splits.insert(i, time);
                    }
                    Change::Remove(span) => {
                        if span.is_empty() || span.start < 0 || span.end > timeline.duration() {
                            return Err("invalid selection".into());
                        }
                        let mut cuts = Vec::<Range<i64>>::new();
                        for s in timeline.segments() {
                            let a = s.source_of(span.start.max(s.output.start));
                            let b = s.source_of(span.end.min(s.output.end));
                            if a >= b {
                                continue;
                            }
                            // One cut, whatever the speeds it goes through.
                            match cuts.last_mut().filter(|cut| cut.end == a) {
                                Some(cut) => cut.end = b,
                                None => cuts.push(a..b),
                            }
                        }
                        if cuts.is_empty() {
                            return Err("invalid selection".into());
                        }
                        next.cuts.extend(cuts);
                        next.cuts.sort_by_key(|s| s.start);
                    }
                    Change::Restore { index, left, ticks } => {
                        let cut = next.cuts.get_mut(index).ok_or("unknown cut")?;
                        if ticks <= 0 || ticks > cut.end - cut.start {
                            return Err("invalid restoration".into());
                        }
                        if left {
                            cut.start += ticks;
                        } else {
                            cut.end -= ticks;
                        }
                        if cut.is_empty() {
                            next.cuts.remove(index);
                        }
                    }
                    Change::Level { stream, percent } => {
                        let track = next.audio.iter_mut().find(|t| t.stream == stream);
                        let track = track.ok_or("missing track")?;
                        // The search left it out: someone can speak where it found a wait.
                        if track.percent == 0 && percent > 0 {
                            next.waits.clear();
                            next.pauses.clear();
                        }
                        track.percent = percent;
                    }
                    Change::Shift { stream, ms } => {
                        // Both follow the picture: a sound moved under them would let out what they take away.
                        let muted = current.speeds.iter().any(|speed| speed.muted);
                        if muted || !current.silence.is_empty() || !current.cuts.is_empty() {
                            return Err("review protected sound before shifting".into());
                        }
                        next.audio
                            .iter_mut()
                            .find(|t| t.stream == stream)
                            .ok_or("missing track")?
                            .shift_ms = ms;
                        next.waits.clear();
                        next.pauses.clear();
                    }
                    Change::Clean { stream, clean } => {
                        let track = next.audio.iter_mut().find(|t| t.stream == stream);
                        track.ok_or("missing track")?.clean = clean;
                    }
                    Change::Zoom {
                        index,
                        span,
                        center,
                        factor,
                        enter,
                        exit,
                        smooth,
                        follow,
                        whole,
                    } => {
                        let old = index.and_then(|i| next.zooms.get(i)).map(|z| &z.span);
                        let span = placed(&timeline, &span, old)?;
                        let (enter, exit) = fitted(&span, enter, exit);
                        let zoom = Zoom {
                            span,
                            center,
                            factor,
                            enter,
                            exit,
                            smooth,
                            follow,
                            whole,
                        };
                        let span = zoom.span.clone();
                        put(&mut next.zooms, index, zoom)?;
                        // Over a suggestion, it answers all that one does.
                        let made = suggestions::propose(
                            &self.moments,
                            current,
                            &timeline,
                            &current.settled,
                        );
                        let answered = made.iter().find(|s| s.zoom.span == span);
                        suggestions::settle(&self.moments, &mut next.settled, |at| {
                            span.contains(&at) || answered.is_some_and(|s| s.moments.contains(&at))
                        });
                        next.zooms.sort_by_key(|z| z.span.start);
                    }
                    Change::ZoomFactor(factor) => {
                        next.zooms.iter_mut().for_each(|z| z.factor = factor);
                    }
                    Change::RemoveZoom(index) => take(&mut next.zooms, index)?,
                    Change::AcceptZooms | Change::RefuseZoom(_) => {
                        let mut made = suggestions::propose(
                            &self.moments,
                            current,
                            &timeline,
                            &current.settled,
                        );
                        if let Change::RefuseZoom(Some(index)) = change {
                            made = made.into_iter().skip(index).take(1).collect();
                        }
                        if made.is_empty() {
                            return Err("no suggestion".into());
                        }
                        suggestions::settle(&self.moments, &mut next.settled, |at| {
                            made.iter().any(|s| s.moments.contains(&at))
                        });
                        if matches!(change, Change::AcceptZooms) {
                            next.zooms.extend(made.into_iter().map(|s| s.zoom));
                            next.zooms.sort_by_key(|z| z.span.start);
                        }
                    }
                    Change::SuggestAgain => next.settled.clear(),
                    Change::Mask { index, span, rect } => {
                        let old = index.and_then(|i| next.masks.get(i)).map(|(s, _)| s);
                        let mask = (placed(&timeline, &span, old)?, rect);
                        put(&mut next.masks, index, mask)?;
                    }
                    Change::RemoveMask(index) => take(&mut next.masks, index)?,
                    Change::Silence { index, span } => {
                        let old = index.and_then(|i| next.silence.get(i));
                        let span = placed(&timeline, &span, old)?;
                        put(&mut next.silence, index, span)?;
                    }
                    Change::RemoveSilence(index) => take(&mut next.silence, index)?,
                    Change::Speed {
                        index,
                        span,
                        percent,
                        muted,
                        enter,
                        exit,
                    } => {
                        let old = index.and_then(|i| next.speeds.get(i)).map(|s| &s.span);
                        let span = placed(&timeline, &span, old)?;
                        let (enter, exit) = fitted(&span, enter, exit);
                        let speed = Speed {
                            span,
                            percent,
                            muted,
                            enter,
                            exit,
                        };
                        put(&mut next.speeds, index, speed)?;
                        next.speeds.sort_by_key(|speed| speed.span.start);
                    }
                    Change::RemoveSpeed(index) => take(&mut next.speeds, index)?,
                    Change::Waits(found) => next.waits = found,
                    Change::AcceptWaits | Change::RefuseWait(_) => {
                        let mut made = waits::propose(current, &timeline);
                        if let Change::RefuseWait(Some(index)) = change {
                            made = made.into_iter().skip(index).take(1).collect();
                        }
                        if made.is_empty() {
                            return Err("no suggestion".into());
                        }
                        if matches!(change, Change::AcceptWaits) {
                            next.speeds.extend(made.into_iter().map(|s| s.speed));
                            next.speeds.sort_by_key(|speed| speed.span.start);
                        } else {
                            next.waits = waits::refuse(&next.waits, &made);
                        }
                    }
                    Change::Pauses(found) => next.pauses = found,
                    Change::AcceptPauses(index) | Change::RefusePause(index) => {
                        let mut made = waits::silences(current, &timeline);
                        if let Some(index) = index {
                            made = made.into_iter().skip(index).take(1).collect();
                        }
                        if made.is_empty() {
                            return Err("no suggestion".into());
                        }
                        if matches!(change, Change::AcceptPauses(_)) {
                            next.cuts.extend(made);
                            next.cuts.sort_by_key(|cut| cut.start);
                        } else {
                            next.pauses = waits::leave(&next.pauses, made);
                        }
                    }
                    Change::RemoveMark(index) => take(&mut next.marks, index)?,
                    Change::Drawing {
                        index,
                        span,
                        picture,
                        enter,
                        exit,
                    } => {
                        let old = index.and_then(|i| next.drawings.get(i)).map(|d| &d.span);
                        let span = placed(&timeline, &span, old)?;
                        let (enter, exit) = fitted(&span, enter, exit);
                        put(
                            &mut next.drawings,
                            index,
                            drawings::Drawing {
                                span,
                                picture,
                                enter,
                                exit,
                            },
                        )?;
                    }
                    Change::RemoveDrawing(index) => take(&mut next.drawings, index)?,
                    Change::HideDrawings(hidden) => next.drawings_hidden = hidden,
                    Change::Sound {
                        index,
                        at,
                        mut clip,
                    } => {
                        let old = index.and_then(|i| next.sounds.get(i)).map(|old| old.at);
                        // One that was not moved keeps its own moment, even inside a removed passage.
                        clip.at = match old.filter(|old| timeline.reached(*old) == at) {
                            Some(old) => old,
                            None => timeline.source_at(at).ok_or("outside movie")?,
                        };
                        let whole = 0..clip.length.max(0);
                        (clip.enter, clip.exit) = fitted(&whole, clip.enter, clip.exit);
                        put(&mut next.sounds, index, clip)?;
                    }
                    Change::RemoveSound(index) => take(&mut next.sounds, index)?,
                    Change::Dip {
                        index,
                        span,
                        percent,
                    } => {
                        let old = index.and_then(|i| next.dips.get(i)).map(|dip| &dip.span);
                        let span = placed(&timeline, &span, old)?;
                        put(&mut next.dips, index, sounds::Dip { span, percent })?;
                    }
                    Change::RemoveDip(index) => take(&mut next.dips, index)?,
                    Change::Guide(guide) => next.guide = guide,
                    Change::Reframe(reframe) => next.reframe = reframe,
                    Change::Backdrop(backdrop) => next.backdrop = backdrop,
                    Change::Pointer(look) => {
                        next.pointer.as_mut().ok_or("no pointer to draw")?.look = look;
                    }
                    Change::Profile {
                        id,
                        backdrop,
                        pointer,
                        movie,
                        gif,
                    } => {
                        if let Some(look) = pointer {
                            next.pointer.as_mut().ok_or("no pointer to draw")?.look = look;
                        }
                        next.backdrop = backdrop;
                        next.profile = Some(id);
                        next.movie = movie.or(next.movie);
                        next.gif = gif.or(next.gif);
                    }
                    Change::Undo | Change::Redo | Change::Movie(_) | Change::Gif(_) => {
                        return Err("invalid change".into())
                    }
                }
                self.redo.clear();
                self.undo.push_back(self.state.clone());
                if self.undo.len() > 64 {
                    self.undo.pop_front();
                }
                self.state = Arc::new(next);
            }
        }
        let mut p = current.clone();
        p.audio.clone_from(&self.state.audio);
        p.cuts.clone_from(&self.state.cuts);
        p.zooms.clone_from(&self.state.zooms);
        p.masks.clone_from(&self.state.masks);
        p.silence.clone_from(&self.state.silence);
        p.speeds.clone_from(&self.state.speeds);
        p.marks.clone_from(&self.state.marks);
        p.settled.clone_from(&self.state.settled);
        p.waits.clone_from(&self.state.waits);
        p.pauses.clone_from(&self.state.pauses);
        p.drawings.clone_from(&self.state.drawings);
        p.drawings_hidden = self.state.drawings_hidden;
        p.sounds.clone_from(&self.state.sounds);
        p.dips.clone_from(&self.state.dips);
        p.reframe.clone_from(&self.state.reframe);
        p.backdrop.clone_from(&self.state.backdrop);
        p.profile.clone_from(&self.state.profile);
        (p.movie, p.gif) = (self.state.movie, self.state.gif);
        p.pointer.clone_from(&self.state.pointer);
        p.guide.clone_from(&self.state.guide);
        p.revision = current
            .revision
            .checked_add(1)
            .ok_or("revision exhausted")?;
        p.timeline()?;
        Ok(p)
    }

    /// Each part that stays needs a picture of its own: a video can hold one for a long time, and a cut never shows
    /// again what comes before it. Of all the silences accepted at once, those that would leave a part without any
    /// stay in the film; anything else is refused whole.
    pub fn spare(
        &mut self,
        current: &Project,
        next: &mut Project,
        all: bool,
        mut shows: impl FnMut(Range<i64>) -> Result<bool, String>,
    ) -> Result<(), String> {
        let refused = "no frame in a kept interval";
        let end = next.duration..next.duration;
        let made = |cut: &Range<i64>| all && *cut != end && !current.cuts.contains(cut);
        let mut kept = Vec::<Range<i64>>::new();
        'cuts: for cut in next.cuts.iter().chain([&end]) {
            while !shows(kept.last().map_or(0, |last| last.end)..cut.start)? {
                if made(cut) {
                    continue 'cuts;
                }
                kept.pop().filter(made).ok_or(refused)?;
            }
            kept.push(cut.clone());
        }
        kept.pop();
        if all && kept == current.cuts {
            return Err(refused.into());
        }
        Arc::make_mut(&mut self.state).cuts.clone_from(&kept);
        next.cuts = kept;
        Ok(())
    }

    // The source is still locked by WorkingCopy. Do not hash a long video on every drag.
    pub fn checkpoint(
        copy: &WorkingCopy,
        store: &storage::Storage<'_>,
        id: u128,
        current: &Project,
        next: &Project,
    ) -> Result<(), String> {
        let folder = store.draft(id);
        let _dir = admission::directory(&folder)?;
        if copy.source != folder.join(SOURCE)
            || !matches!(store.recovery_state(id)?, recovery::Recovery::Current(ref p) if p == current)
        {
            return Err("stale draft".into());
        }
        replace(
            &folder.join(Slot::Recovery.name()),
            next,
            &serde_json::to_vec(next).map_err(text)?,
        )
    }
}
