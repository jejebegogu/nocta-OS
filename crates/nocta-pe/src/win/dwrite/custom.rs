//! Schriften aus Ladern des Programms: IDWriteFontFileLoader und IDWriteFontCollectionLoader.
//!
//! Quellen: Microsoft-Dokumentation zu RegisterFontFileLoader, CreateCustomFontFileReference,
//! CreateStreamFromKey, ReadFileFragment, CreateCustomFontCollection, IDWriteFontFileEnumerator.
//! Chromium reicht so die Schriften des Browsers an seine Anzeigeprozesse weiter.

use super::*;

const DWRITE_E_ALREADYREGISTERED: HResult = 0x8898_5006_u32 as i32;

/// Methode `slot` eines Objekts des Programms aufrufen
///
/// # Safety
/// `obj` ist ein gültiges COM-Objekt, dessen Methode `slot` diese Argumente hat.
pub(super) unsafe fn call(obj: usize, slot: usize, args: &[usize]) -> usize {
    let method = wow::get_ptr((wow::get_ptr(obj as *const u8) + slot * wow::ptr_size()) as *const u8);
    let all: Vec<usize> = std::iter::once(obj).chain(args.iter().copied()).collect();
    wow::call_app(method, &all)
}
unsafe fn add_ref(obj: usize) {
    call(obj, 1, &[]);
}
unsafe fn release(obj: usize) {
    call(obj, 2, &[]);
}

/// Nullgesetzte Plätze für Ausgaben des Programms; bei 32 Bit unter 2 GiB
struct Slots(*mut u8);
impl Slots {
    fn new() -> Slots {
        // SAFETY: eben mit 32 Bytes angelegt
        unsafe {
            let p = heap::malloc(32);
            std::ptr::write_bytes(p, 0, 32);
            Slots(p)
        }
    }
    fn at(&self, i: usize) -> usize {
        self.0 as usize + 8 * i
    }
    fn ptr(&self, i: usize) -> usize {
        // SAFETY: Platz im eigenen Block (i < 4)
        unsafe { wow::get_ptr(self.at(i) as *const u8) }
    }
}
impl Drop for Slots {
    fn drop(&mut self) {
        // SAFETY: in `new` angelegt, nur hier freigegeben
        unsafe { heap::free(self.0) };
    }
}

/// Eingeblendeter Inhalt: der Datenstrom des Programms und das Stück, das er herausgegeben hat
struct Content {
    stream: usize,
    start: usize,
    len: usize,
    context: usize,
}

/// Datei, die nur der Lader des Programms öffnen kann
pub(super) struct CustomFile {
    loader: usize,
    pub key: Box<[u8]>,
    content: OnceLock<Option<Content>>,
}

impl CustomFile {
    /// Ganze Datei. Der Verweis gilt nur, solange die CustomFile lebt; alle Nutzer halten ihren Arc.
    pub fn data(&self) -> Option<&'static [u8]> {
        // SAFETY: `loader` halten wir mit AddRef; das Stück bleibt bis ReleaseFileFragment gültig.
        unsafe {
            let c = self.content.get_or_init(|| self.open()).as_ref()?;
            Some(std::slice::from_raw_parts(c.start as *const u8, c.len))
        }
    }

    unsafe fn open(&self) -> Option<Content> {
        let s = Slots::new();
        // IDWriteFontFileLoader::CreateStreamFromKey
        let r = call(self.loader, 3, &[self.key.as_ptr() as usize, self.key.len(), s.at(0)]) as i32;
        let stream = s.ptr(0);
        if r < 0 || stream == 0 {
            return None;
        }
        // IDWriteFontFileStream: 3 ReadFileFragment, 4 ReleaseFileFragment, 5 GetFileSize
        let sized = call(stream, 5, &[s.at(1)]) as i32;
        let len = (s.at(1) as *const u64).read();
        let read = if sized < 0 || len == 0 {
            -1
        } else if wow::active() {
            call(stream, 3, &[s.at(2), 0, 0, len as u32 as usize, (len >> 32) as usize, s.at(3)]) as i32
        } else {
            call(stream, 3, &[s.at(2), 0, len as usize, s.at(3)]) as i32
        };
        if read < 0 || s.ptr(2) == 0 {
            release(stream);
            return None;
        }
        Some(Content { stream, start: s.ptr(2), len: len as usize, context: s.ptr(3) })
    }

    pub unsafe fn give_loader(&self, out: *mut u8) -> HResult {
        if out.is_null() {
            return E_POINTER;
        }
        add_ref(self.loader);
        wow::put_ptr(out, self.loader);
        S_OK
    }
}
impl Drop for CustomFile {
    fn drop(&mut self) {
        // SAFETY: Gegenstücke zu den Aufrufen in `open` und `create_file_reference`
        unsafe {
            if let Some(Some(c)) = self.content.get() {
                call(c.stream, 4, &[c.context]);
                release(c.stream);
            }
            release(self.loader);
        }
    }
}

