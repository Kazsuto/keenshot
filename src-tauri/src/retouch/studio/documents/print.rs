//! A page printed as a PDF by the engine that shows the app, which Windows keeps up to date. The page and its pictures stay
//! in memory, and its hidden window can neither call the core nor leave them.
use super::*;
use webview2_com::{Microsoft::Web::WebView2::Win32::*, PrintToPdfStreamCompletedHandler};
use windows::core::Interface;
use windows::Win32::System::Com::{IStream, STREAM_SEEK_SET};

/// In inches: A4, and what is left white around the page.
const PAPER: (f64, f64) = (8.27, 11.69);
const MARGIN: f64 = 0.6;
/// Two hundred pictures take a few seconds.
const LIMIT: Duration = Duration::from_secs(120);

struct Sheet {
    label: String,
    page: Arc<Vec<u8>>,
    pictures: Vec<Arc<Vec<u8>>>,
}

static SHEETS: Mutex<Vec<Sheet>> = Mutex::new(Vec::new());

/// What the hidden window reads: its page, then the pictures of the page.
pub fn sheet(label: &str, path: &str) -> Option<(Arc<Vec<u8>>, &'static str)> {
    let sheets = SHEETS.lock().ok()?;
    let sheet = sheets.iter().find(|sheet| sheet.label == label)?;
    let name = path.strip_prefix('/')?.strip_prefix(label)?;
    let name = name.strip_prefix('/')?;
    if name.is_empty() {
        return Some((sheet.page.clone(), "text/html"));
    }
    let named = |(index, _): &(usize, &Arc<Vec<u8>>)| guide::file(*index) == name;
    let (_, picture) = sheet.pictures.iter().enumerate().find(named)?;
    Some((picture.clone(), "image/jpeg"))
}

/// Takes the window and what it reads away, whatever happened.
struct Away<'a>(&'a AppHandle, String);

impl Drop for Away<'_> {
    fn drop(&mut self) {
        if let Some(window) = self.0.get_webview_window(&self.1) {
            crate::report("close printed page", window.destroy());
        }
        SHEETS
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .retain(|sheet| sheet.label != self.1);
    }
}

pub(super) fn pdf(
    app: &AppHandle,
    page: String,
    pictures: Vec<Vec<u8>>,
    stale: &dyn Fn() -> bool,
) -> Result<Vec<u8>, String> {
    let label = format!("guide-{}", token()?);
    SHEETS.lock().map_err(text)?.push(Sheet {
        label: label.clone(),
        page: Arc::new(page.into_bytes()),
        pictures: pictures.into_iter().map(Arc::new).collect(),
    });
    let _away = Away(app, label.clone());
    let (send, answer) = std::sync::mpsc::channel();
    surfaces::unseen(app, &label)?
        .on_page_load(move |window, load| {
            if load.event() != tauri::webview::PageLoadEvent::Finished {
                return;
            }
            let (sent, failed) = (send.clone(), send.clone());
            let asked = window.with_webview(move |webview| {
                if let Err(error) = print(&webview, sent.clone()) {
                    let _ = sent.send(Err(text(error)));
                }
            });
            if let Err(error) = asked {
                let _ = failed.send(Err(text(error)));
            }
        })
        .build()
        .map_err(text)?;
    let start = Instant::now();
    loop {
        match answer.recv_timeout(Duration::from_millis(50)) {
            Ok(printed) => return printed,
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                return Err("print failed".into())
            }
            Err(_) if stale() => return Err("cancelled".into()),
            Err(_) if start.elapsed() > LIMIT => return Err("print too long".into()),
            Err(_) => {}
        }
    }
}

type Printed = Result<Vec<u8>, String>;

fn print(
    webview: &tauri::webview::PlatformWebview,
    send: std::sync::mpsc::Sender<Printed>,
) -> windows::core::Result<()> {
    let done = PrintToPdfStreamCompletedHandler::create(Box::new(move |result, stream| {
        let printed = result.and_then(|()| stream.as_ref().map_or(Ok(Vec::new()), whole));
        let _ = send.send(printed.map_err(text).and_then(|bytes| {
            let good = bytes.starts_with(b"%PDF-");
            good.then_some(bytes).ok_or_else(|| "print failed".into())
        }));
        Ok(())
    }));
    // SAFETY: Tauri gives the live webview on the thread that owns it, and WebView2 keeps the handler until it answers.
    unsafe {
        let core = webview.controller().CoreWebView2()?;
        let environment: ICoreWebView2Environment6 = webview.environment().cast()?;
        let settings = environment.CreatePrintSettings()?;
        settings.SetPageWidth(PAPER.0)?;
        settings.SetPageHeight(PAPER.1)?;
        settings.SetMarginTop(MARGIN)?;
        settings.SetMarginBottom(MARGIN)?;
        settings.SetMarginLeft(MARGIN)?;
        settings.SetMarginRight(MARGIN)?;
        settings.SetShouldPrintHeaderAndFooter(false)?;
        core.cast::<ICoreWebView2_16>()?
            .PrintToPdfStream(&settings, &done)
    }
}

fn whole(stream: &IStream) -> windows::core::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    let mut buffer = vec![0; 1 << 16];
    // SAFETY: the stream lives through the calls, and each read stays in the buffer it is given.
    unsafe {
        stream.Seek(0, STREAM_SEEK_SET, None)?;
        loop {
            let mut read = 0;
            stream
                .Read(
                    buffer.as_mut_ptr().cast(),
                    buffer.len() as u32,
                    Some(&mut read),
                )
                .ok()?;
            if read == 0 {
                return Ok(bytes);
            }
            bytes.extend_from_slice(&buffer[..read as usize]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_printed_page_is_given_to_its_own_window_only() {
        let labels = ["guide-one", "guide-two"];
        SHEETS.lock().unwrap().extend(labels.map(|label| Sheet {
            label: label.into(),
            page: Arc::new(format!("{label} page").into_bytes()),
            pictures: vec![Arc::new(label.into())],
        }));
        let ask = |label: &str, method: &str, path: &str| {
            let request = tauri::http::Request::builder().method(method).uri(path);
            let request = request.body(Vec::new()).unwrap();
            let answer = crate::library::printed_page(label, &request);
            let policy = &answer.headers()["Content-Security-Policy"];
            assert!(policy.to_str().unwrap().starts_with("default-src 'none'"));
            assert_eq!(answer.headers()["Cache-Control"], "no-store");
            (answer.status().as_u16(), answer.into_body())
        };
        let own = |path| ask("guide-one", "GET", path);
        let answers = [own("/guide-one/"), own("/guide-one/1.jpg")];
        let refused = [
            own("/guide-two/"),
            own("/guide-two/1.jpg"),
            own("/guide-one/2.jpg"),
            own("/guide-one/../guide-two/1.jpg"),
            own("/"),
            ask("guide-one", "POST", "/guide-one/"),
            ask("retouch-1", "GET", "/guide-one/1.jpg"),
        ];
        let ours = |sheet: &Sheet| !labels.contains(&sheet.label.as_str());
        SHEETS.lock().unwrap().retain(ours);
        let gone = own("/guide-one/");
        assert_eq!(answers[0], (200, b"guide-one page".to_vec()));
        assert_eq!(answers[1], (200, b"guide-one".to_vec()));
        assert_eq!(refused, [const { (403, Vec::new()) }; 7]);
        assert_eq!(gone.0, 403);
    }
}
