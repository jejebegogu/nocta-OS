//! Eingebettete Browser-Komponente (WebBrowser, „Shell.Explorer.2“): Programme zeigen damit Webseiten in ihrem eigenen Fenster,
//! Office zum Beispiel die Anmeldung.
//!
//! Quellen: Microsoft-Dokumentation „WebBrowser Control“ (`IWebBrowser2`, `DWebBrowserEvents2`, `IDocHostUIHandler`,
//! `ICustomDoc`), „OLE Controls“ (`IOleObject`, `IOleInPlaceObject`, `IOleInPlaceSite`, `IOleControl`,
//! `IConnectionPointContainer`); Reihenfolge der Methoden, Kennungen und Nummern der Ereignisse aus den Windows-Metadaten
//! von Microsoft.
//!
//! Die Seite selbst lädt und zeichnet Chromium ohne eigenes Fenster (D-184, `webbrowser/cdp.rs`), das Fenster dafür liegt in
//! `user32/webview.rs`. Chromium meldet sich aus einem Lesefaden; die Meldungen warten in einer Schlange, bis der Thread des
//! Programms sie abholt, denn nur dort darf Nocta dessen Schnittstellen rufen. Was fehlt, steht in KI-PE-091.

mod cdp;
mod document;
mod events;

use super::dispatch::dual;
use super::gfx::com::*;
use super::oleaut32::{self, given, put_plain, Given, Plain};
use super::user32::webview;
use super::{comrest, heap, ole32};
use crate::wow;
use cdp::{Browser, Event};
use events::Arg;
use serde_json::Value;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

const CLSID_BROWSER: Iid = guid(0x8856_f961, 0x340a, 0x11d0, 0xa96b_00c0_4fd7_05a2);
const CLSID_BROWSER_V1: Iid = guid(0xeab2_2ac3, 0x30c1, 0x11cf, 0xa7eb_0000_c05b_ae0b);
/// Klassen mit ihren Namen, wie sie auch in der Registry stehen
pub const CLASSES: [(Iid, &str); 2] = [(CLSID_BROWSER, "Shell.Explorer.2"), (CLSID_BROWSER_V1, "Shell.Explorer.1")];

const fn ole(a: u32) -> Iid {
    guid(a, 0, 0, 0xc000_0000_0000_0046)
}
const IBROWSER: Iid = guid(0xeab2_2ac1, 0x30c1, 0x11cf, 0xa7eb_0000_c05b_ae0b);
const IBROWSER_APP: Iid = ole(0x2_df05);
const IBROWSER2: Iid = guid(0xd30c_1661, 0xcdaf, 0x11d0, 0x8a3e_00c0_4fc9_e26e);
const IOLE_OBJECT: Iid = ole(0x112);
const IOLE_WINDOW: Iid = ole(0x114);
const IIN_PLACE_OBJECT: Iid = ole(0x113);
const IIN_PLACE_ACTIVE: Iid = ole(0x117);
const IIN_PLACE_SITE: Iid = ole(0x119);
const IOLE_CONTROL: Iid = guid(0xb196_b288, 0xbab4, 0x101a, 0xb69c_00aa_0034_1d07);
const IPERSIST: Iid = ole(0x10c);
const IPERSIST_INIT: Iid = guid(0x7fd5_2380, 0x4e07, 0x101b, 0xae2d_0800_2b2e_c713);
const IPOINTS: Iid = guid(0xb196_b284, 0xbab4, 0x101a, 0xb69c_00aa_0034_1d07);
const ICOMMANDS: Iid = guid(0xb722_bccb, 0x4e68, 0x101b, 0xa2bc_00aa_0040_4770);
const ISERVICES: Iid = guid(0x6d51_40c1, 0x7436, 0x11ce, 0x8034_00aa_0060_09fa);
const IVIEW: Iid = ole(0x10d);
const IVIEW2: Iid = ole(0x127);
const IUI_HANDLER: Iid = guid(0xbd3f_23c0, 0xd43e, 0x11cf, 0x893b_00aa_00bd_ce1a);

const OLECMDERR_E_NOTSUPPORTED: HResult = 0x8004_0100_u32 as i32;
const OLE_E_NOTRUNNING: HResult = 0x8004_0005_u32 as i32;
const DV_E_DVASPECT: HResult = 0x8004_006B_u32 as i32;
/// READYSTATE
const UNINITIALIZED: i32 = 0;
const LOADING: i32 = 1;
const INTERACTIVE: i32 = 3;
const COMPLETE: i32 = 4;

// ---- Zustand -----------------------------------------------------------------------------------------------

/// Schalter von IWebBrowser2, die Nocta nur merkt
#[derive(Clone, Copy)]
enum Flag {
    Visible,
    StatusBar,
    ToolBar,
    MenuBar,
    FullScreen,
    Offline,
    Silent,
    AsBrowser,
    AsDropTarget,
    Theater,
    AddressBar,
    Resizable,
    Count,
}
struct Go {
    url: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}