/// Angemeldete Lader (für Dateien und Sammlungen); wie Windows halten wir je einen Verweis
static LOADERS: Mutex<Vec<usize>> = Mutex::new(Vec::new());

fn registered(loader: usize) -> bool {
    loader != 0 && LOADERS.lock().unwrap().contains(&loader)
}
pub(super) unsafe extern "win64" fn register_loader(_this: usize, loader: usize) -> HResult {
    if loader == 0 {
        return E_INVALIDARG;
    }
    if registered(loader) {
        return DWRITE_E_ALREADYREGISTERED;
    }
    LOADERS.lock().unwrap().push(loader);
    add_ref(loader);
    S_OK
}
pub(super) unsafe extern "win64" fn unregister_loader(_this: usize, loader: usize) -> HResult {
    if !registered(loader) {
        return E_INVALIDARG;
    }
    LOADERS.lock().unwrap().retain(|&l| l != loader);
    release(loader);
    S_OK
}

/// CreateCustomFontFileReference
pub(super) unsafe extern "win64" fn create_file_reference(_this: usize, key: *const u8, size: u32, loader: usize, out: *mut u8) -> HResult {
    if key.is_null() || !registered(loader) {
        return fail(out, E_INVALIDARG);
    }
    add_ref(loader);
    let key = std::slice::from_raw_parts(key, size as usize).into();
    give(out, Data::Custom(Arc::new(CustomFile { loader, key, content: OnceLock::new() })))
}

/// CreateCustomFontCollection: Der Lader zählt die Dateien der Sammlung auf.
pub(super) unsafe extern "win64" fn create_collection(this: usize, loader: usize, key: usize, size: u32, out: *mut u8) -> HResult {
    if !registered(loader) {
        return fail(out, E_INVALIDARG);
    }
    let s = Slots::new();
    // IDWriteFontCollectionLoader::CreateEnumeratorFromKey
    let r = call(loader, 3, &[this, key, size as usize, s.at(0)]) as i32;
    let files = s.ptr(0);
    if r < 0 || files == 0 {
        return fail(out, if r < 0 { r } else { E_INVALIDARG });
    }
    let mut sources = Vec::new();
    // IDWriteFontFileEnumerator: 3 MoveNext, 4 GetCurrentFontFile
    let result = loop {
        let r = call(files, 3, &[s.at(1)]) as i32;
        if r < 0 || (s.at(1) as *const i32).read() == 0 {
            break r;
        }
        wow::put_ptr(s.at(2) as *mut u8, 0);
        let r = call(files, 4, &[s.at(2)]) as i32;
        let file = s.ptr(2);
        if r < 0 || file == 0 {
            break r;
        }
        // Eine unlesbare Datei lässt nur ihre Schriften ausfallen
        sources.extend(file_source(file));
        release(file);
    };
    release(files);
    if result < 0 {
        return fail(out, result);
    }
    give(out, Data::Collection(Arc::new(Catalog::new(sources.into_iter()))))
}
