//! The drawings laid over the film during a take. They live in a window of their own, out of every capture: the take
//! keeps each one as a dated object, and the film composes it once. This module says what the tools are doing; the
//! windows are behind `devices`.
use super::*;
use crate::video_project::drawings;
use studio::{Board, Drawn, Order, Pen, Tool};

struct Layer {
    /// Of this take alone: a window that opens too late belongs to none.
    id: u64,
    board: Board,
    folder: PathBuf,
    /// The page that draws, once it is up.
    page: Option<String>,
    opening: bool,
    shown: Vec<String>,
    changed: bool,
    /// Every drawing the take dated so far, and how many places it will have used once it showed `shown`.
    dated: Vec<String>,
    count: usize,
    /// Those the page can bring back.
    past: Vec<String>,
}

static LAYER: Mutex<Option<Layer>> = Mutex::new(None);
static NEXT: AtomicU64 = AtomicU64::new(1);

fn layer() -> std::sync::MutexGuard<'static, Option<Layer>> {
    LAYER.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A take starts to film into `folder`. Started again, it keeps the tools and none of the drawings.
pub(super) fn begin(folder: PathBuf, film: (u32, u32)) {
    let mut slot = layer();
    let next = slot.take().unwrap_or_else(|| Layer {
        id: NEXT.fetch_add(1, SeqCst),
        board: Board::default(),
        folder: PathBuf::new(),
        page: None,
        opening: false,
        shown: Vec::new(),
        changed: false,
        dated: Vec::new(),
        count: 0,
        past: Vec::new(),
    });
    *slot = Some(Layer {
        board: Board {
            film,
            full: false,
            held: Default::default(),
            round: next.board.round + 1,
            ..next.board
        },
        folder,
        shown: Vec::new(),
        changed: false,
        dated: Vec::new(),
        count: 0,
        past: Vec::new(),
        ..next
    });
}

/// The take is over: nothing keeps the pointer or the keyboard, whatever became of the page.
pub(super) fn end(app: &AppHandle) {
    let was = layer().take();
    if was.is_some_and(|layer| layer.page.is_some() || layer.opening) {
        devices::reach(app, false);
        // The montage comes next. It opens in front only if KeenShot still is.
        hush(app);
    }
}

/// The drawings cannot have the keyboard any more: the application gets it back if they had it. The bar, used from the
/// keyboard, and any other window of KeenShot keep it. A click on the bar gives it back itself (`Release`).
fn hush(app: &AppHandle) {
    let had = devices::typing();
    devices::keyboard(app, false);
    if had {
        devices::release(app);
    }
}

/// The window of the drawings closed by itself: what it showed ends, and the tools open another one.
pub(super) fn lost(app: &AppHandle, window: &str) {
    {
        let mut slot = layer();
        let page = |layer: &&mut Layer| layer.page.as_deref() == Some(window);
        let Some(layer) = slot.as_mut().filter(page) else {
            return;
        };
        layer.page = None;
        layer.shown.clear();
        layer.changed = true;
        (layer.board.open, layer.board.active) = (false, false);
        layer.board.held = Default::default();
    }
    devices::release(app);
    act(app, Action::Drawn);
}

pub(super) fn state() -> Board {
    layer()
        .as_ref()
        .map(|l| l.board.clone())
        .unwrap_or_default()
}

/// What the take must show from now on, when it changed.
pub(super) fn changed() -> Option<Vec<String>> {
    let mut slot = layer();
    let layer = slot.as_mut()?;
    std::mem::take(&mut layer.changed).then(|| layer.shown.clone())
}

/// The take has dated all these.
pub(super) fn taken(dated: impl Iterator<Item = String>) {
    if let Some(layer) = layer().as_mut() {
        layer.dated = dated.collect();
        if !layer.changed {
            layer.count = layer.dated.len();
        }
        layer.board.full = layer.count >= drawings::MAX;
    }
}

/// The pointer draws, or goes through to the application, which gets the keyboard back too.
fn aim(app: &AppHandle, on: bool) {
    let page = {
        let mut slot = layer();
        let Some(layer) = slot.as_mut() else { return };
        layer.board.active = on;
        layer.board.open |= on;
        layer.page.is_some()
    };
    if page {
        devices::reach(app, on);
        if !on {
            hush(app);
        }
    }
}

/// Something suspended the take: whoever deals with it has the pointer.
pub(super) fn calm(app: &AppHandle) {
    if state().active {
        aim(app, false);
    }
}

/// Shows the tools or hides them, or changes what the pointer does. The drawings on screen stay.
pub(super) fn toggle(
    app: &AppHandle,
    order: Action,
    request: &Request,
    target: Option<&devices::Target>,
) {
    let board = state();
    match order {
        Action::Tools => {
            if let Some(layer) = layer().as_mut() {
                layer.board.open = !board.open;
            }
            if board.open {
                return aim(app, false);
            }
        }
        _ => aim(app, !board.active),
    }
    show(app, request, target);
}