type Picture = Arc<(i32, i32, Vec<u32>)>;
#[derive(Default)]
struct State {
    site: Option<Ref>,
    /// Vom Programm über ICustomDoc gesetzt, sonst fragt Nocta die Umgebung
    handler: Option<Ref>,
    parent: usize,
    view: usize,
    /// Lage im Elternfenster: links, oben, Breite, Höhe
    place: (i32, i32, i32, i32),
    browser: Option<Arc<Browser>>,
    starting: bool,
    waiting: Option<Go>,
    /// Kopfzeilen und Formulardaten der laufenden Anfrage, bis BeforeNavigate2 sie genannt hat
    sent: (Vec<(String, String)>, Vec<u8>),
    picture: Option<Picture>,
    url: String,
    title: String,
    ready: i32,
    busy: bool,
    status: String,
    flags: [bool; Flag::Count as usize],
    sinks: Vec<(u32, Iid, Ref)>,
}
enum Note {
    Opened(Result<Arc<Browser>, String>),
    Page(Event),
}
/// Verbindet den Lesefaden mit dem Thread des Programms; überlebt das Objekt gefahrlos
#[derive(Default)]
struct Queue {
    notes: Mutex<VecDeque<Note>>,
    pump: AtomicUsize,
}
impl Queue {
    fn push(&self, n: Note) {
        let mut q = self.notes.lock().unwrap();
        // Nur das neueste Bild zählt
        if matches!(n, Note::Page(Event::Frame(..))) {
            q.retain(|n| !matches!(n, Note::Page(Event::Frame(..))));
        }
        q.push_back(n);
        drop(q);
        webview::news(self.pump.load(Ordering::SeqCst));
    }
}
pub struct Control {
    /// Zeiger auf die eigene IWebBrowser2-Schnittstelle
    me: AtomicUsize,
    state: Mutex<State>,
    queue: Arc<Queue>,
}
impl Control {
    fn s(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap()
    }
    fn me(&self) -> usize {
        self.me.load(Ordering::SeqCst)
    }
    fn browser(&self) -> Option<Arc<Browser>> {
        self.s().browser.clone()
    }
    fn size(&self) -> (i32, i32) {
        let p = self.s().place;
        (p.2, p.3)
    }
}
impl Drop for Control {
    fn drop(&mut self) {
        let (view, browser) = {
            let mut s = self.s();
            (std::mem::take(&mut s.view), s.browser.take())
        };
        if view != 0 {
            webview::destroy(view);
        }
        webview::destroy(self.queue.pump.load(Ordering::SeqCst));
        if let Some(b) = browser {
            b.close();
        }
    }
}
unsafe fn control<'a>(this: usize) -> &'a Control {
    data::<Control>(this)
}
unsafe fn out<T>(p: *mut T, v: T) -> HResult {
    if p.is_null() {
        return E_POINTER;
    }
    p.write_unaligned(v);
    S_OK
}
unsafe fn out_text(p: *mut u8, s: &str) -> HResult {
    if p.is_null() {
        return E_POINTER;
    }
    wow::put_ptr(p, oleaut32::bstr(s));
    S_OK
}
extern "win64" fn nope() -> HResult {
    E_NOTIMPL
}
extern "win64" fn fine() -> HResult {
    S_OK
}

pub unsafe fn create(iid: *const Iid, to: *mut u8) -> HResult {
    let p = Ref::adopt(new(Control { me: AtomicUsize::new(0), state: Mutex::default(), queue: Arc::default() }));
    let c = control(p.ptr());
    c.me.store(p.ptr(), Ordering::SeqCst);
    c.queue.pump.store(webview::pump(p.ptr()), Ordering::SeqCst);
    let mut s = c.s();
    s.flags = [Flag::Visible, Flag::StatusBar, Flag::MenuBar, Flag::AddressBar, Flag::Resizable].iter().fold(s.flags, |mut f, i| {
        f[*i as usize] = true;
        f
    });
    s.flags[Flag::ToolBar as usize] = true;
    drop(s);
    qi(p.ptr(), iid, to)
}

// ---- Laden -------------------------------------------------------------------------------------------------

/// Adresse, wie Programme sie schreiben, für Chromium: Pfade werden zu file:, ein fehlendes Schema zu http:
fn address(url: &str) -> String {
    let url = url.trim();
    let path = url.strip_prefix("file:///").or_else(|| url.strip_prefix("file://")).unwrap_or(url).replace('/', "\\");
    let drive = path.as_bytes().get(1) == Some(&b':') && path.as_bytes()[0].is_ascii_alphabetic();
    if drive || path.starts_with("\\\\") {
        if let Ok(p) = super::paths::to_unix(&path) {
            use std::os::unix::ffi::OsStrExt;
            let plain = |b: &u8| b.is_ascii_alphanumeric() || b"/-_.~".contains(b);
            let one = |b: &u8| if plain(b) { (*b as char).to_string() } else { format!("%{b:02X}") };
            return format!("file://{}", p.as_os_str().as_bytes().iter().map(one).collect::<String>());
        }
    }
    let scheme = url.split_once(':').is_some_and(|(s, _)| !s.is_empty() && !s.contains(['/', '.', '?']) && s != "localhost");
    match url {
        "" => "about:blank".into(),
        _ if scheme => url.into(),
        _ => format!("http://{url}"),
    }
}
/// Diese Seiten hält Chromium nicht an, Nocta fragt das Programm deshalb vorher
fn unasked(url: &str) -> bool {
    !(url.starts_with("http://") || url.starts_with("https://"))
}