/// Opens the window of the drawings with the tools, away from the capture loop.
fn show(app: &AppHandle, request: &Request, target: Option<&devices::Target>) {
    let id = {
        let mut slot = layer();
        let Some(layer) = slot.as_mut() else { return };
        if !layer.board.open || layer.page.is_some() || layer.opening {
            return;
        }
        layer.opening = true;
        layer.id
    };
    let (app, request, target) = (app.clone(), *request, target.cloned());
    thread::spawn(move || {
        let opened = devices::board(&app, &request, target.as_ref());
        let active = {
            let mut slot = layer();
            match slot.as_mut().filter(|layer| layer.id == id) {
                Some(layer) => {
                    layer.opening = false;
                    layer.page = opened.as_ref().ok().cloned();
                    if opened.is_err() {
                        // The next try starts from nothing.
                        (layer.board.open, layer.board.active) = (false, false);
                    }
                    layer.board.active
                }
                None => {
                    drop(slot);
                    return devices::unboard(&app);
                }
            }
        };
        match opened {
            Ok(_) => devices::reach(&app, active),
            Err(error) => {
                eprintln!("drawings: {error}");
                devices::tell(
                    &app,
                    if error.contains(EXPOSED) {
                        "projectDrawExposed"
                    } else {
                        "projectDrawFailed"
                    },
                );
            }
        }
        act(&app, Action::Drawn);
    });
}

/// The orders of the bar that the take itself has nothing to do with.
pub(super) fn order(app: &AppHandle, control: Control) -> Result<(), String> {
    match control {
        Control::Pen(pen) => {
            if !pen.valid() {
                return Err("invalid pen".into());
            }
            if let Some(layer) = layer().as_mut() {
                layer.board.pen = pen;
            }
            aim(app, true);
        }
        Control::Order(order) => {
            let page = {
                let mut slot = layer();
                let layer = slot.as_mut().ok_or("no drawing")?;
                if order == Order::Paste {
                    layer.board.pen = Pen {
                        tool: Tool::Select,
                        ..layer.board.pen.clone()
                    };
                }
                layer.page.clone().ok_or("no drawing")?
            };
            if order == Order::Paste {
                aim(app, true);
            }
            app.emit_to(page.as_str(), "draw:order", order)
                .map_err(crate::text)?;
        }
        Control::Release => {
            devices::release(app);
            return Ok(());
        }
        _ => return Err("unknown order".into()),
    }
    act(app, Action::Drawn);
    Ok(())
}

/// Only the page over the film of this take: another window, or the page of an earlier one, changes nothing.
fn mine(window: &WebviewWindow, layer: &mut Option<Layer>) -> Result<(), String> {
    layer
        .as_ref()
        .filter(|layer| layer.page.as_deref() == Some(window.label()))
        .map(|_| ())
        .ok_or_else(|| "no drawing".into())
}

pub fn draw(window: WebviewWindow, change: Drawn) -> Result<(), String> {
    let app = window.app_handle();
    let mut slot = layer();
    mine(&window, &mut slot)?;
    let layer = slot.as_mut().ok_or("no drawing")?;
    match change {
        Drawn::Show {
            round,
            shown,
            past,
            state,
        } => {
            if round != layer.board.round {
                return Err("expired drawing".into());
            }
            if shown.len() > drawings::MAX || !shown.iter().all(|name| drawings::named(name)) {
                return Err("invalid drawing".into());
            }
            // Each new one takes a place, even one that only moved. Refused, the change is undone on screen too.
            let new = shown.iter().filter(|name| !layer.shown.contains(name));
            let count = layer.count + new.count();
            if count > drawings::MAX {
                drop(slot);
                devices::tell(app, "projectDrawFull");
                return Err(drawings::FULL.into());
            }
            layer.count = count;
            layer.past = past;
            layer.changed |= layer.shown != shown;
            layer.shown = shown;
            layer.board.held = state;
            drop(slot);
            act(app, Action::Drawn);
        }
        Drawn::Keyboard(on) => {
            let on = on && layer.board.active;
            drop(slot);
            if on {
                devices::keyboard(app, true);
            } else {
                // Another window of KeenShot, clicked to end the text, keeps it.
                hush(app);
            }
        }
    }
    Ok(())
}

/// Keeps a drawing of the take, and returns its name.
pub fn keep(window: &WebviewWindow, record: &[u8]) -> Result<String, String> {
    let (folder, film) = {
        let mut slot = layer();
        mine(window, &mut slot)?;
        let layer = slot.as_ref().ok_or("no drawing")?;
        (layer.folder.clone(), layer.board.film)
    };
    // Read when the file makes room: another one can have been kept meanwhile.
    let used = || {
        let slot = layer();
        let layer = slot.as_ref().filter(|layer| layer.folder == folder);
        let layer = layer.ok_or("no drawing")?;
        let used = [&layer.dated, &layer.shown, &layer.past];
        Ok(used.into_iter().flatten().cloned().collect())
    };
    let kept = drawings::keep(&folder, record, film, used).inspect_err(|error| {
        eprintln!("drawing: {error}");
        let full = error == drawings::FULL;
        let message = if full {
            "projectDrawFull"
        } else {
            "projectDrawLost"
        };
        devices::tell(window.app_handle(), message);
    })?;
    if let Some(layer) = layer().as_mut() {
        // Needed from now on, before the page shows it.
        layer.past.push(kept.clone());
    }
    Ok(kept)
}

pub fn film(window: &WebviewWindow) -> Result<(u32, u32), String> {
    let mut slot = layer();
    mine(window, &mut slot)?;
    Ok(slot.as_ref().ok_or("no drawing")?.board.film)
}

pub fn clipboard(window: &WebviewWindow) -> Result<image::RgbaImage, String> {
    devices::clipboard()?.ok_or_else(|| {
        devices::tell(window.app_handle(), "noImage");
        "no image".into()
    })
}