/// Seite laden; Chromium startet beim ersten Mal, ohne das Programm aufzuhalten
fn go(c: &Control, g: Go) -> HResult {
    {
        let mut s = c.s();
        s.busy = true;
        s.ready = LOADING;
        if s.browser.is_none() {
            s.waiting = Some(g);
            if std::mem::replace(&mut s.starting, true) {
                return S_OK;
            }
            let size = if s.place.2 > 0 { (s.place.2, s.place.3) } else { (300, 150) };
            let (queue, events) = (c.queue.clone(), c.queue.clone());
            drop(s);
            std::thread::spawn(move || {
                let b = Browser::open(size, Box::new(move |e| events.push(Note::Page(e))));
                queue.push(Note::Opened(b));
            });
            return S_OK;
        }
    }
    start(c, g);
    S_OK
}
fn start(c: &Control, g: Go) {
    if unasked(&g.url) && !events::before(c, &g.url, &g.headers, &g.body) {
        c.s().busy = false;
        return;
    }
    if !unasked(&g.url) {
        c.s().sent = (g.headers.clone(), g.body.clone());
    }
    if let Some(b) = c.browser() {
        b.navigate(&g.url, g.headers, g.body);
    }
}

/// Meldungen der Seite abarbeiten; ruft das Fenster im Thread des Programms
pub fn news(this: usize) {
    // SAFETY: Das Objekt nimmt sein Fenster mit, der Zeiger gilt also; der Verweis hält es, falls das Programm es hierbei loslässt
    let _keep = unsafe { Ref::new(this) };
    let c = unsafe { control(this) };
    loop {
        let Some(n) = c.queue.notes.lock().unwrap().pop_front() else { return };
        match n {
            Note::Opened(Ok(b)) => {
                let (size, waiting) = {
                    let mut s = c.s();
                    s.browser = Some(b.clone());
                    s.starting = false;
                    ((s.place.2, s.place.3), s.waiting.take())
                };
                if size.0 > 0 {
                    b.resize(size);
                }
                if let Some(g) = waiting {
                    start(c, g);
                }
            }
            Note::Opened(Err(e)) => {
                eprintln!("nocta-pe: Die eingebettete Browser-Komponente startet nicht: {e}");
                let url = {
                    let mut s = c.s();
                    s.starting = false;
                    s.waiting.take().map_or(String::new(), |g| g.url)
                };
                events::failed(c, &url, cdp::INET_E_RESOURCE_NOT_FOUND);
                loaded(c);
            }
            Note::Page(e) => page(c, e),
        }
    }
}
/// Fehlersuche (`NOCTA_PE_TRACE`): Adressen ohne den Teil, in dem Anmeldecodes stehen
fn trace(what: &str, url: &str) {
    if std::env::var_os("NOCTA_PE_TRACE").is_some() {
        eprintln!("nocta-pe/web: {what} {}", url.split(['?', '#']).next().unwrap_or_default().chars().take(200).collect::<String>());
    }
}
fn page(c: &Control, e: Event) {
    let Some(b) = c.browser() else { return };
    match e {
        Event::Frame(w, h, px) => {
            let view = {
                let mut s = c.s();
                s.picture = Some(Arc::new((w, h, px)));
                s.view
            };
            if view != 0 {
                webview::repaint(view);
            }
        }
        Event::Navigating { request, url, main } => {
            let (headers, body) = if main { std::mem::take(&mut c.s().sent) } else { Default::default() };
            let ok = !main || events::before(c, &url, &headers, &body);
            b.decide(&request, main, ok);
            if !ok || request.is_empty() {
                c.s().busy = false;
            }
        }
        Event::Navigated { url, main: true } => {
            trace("steht", &url);
            {
                let mut s = c.s();
                s.url = url.clone();
                s.ready = INTERACTIVE;
            }
            events::fire(c, events::NAVIGATE_COMPLETE, &mut [Arg::Object(c.me()), Arg::RefText(url)]);
        }
        Event::Failed { url, code } => {
            trace("scheitert", &url);
            c.s().url = url.clone();
            events::failed(c, &url, code);
        }
        Event::Loaded => loaded(c),
        Event::Title(t) => {
            let new = std::mem::replace(&mut c.s().title, t.clone()) != t;
            if new {
                events::fire(c, events::TITLE_CHANGE, &mut [Arg::Text(t)]);
            }
        }
        // SAFETY: Schnittstellen des Programms in seinem Thread
        Event::External(call) => b.answer(true, &unsafe { document::external(c, &call) }.to_string()),
        Event::Dialog { kind, text } => {
            let quiet = c.s().flags[Flag::Silent as usize];
            // beforeunload: Das Programm entscheidet, wann seine Seite geht
            let ok = kind == "beforeunload" || !quiet && webview::ask(c.s().view, text, kind != "alert");
            b.answer(ok, "");
        }
        Event::Popup(url) => popup(c, &url),
        Event::CloseRequest => {
            let mut a = [Arg::Bool(false), Arg::Cancel(false)];
            events::fire(c, events::WINDOW_CLOSING, &mut a);
        }
        Event::Gone => {
            let mut s = c.s();
            s.browser = None;
            s.busy = false;
        }
        Event::Navigated { .. } => {}
    }
}
fn loaded(c: &Control) {
    let url = {
        let mut s = c.s();
        s.busy = false;
        s.ready = COMPLETE;
        s.url.clone()
    };
    events::fire(c, events::DOWNLOAD_COMPLETE, &mut []);
    events::fire(c, events::DOCUMENT_COMPLETE, &mut [Arg::Object(c.me()), Arg::RefText(url)]);
}
/// Neues Fenster: Das Programm darf ablehnen oder ein eigenes WebBrowser-Objekt nennen, sonst zeigt es der normale Browser
fn popup(c: &Control, url: &str) {
    let mut a = [Arg::RefObject(0), Arg::Cancel(false), Arg::Int(0), Arg::Text(c.s().url.clone()), Arg::Text(url.to_string())];
    events::fire(c, events::NEW_WINDOW3, &mut a);
    let (Arg::RefObject(target), Arg::Cancel(stop)) = (&a[0], &a[1]) else { return };
    let (target, stop) = (Ref::adopt(*target), *stop);
    if stop {
        return;
    }
    // SAFETY: Zeiger, den das Programm gerade gesetzt hat; der Verweis gehört uns
    let other = unsafe { target.query(&IBROWSER2) };
    match other.as_ref().and_then(|o| unsafe { ours::<Control>(o.ptr()) }) {
        Some(o) => drop(go(o, Go { url: url.into(), headers: vec![], body: vec![] })),
        None if url.starts_with("http://") || url.starts_with("https://") => {
            let _ = super::host_command("xdg-open").arg(url).spawn().map(|mut p| std::thread::spawn(move || p.wait()));
        }
        None => {}
    }
}

// ---- Rufe des Fensters -------------------------------------------------------------------------------------

pub fn picture(this: usize) -> Option<Picture> {
    // SAFETY: wie bei `news`, für alle Rufe des Fensters
    unsafe { control(this) }.s().picture.clone()
}
pub fn resized(this: usize, w: i32, h: i32) {
    let c = unsafe { control(this) };
    c.s().place.2 = w;
    c.s().place.3 = h;
    if let Some(b) = c.browser().filter(|_| w > 0 && h > 0) {
        b.resize((w, h));
    }
}
pub fn focused(this: usize) {
    unsafe { ui_active(control(this)) };
}
pub fn mouse(this: usize, e: Value) {
    if let Some(b) = unsafe { control(this) }.browser() {
        b.mouse(e);
    }
}
pub fn key(this: usize, e: Value) {
    if let Some(b) = unsafe { control(this) }.browser() {
        b.key(e);
    }
}
pub fn insert(this: usize, text: &str) {
    if let Some(b) = unsafe { control(this) }.browser() {
        b.insert(text);
    }
}
pub fn selection(this: usize) -> Option<String> {
    unsafe { control(this) }.browser()?.selection()
}
pub fn view_gone(this: usize) {
    unsafe { control(this) }.s().view = 0;
}

// ---- IWebBrowser2 ------------------------------------------------------------------------------------------

macro_rules! browser {
    ($name:ident, $put:literal) => {
        dual!($name, [IBROWSER2, IBROWSER_APP, IBROWSER], {
            go_back => b"w", go_forward => b"w", nope => b"w", nope => b"w",
            navigate => b"wwwwww", refresh => b"w", refresh2 => b"ww", stop => b"w",
            application => b"ww", application => b"ww", container => b"ww", document => b"ww",
            top_level => b"ww", kind => b"ww",
            left => b"ww", set_left => b"ww", top => b"ww", set_top => b"ww",
            width => b"ww", set_width => b"ww", height => b"ww", set_height => b"ww",
            location_name => b"ww", location_url => b"ww", busy => b"ww",
            nope => b"w", nope => b"www", nope => $put, nope => b"www",
            name => b"ww", hwnd => b"ww", full_name => b"ww", path => b"ww",
            get::<{ Flag::Visible as usize }> => b"ww", set_visible => b"ww",
            get::<{ Flag::StatusBar as usize }> => b"ww", set::<{ Flag::StatusBar as usize }> => b"ww",
            status_text => b"ww", set_status_text => b"ww",
            tool_bar => b"ww", set_tool_bar => b"ww",
            get::<{ Flag::MenuBar as usize }> => b"ww", set::<{ Flag::MenuBar as usize }> => b"ww",
            get::<{ Flag::FullScreen as usize }> => b"ww", set::<{ Flag::FullScreen as usize }> => b"ww",
            navigate2 => b"wwwwww", query_status => b"www", exec => b"wwwww", nope => b"wwww",
            ready_state => b"ww",
            get::<{ Flag::Offline as usize }> => b"ww", set::<{ Flag::Offline as usize }> => b"ww",
            get::<{ Flag::Silent as usize }> => b"ww", set::<{ Flag::Silent as usize }> => b"ww",
            get::<{ Flag::AsBrowser as usize }> => b"ww", set::<{ Flag::AsBrowser as usize }> => b"ww",
            get::<{ Flag::AsDropTarget as usize }> => b"ww", set::<{ Flag::AsDropTarget as usize }> => b"ww",
            get::<{ Flag::Theater as usize }> => b"ww", set::<{ Flag::Theater as usize }> => b"ww",
            get::<{ Flag::AddressBar as usize }> => b"ww", set::<{ Flag::AddressBar as usize }> => b"ww",
            get::<{ Flag::Resizable as usize }> => b"ww", set::<{ Flag::Resizable as usize }> => b"ww",
        });
    };
}
browser!(BROWSER, b"www");
browser!(BROWSER_X86, b"wwwwww"); // VARIANT als Wert: vier Worte
interface!(OBJECT, [IOLE_OBJECT], {
    set_site => b"ww", site => b"ww", fine => b"www", close => b"ww", nope => b"www", nope => b"wwww", nope => b"wwww",
    nope => b"www", do_verb => b"wwwwwww", nope => b"ww", fine => b"w", fine => b"w", class_id => b"ww", user_type => b"www",
    set_extent => b"www", extent => b"www", advise => b"www", fine => b"ww", nope => b"ww", misc_status => b"www", nope => b"ww",
});
interface!(IN_PLACE, [IIN_PLACE_OBJECT, IOLE_WINDOW], {
    window => b"ww", nope => b"ww", deactivate => b"w", fine => b"w", set_rects => b"www", nope => b"w",
});
interface!(ACTIVE, [IIN_PLACE_ACTIVE], {
    window => b"ww", nope => b"ww", translate => b"ww", fine => b"ww", fine => b"ww", fine => b"wwww", fine => b"ww",
});
interface!(CONTROL, [IOLE_CONTROL], { nope => b"ww", fine => b"ww", fine => b"ww", fine => b"ww" });
interface!(PERSIST, [IPERSIST_INIT, IPERSIST], {
    class_id => b"ww", not_dirty => b"w", fine => b"ww", fine => b"www", nope => b"ww", fine => b"w",
});
interface!(COMMANDS, [ICOMMANDS], { command_status => b"wwwww", command => b"wwwwww" });
interface!(SERVICES, [ISERVICES], { service => b"wwww" });
interface!(VIEW, [IVIEW2, IVIEW], {
    nope => b"wwwwwwwwwww", nope => b"wwwwwww", nope => b"wwwww", nope => b"ww", fine => b"wwww", get_advise => b"wwww",
    view_extent => b"wwwww",
});
impl Class for Control {
    fn interfaces(&self) -> &'static [&'static Interface] {
        if wow::active() {
            const { &[&BROWSER_X86, &OBJECT, &IN_PLACE, &ACTIVE, &CONTROL, &PERSIST, &events::POINTS, &COMMANDS, &SERVICES, &VIEW] }
        } else {
            const { &[&BROWSER, &OBJECT, &IN_PLACE, &ACTIVE, &CONTROL, &PERSIST, &events::POINTS, &COMMANDS, &SERVICES, &VIEW] }
        }
    }
}

unsafe extern "win64" fn go_back(this: usize) -> HResult {
    script(this, "history.back()")
}
unsafe extern "win64" fn go_forward(this: usize) -> HResult {
    script(this, "history.forward()")
}
unsafe fn script(this: usize, s: &str) -> HResult {
    control(this).browser().map_or(E_FAIL, |b| {
        b.script(s);
        S_OK
    })
}
unsafe extern "win64" fn navigate(
    this: usize,
    url: *const u16,
    _flags: usize,
    _target: usize,
    post: *const u8,
    headers: *const u8,
) -> HResult {
    if url.is_null() {
        return E_INVALIDARG;
    }
    load(this, &oleaut32::text(url), post, headers)
}
unsafe extern "win64" fn navigate2(
    this: usize,
    url: *const u8,
    _flags: usize,
    _target: usize,
    post: *const u8,
    headers: *const u8,
) -> HResult {
    match given(url) {
        Given::Text(t) => load(this, &t, post, headers),
        _ => E_INVALIDARG,
    }
}
unsafe fn load(this: usize, url: &str, post: *const u8, headers: *const u8) -> HResult {
    let body = match given(post) {
        Given::Bytes(b) => b,
        _ => vec![],
    };
    let headers = match given(headers) {
        Given::Text(t) => t.lines().filter_map(|l| l.split_once(':')).map(|(n, v)| (n.trim().into(), v.trim().into())).collect(),
        _ => vec![],
    };
    go(control(this), Go { url: address(url), headers, body })
}
unsafe extern "win64" fn refresh(this: usize) -> HResult {
    control(this).browser().map_or(E_FAIL, |b| {
        b.reload();
        S_OK
    })
}
unsafe extern "win64" fn refresh2(this: usize, _level: usize) -> HResult {
    refresh(this)
}
unsafe extern "win64" fn stop(this: usize) -> HResult {
    let c = control(this);
    c.s().waiting = None;
    c.s().busy = false;
    if let Some(b) = c.browser() {
        b.stop();
    }
    S_OK
}
unsafe extern "win64" fn application(this: usize, to: *mut u8) -> HResult {
    Ref::new(control(this).me()).put(to);
    S_OK
}
unsafe extern "win64" fn container(_: usize, to: *mut u8) -> HResult {
    fail(to, S_FALSE)
}
unsafe extern "win64" fn document(this: usize, to: *mut u8) -> HResult {
    if to.is_null() {
        return E_POINTER;
    }
    let c = control(this);
    if c.s().ready == UNINITIALIZED {
        return fail(to, S_FALSE);
    }
    document::give(c, to)
}
unsafe extern "win64" fn top_level(_: usize, to: *mut i16) -> HResult {
    out(to, 0)
}
unsafe extern "win64" fn kind(_: usize, to: *mut u8) -> HResult {
    out_text(to, "HTML Document")
}
macro_rules! edge {
    ($get:ident, $set:ident, $i:tt) => {
        unsafe extern "win64" fn $get(this: usize, to: *mut i32) -> HResult {
            out(to, control(this).s().place.$i)
        }
        unsafe extern "win64" fn $set(this: usize, v: i32) -> HResult {
            let mut p = control(this).s().place;
            p.$i = v;
            put_place(control(this), p);
            S_OK
        }
    };
}
edge!(left, set_left, 0);
edge!(top, set_top, 1);
edge!(width, set_width, 2);
edge!(height, set_height, 3);
fn put_place(c: &Control, p: (i32, i32, i32, i32)) {
    let view = {
        let mut s = c.s();
        s.place = p;
        s.view
    };
    if view != 0 {
        webview::place(view, p);
    }
}
unsafe extern "win64" fn location_name(this: usize, to: *mut u8) -> HResult {
    let t = control(this).s().title.clone();
    out_text(to, &t)
}
unsafe extern "win64" fn location_url(this: usize, to: *mut u8) -> HResult {
    let t = control(this).s().url.clone();
    out_text(to, &t)
}
unsafe extern "win64" fn busy(this: usize, to: *mut i16) -> HResult {
    out(to, -(control(this).s().busy as i16))
}
unsafe extern "win64" fn name(_: usize, to: *mut u8) -> HResult {
    out_text(to, "Microsoft Web Browser Control")
}
/// Eingebettete Komponenten haben kein eigenes Hauptfenster
unsafe extern "win64" fn hwnd(_: usize, to: *mut u8) -> HResult {
    fail(to, E_FAIL)
}
unsafe extern "win64" fn full_name(_: usize, to: *mut u8) -> HResult {
    out_text(to, "C:\\Windows\\System32\\ieframe.dll")
}
unsafe extern "win64" fn path(_: usize, to: *mut u8) -> HResult {
    out_text(to, "C:\\Windows\\System32\\")
}
unsafe extern "win64" fn get<const I: usize>(this: usize, to: *mut i16) -> HResult {
    out(to, -(control(this).s().flags[I] as i16))
}
unsafe extern "win64" fn set<const I: usize>(this: usize, v: i16) -> HResult {
    control(this).s().flags[I] = v != 0;
    S_OK
}
unsafe extern "win64" fn set_visible(this: usize, v: i16) -> HResult {
    let view = {
        let mut s = control(this).s();
        s.flags[Flag::Visible as usize] = v != 0;
        s.view
    };
    if view != 0 {
        webview::set_visible(view, v != 0);
    }
    S_OK
}
unsafe extern "win64" fn status_text(this: usize, to: *mut u8) -> HResult {
    let t = control(this).s().status.clone();
    out_text(to, &t)
}
unsafe extern "win64" fn set_status_text(this: usize, t: *const u16) -> HResult {
    control(this).s().status = oleaut32::text(t);
    S_OK
}
unsafe extern "win64" fn tool_bar(this: usize, to: *mut i32) -> HResult {
    out(to, control(this).s().flags[Flag::ToolBar as usize] as i32)
}
unsafe extern "win64" fn set_tool_bar(this: usize, v: i32) -> HResult {
    control(this).s().flags[Flag::ToolBar as usize] = v != 0;
    S_OK
}
unsafe extern "win64" fn ready_state(this: usize, to: *mut i32) -> HResult {
    out(to, control(this).s().ready)
}

// ---- Befehle (OLECMDID) ------------------------------------------------------------------------------------

const COPY: u32 = 12;
const PASTE: u32 = 13;
const SELECT_ALL: u32 = 17;
const REFRESH: u32 = 22;
const STOP: u32 = 23;
fn known_command(id: u32) -> bool {
    [COPY, PASTE, SELECT_ALL, REFRESH, STOP].contains(&id)
}
unsafe fn run(this: usize, id: u32) -> HResult {
    let c = control(this);
    let view = c.s().view;
    match id {
        COPY => webview::copy(view, c.me()),
        PASTE => webview::paste(view, c.me()),
        SELECT_ALL => return script(this, "document.execCommand('selectAll')"),
        REFRESH => return refresh(this),
        STOP => return stop(this),
        _ => return OLECMDERR_E_NOTSUPPORTED,
    }
    S_OK
}
unsafe extern "win64" fn query_status(_: usize, id: u32, to: *mut u32) -> HResult {
    out(to, if known_command(id) { 3 } else { 0 }) // OLECMDF_SUPPORTED | OLECMDF_ENABLED
}
unsafe extern "win64" fn exec(this: usize, id: u32, _how: u32, _in: usize, _out: usize) -> HResult {
    run(this, id)
}
unsafe extern "win64" fn command_status(_: usize, group: usize, n: u32, list: *mut [u32; 2], _text: usize) -> HResult {
    const UNKNOWN_GROUP: HResult = 0x8004_0104_u32 as i32;
    if list.is_null() {
        return E_POINTER;
    }
    if group != 0 {
        return UNKNOWN_GROUP;
    }
    for i in 0..n as usize {
        let mut e = list.add(i).read_unaligned();
        e[1] = if known_command(e[0]) { 3 } else { 0 };
        list.add(i).write_unaligned(e);
    }
    S_OK
}
unsafe extern "win64" fn command(this: usize, group: usize, id: u32, _how: u32, _in: usize, _out: usize) -> HResult {
    if group != 0 {
        return OLECMDERR_E_NOTSUPPORTED;
    }
    run(this, id)
}
unsafe extern "win64" fn service(this: usize, id: *const Iid, iid: *const Iid, to: *mut u8) -> HResult {
    if id.is_null() || iid.is_null() || to.is_null() {
        return E_POINTER;
    }
    if [IBROWSER_APP, IBROWSER2, IBROWSER].contains(&id.read_unaligned()) {
        return qi(this, iid, to);
    }
    fail(to, E_NOINTERFACE)
}

// ---- IOleObject, IOleInPlaceObject -------------------------------------------------------------------------

unsafe extern "win64" fn set_site(this: usize, site: usize) -> HResult {
    let new = (site != 0).then(|| Ref::new(site));
    let old = std::mem::replace(&mut control(this).s().site, new);
    drop(old); // Release des Programms erst ohne die Sperre
    S_OK
}
unsafe extern "win64" fn site(this: usize, to: *mut u8) -> HResult {
    if to.is_null() {
        return E_POINTER;
    }
    let s = control(this).s().site.clone();
    match s {
        Some(s) => s.put(to),
        None => wow::put_ptr(to, 0),
    }
    S_OK
}
unsafe extern "win64" fn close(this: usize, _save: u32) -> HResult {
    deactivate(this);
    let b = control(this).s().browser.take();
    if let Some(b) = b {
        b.close();
    }
    S_OK
}
unsafe fn in_place_site(c: &Control) -> Option<Ref> {
    let s = c.s().site.clone()?;
    s.query(&IIN_PLACE_SITE)
}
unsafe extern "win64" fn do_verb(
    this: usize,
    verb: i32,
    msg: usize,
    _site: usize,
    _index: i32,
    parent: usize,
    r: *const [i32; 4],
) -> HResult {
    let _ = msg;
    const HIDE: i32 = -3;
    const DISCARD_UNDO: i32 = -6;
    const UI_ACTIVATE: i32 = -4;
    let c = control(this);
    match verb {
        HIDE => set_visible(this, 0),
        DISCARD_UNDO => S_OK,
        -5..=0 => {
            let e = activate(c, parent, r);
            if e == S_OK && matches!(verb, UI_ACTIVATE | 0) {
                ui_active(c);
                webview::focus(c.s().view);
            }
            e
        }
        _ => 0x8004_0180_u32 as i32, // OLEOBJ_S_INVALIDVERB
    }
}
/// Das Fenster anlegen und der Umgebung in der vorgeschriebenen Reihenfolge Bescheid geben
unsafe fn activate(c: &Control, parent: usize, r: *const [i32; 4]) -> HResult {
    if c.s().view != 0 {
        webview::set_visible(c.s().view, true);
        return S_OK;
    }
    let site = in_place_site(c);
    let mut parent = parent;
    let mut place = (!r.is_null()).then(|| r.read_unaligned());
    if let Some(s) = &site {
        if comrest::method(s.ptr(), 5, &[]) as i32 != S_OK {
            return E_FAIL; // CanInPlaceActivate
        }
        comrest::method(s.ptr(), 6, &[]); // OnInPlaceActivate
        let b = Block::new(96);
        if comrest::method(s.ptr(), 3, &[b.at(0) as usize]) as i32 == S_OK {
            parent = wow::get_ptr(b.at(0));
        }
        let (frame, doc, pos, clip, info) = (b.at(8), b.at(16), b.at(24), b.at(40), b.at(56));
        (info as *mut u32).write_unaligned(if wow::active() { 20 } else { 32 });
        let args = [frame as usize, doc as usize, pos as usize, clip as usize, info as usize];
        if comrest::method(s.ptr(), 8, &args) as i32 >= 0 {
            // GetWindowContext
            drop((Ref::adopt(wow::get_ptr(frame)), Ref::adopt(wow::get_ptr(doc))));
            place = place.or(Some((pos as *const [i32; 4]).read_unaligned()));
        }
    }
    let p = place.unwrap_or_default();
    let mut place = (p[0], p[1], p[2] - p[0], p[3] - p[1]);
    if place.2 <= 0 || place.3 <= 0 {
        place = c.s().place;
    }
    if parent == 0 {
        return E_INVALIDARG;
    }
    {
        let mut s = c.s();
        s.parent = parent;
        s.place = place;
    }
    let view = webview::view(c.me(), parent, place);
    if view == 0 {
        return E_FAIL;
    }
    c.s().view = view;
    if !c.s().flags[Flag::Visible as usize] {
        webview::set_visible(view, false);
    }
    resized(c.me(), place.2, place.3);
    let client = c.s().site.clone();
    if let Some(s) = client {
        comrest::method(s.ptr(), 6, &[]); // IOleClientSite::ShowObject
    }
    S_OK
}
/// Die Seite hat die Tastatur: dem Rahmen des Programms das aktive Objekt nennen
unsafe fn ui_active(c: &Control) {
    let Some(s) = in_place_site(c) else { return };
    comrest::method(s.ptr(), 7, &[]); // OnUIActivate
    let b = Block::new(96);
    (b.at(56) as *mut u32).write_unaligned(if wow::active() { 20 } else { 32 });
    let args = [0, 8, 16, 32, 56].map(|k| b.at(k) as usize);
    if (comrest::method(s.ptr(), 8, &args) as i32) < 0 {
        return;
    }
    let Some(active) = Ref::new(c.me()).query(&IIN_PLACE_ACTIVE) else { return };
    for w in [wow::get_ptr(b.at(0)), wow::get_ptr(b.at(8))].map(Ref::adopt) {
        if w.ptr() != 0 {
            comrest::method(w.ptr(), 8, &[active.ptr(), 0]); // SetActiveObject
        }
    }
}
unsafe extern "win64" fn deactivate(this: usize) -> HResult {
    let c = control(this);
    let view = std::mem::take(&mut c.s().view);
    if view != 0 {
        webview::destroy(view);
        if let Some(s) = in_place_site(c) {
            comrest::method(s.ptr(), 11, &[]); // OnInPlaceDeactivate
        }
    }
    S_OK
}
unsafe extern "win64" fn window(this: usize, to: *mut u8) -> HResult {
    if to.is_null() {
        return E_POINTER;
    }
    let v = control(this).s().view;
    wow::put_ptr(to, v);
    if v == 0 {
        E_FAIL
    } else {
        S_OK
    }
}
unsafe extern "win64" fn set_rects(this: usize, pos: *const [i32; 4], _clip: usize) -> HResult {
    if pos.is_null() {
        return E_INVALIDARG;
    }
    let p = pos.read_unaligned();
    put_place(control(this), (p[0], p[1], p[2] - p[0], p[3] - p[1]));
    S_OK
}
unsafe extern "win64" fn translate(this: usize, m: *const u8) -> HResult {
    let view = control(this).s().view;
    if !m.is_null() && webview::translate(view, m) {
        S_OK
    } else {
        S_FALSE
    }
}
unsafe extern "win64" fn class_id(_: usize, to: *mut Iid) -> HResult {
    out(to, CLSID_BROWSER)
}
unsafe extern "win64" fn user_type(_: usize, _form: u32, to: *mut u8) -> HResult {
    if to.is_null() {
        return E_POINTER;
    }
    let t: Vec<u16> = "Microsoft Web Browser\0".encode_utf16().collect();
    let p = ole32::CoTaskMemAlloc(2 * t.len());
    std::ptr::copy_nonoverlapping(t.as_ptr() as *const u8, p, 2 * t.len());
    wow::put_ptr(to, p as usize);
    S_OK
}
extern "win64" fn not_dirty(_: usize) -> HResult {
    S_FALSE
}
/// Größe in Hundertstelmillimetern bei 96 Punkten je Zoll
unsafe extern "win64" fn extent(this: usize, _aspect: u32, to: *mut [i32; 2]) -> HResult {
    let (w, h) = control(this).size();
    out(to, [w, h].map(|v| v * 2540 / 96))
}
unsafe extern "win64" fn set_extent(this: usize, aspect: u32, size: *const [i32; 2]) -> HResult {
    if size.is_null() {
        return E_POINTER;
    }
    if aspect != 1 {
        return DV_E_DVASPECT;
    }
    let [w, h] = size.read_unaligned().map(|v| (v * 96 + 1270) / 2540);
    let p = control(this).s().place;
    put_place(control(this), (p.0, p.1, w, h));
    S_OK
}
unsafe extern "win64" fn view_extent(this: usize, aspect: u32, _index: i32, _device: usize, to: *mut [i32; 2]) -> HResult {
    if control(this).s().view == 0 {
        return OLE_E_NOTRUNNING;
    }
    extent(this, aspect, to)
}
unsafe extern "win64" fn advise(_: usize, _sink: usize, to: *mut u32) -> HResult {
    out(to, 1)
}
unsafe extern "win64" fn get_advise(_: usize, _aspects: usize, _flags: usize, to: *mut u8) -> HResult {
    fail(to, S_OK)
}
unsafe extern "win64" fn misc_status(_: usize, _aspect: u32, to: *mut u32) -> HResult {
    // RECOMPOSEONRESIZE | INSIDEOUT | ACTIVATEWHENVISIBLE | SETCLIENTSITEFIRST
    out(to, 0x1 | 0x80 | 0x100 | 0x2_0000)
}

/// Kleiner Speicherblock auf der Halde des Programms, den auch 32-Bit-Code erreicht
struct Block(*mut u8);
impl Block {
    fn new(n: usize) -> Block {
        // SAFETY: calloc füllt mit Nullen
        Block(unsafe { heap::calloc(1, n) })
    }
    fn at(&self, k: usize) -> *mut u8 {
        // SAFETY: Aufrufer bleiben innerhalb der verlangten Größe
        unsafe { self.0.add(k) }
    }
}
impl Drop for Block {
    fn drop(&mut self) {
        // SAFETY: eigener Block
        unsafe { heap::free(self.0) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_as_programs_write_them() {
        assert_eq!(address("www.example.com/a?b=c:d"), "http://www.example.com/a?b=c:d");
        assert_eq!(address(" https://example.com "), "https://example.com");
        assert_eq!(address("about:blank"), "about:blank");
        assert_eq!(address("urn:ietf:wg:oauth:2.0:oob?code=1"), "urn:ietf:wg:oauth:2.0:oob?code=1");
        assert_eq!(address(""), "about:blank");
        assert!(address("Z:\\tmp\\a b.html").ends_with("/tmp/a%20b.html"));
    }
}
