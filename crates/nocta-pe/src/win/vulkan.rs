#![allow(non_snake_case)]
//! vulkan-1.dll: reicht Vulkan an den Treiber des Linux-Systems weiter.
//!
//! Quellen: Khronos „Vulkan Specification“ (vkGetInstanceProcAddr, WSI: VK_KHR_win32_surface,
//! VK_KHR_wayland_surface), Microsoft „x64 calling convention“, „System V Application Binary
//! Interface, AMD64“.
//!
//! Die Strukturen von Vulkan sind auf Windows und Linux in 64 Bit gleich aufgebaut, nur die
//! Aufrufkonvention unterscheidet sich. Deshalb bekommt jede Funktion des Treibers einen kleinen
//! Übergang, der die Argumente umsetzt. Eigene Fassungen brauchen nur die Fensteranbindung und die
//! Listen der Erweiterungen: Programme verlangen `VK_KHR_win32_surface`, der Treiber bekommt
//! `VK_KHR_wayland_surface`. Speicherverwaltung über eigene Rückrufe (VkAllocationCallbacks) ist
//! laut Spezifikation freiwillig und wird übergangen, Debug-Rückrufe werden nicht angeboten.
//! 32-Bit-Programme haben andere Strukturen und finden die DLL deshalb nicht (KI-PE-051).

use super::{user32, ExportTable};
use std::collections::HashMap;
use std::ffi::{c_char, c_void, CStr, CString};
use std::sync::{Mutex, OnceLock};

const VK_INCOMPLETE: i32 = 5;
const VK_ERROR_INITIALIZATION_FAILED: i32 = -3;
const VK_ERROR_EXTENSION_NOT_PRESENT: i32 = -7;
const VK_ERROR_SURFACE_LOST_KHR: i32 = -1000000000;

const WIN32_SURFACE: &CStr = c"VK_KHR_win32_surface";
const WAYLAND_SURFACE: &CStr = c"VK_KHR_wayland_surface";
/// Instanz-Erweiterungen, die nur unter Linux Sinn ergeben oder Rückrufe in Windows-Code verlangen
const HIDDEN: &[&CStr] = &[
    c"VK_KHR_xcb_surface",
    c"VK_KHR_xlib_surface",
    c"VK_EXT_acquire_xlib_display",
    c"VK_EXT_acquire_drm_display",
    c"VK_EXT_direct_mode_display",
    c"VK_KHR_display",
    c"VK_KHR_get_display_properties2",
    c"VK_EXT_display_surface_counter",
    c"VK_EXT_debug_utils",
    c"VK_EXT_debug_report",
];

// ---- Übergänge ---------------------------------------------------------------------------------

// Aufruf win64 → System V: Ziel in r10. Übernommen werden zwölf Argumente (mehr hat keine Funktion
// von Vulkan); gelesene, aber unbenutzte Stapelplätze stören nicht. rdi, rsi und xmm6 bis xmm15
// darf eine Windows-Funktion nicht verändern, System V schon.
std::arch::global_asm!(
    ".globl nocta_vk_call",
    "nocta_vk_call:",
    "push rbp",
    "mov rbp, rsp",
    "push rdi",
    "push rsi",
    "sub rsp, 208",
    "movaps [rsp+48], xmm6",
    "movaps [rsp+64], xmm7",
    "movaps [rsp+80], xmm8",
    "movaps [rsp+96], xmm9",
    "movaps [rsp+112], xmm10",
    "movaps [rsp+128], xmm11",
    "movaps [rsp+144], xmm12",
    "movaps [rsp+160], xmm13",
    "movaps [rsp+176], xmm14",
    "movaps [rsp+192], xmm15",
    "mov rax, [rbp+64]",
    "mov [rsp], rax",
    "mov rax, [rbp+72]",
    "mov [rsp+8], rax",
    "mov rax, [rbp+80]",
    "mov [rsp+16], rax",
    "mov rax, [rbp+88]",
    "mov [rsp+24], rax",
    "mov rax, [rbp+96]",
    "mov [rsp+32], rax",
    "mov rax, [rbp+104]",
    "mov [rsp+40], rax",
    "mov rdi, rcx",
    "mov rsi, rdx",
    "mov rdx, r8",
    "mov rcx, r9",
    "mov r8, [rbp+48]",
    "mov r9, [rbp+56]",
    "xor eax, eax",
    "call r10",
    "movaps xmm6, [rsp+48]",
    "movaps xmm7, [rsp+64]",
    "movaps xmm8, [rsp+80]",
    "movaps xmm9, [rsp+96]",
    "movaps xmm10, [rsp+112]",
    "movaps xmm11, [rsp+128]",
    "movaps xmm12, [rsp+144]",
    "movaps xmm13, [rsp+160]",
    "movaps xmm14, [rsp+176]",
    "movaps xmm15, [rsp+192]",
    "add rsp, 208",
    "pop rsi",
    "pop rdi",
    "pop rbp",
    "ret",
);
extern "C" {
    fn nocta_vk_call();
}

/// Stelle des Arguments `pAllocator` (ab 0), falls die Funktion eines hat
fn allocator_arg(name: &str) -> Option<usize> {
    match name {
        "vkDestroyInstance" | "vkDestroyDevice" => Some(1),
        "vkCreateGraphicsPipelines" | "vkCreateComputePipelines" => Some(4),
        "vkCreateRayTracingPipelinesNV" => Some(4),
        "vkCreateRayTracingPipelinesKHR" => Some(5),
        "vkCreateSharedSwapchainsKHR" => Some(3),
        "vkCreateShadersEXT" => Some(3),
        "vkRegisterDeviceEventEXT" => Some(2),
        "vkRegisterDisplayEventEXT" => Some(3),
        "vkAllocateMemory" | "vkFreeMemory" => Some(2),
        n if n.starts_with("vkCreate") || n.starts_with("vkDestroy") => Some(2),
        _ => None,
    }
}
/// Funktionen mit Gleitkomma-Argumenten: Stelle des ersten. Windows zählt die Register nach der
/// Stelle des Arguments, System V nur die Gleitkommazahlen.
fn float_arg(name: &str) -> usize {
    match name {
        "vkCmdSetLineWidth" | "vkCmdSetDepthBias" | "vkCmdSetDepthBounds" | "vkCmdSetExtraPrimitiveOverestimationSizeEXT" => 1,
        "vkSetDeviceMemoryPriorityEXT" => 2,
        _ => 0,
    }
}

/// Maschinencode des Übergangs zu `target`
fn thunk_code(name: &str, target: usize) -> Vec<u8> {
    let mut c: Vec<u8> = Vec::with_capacity(48);
    match allocator_arg(name) {
        Some(1) => c.extend([0x31, 0xD2]),       // xor edx, edx
        Some(2) => c.extend([0x45, 0x31, 0xC0]), // xor r8d, r8d
        Some(3) => c.extend([0x45, 0x31, 0xC9]), // xor r9d, r9d
        // mov qword [rsp+disp8], 0 – die Argumentplätze gehören der aufgerufenen Funktion
        Some(n) => c.extend([0x48, 0xC7, 0x44, 0x24, (8 + n * 8) as u8, 0, 0, 0, 0]),
        None => {}
    }
    match float_arg(name) {
        1 => c.extend([0x0F, 0x28, 0xC1, 0x0F, 0x28, 0xCA, 0x0F, 0x28, 0xD3]), // movaps xmm0,1 / 1,2 / 2,3
        2 => c.extend([0x0F, 0x28, 0xC2]),                                     // movaps xmm0, xmm2
        _ => {}
    }
    c.extend([0x49, 0xBA]); // mov r10, target
    c.extend((target as u64).to_le_bytes());
    c.extend([0x48, 0xB8]); // mov rax, nocta_vk_call
    c.extend((nocta_vk_call as *const () as u64).to_le_bytes());
    c.extend([0xFF, 0xE0]); // jmp rax
    c
}

/// Ausführbarer Speicher für die Übergänge: Seiten, die nacheinander gefüllt werden
struct Arena {
    at: usize,
    end: usize,
    known: HashMap<(usize, String), usize>,
}
static ARENA: Mutex<Option<Arena>> = Mutex::new(None);

/// Übergang für eine Funktion des Treibers (0 bleibt 0)
fn thunk(name: &str, target: usize) -> usize {
    if target == 0 {
        return 0;
    }
    let mut g = ARENA.lock().unwrap();
    let a = g.get_or_insert_with(|| Arena { at: 0, end: 0, known: HashMap::new() });
    let key = (target, name.to_string());
    if let Some(p) = a.known.get(&key) {
        return *p;
    }
    let code = thunk_code(name, target);
    const SIZE: usize = 0x10000;
    if a.at + code.len() > a.end {
        // SAFETY: neue anonyme Seiten, die nur diese Funktion beschreibt
        let p = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                SIZE,
                libc::PROT_READ | libc::PROT_WRITE | libc::PROT_EXEC,
                libc::MAP_PRIVATE | libc::MAP_ANONYMOUS,
                -1,
                0,
            )
        };
        if p == libc::MAP_FAILED {
            return 0;
        }
        a.at = p as usize;
        a.end = a.at + SIZE;
    }
    let p = a.at;
    // SAFETY: Platz ist geprüft, der Bereich gehört uns und wurde noch nicht herausgegeben
    unsafe { std::ptr::copy_nonoverlapping(code.as_ptr(), p as *mut u8, code.len()) };
    a.at += code.len().next_multiple_of(16);
    a.known.insert(key, p);
    p
}

// ---- Anbindung an den Treiber ------------------------------------------------------------------

type GetProc = unsafe extern "C" fn(usize, *const c_char) -> usize;

/// `vkGetInstanceProcAddr` und dlopen-Handle des Linux-Vulkan
fn host() -> Option<(GetProc, usize)> {
    static HOST: OnceLock<Option<(GetProc, usize)>> = OnceLock::new();
    *HOST.get_or_init(|| {
        if crate::wow::active() {
            return None;
        }
        // SAFETY: dlopen/dlsym mit festen Namen; die Signatur steht in der Vulkan-Spezifikation
        unsafe {
            let h = libc::dlopen(c"libvulkan.so.1".as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL);
            if h.is_null() {
                return None;
            }
            let f = libc::dlsym(h, c"vkGetInstanceProcAddr".as_ptr());
            (!f.is_null()).then(|| (std::mem::transmute::<*mut c_void, GetProc>(f), h as usize))
        }
    })
}
/// Gibt es Vulkan auf diesem System? Sonst fehlt vulkan-1.dll wie unter Windows ohne Treiber.
pub fn available() -> bool {
    host().is_some()
}
/// Programme mit der Grafikbibliothek wgpu wählen unter Windows gern nur Direct3D und OpenGL, die
/// Nocta nicht hat, obwohl sie Vulkan mitbringen. wgpu liest dafür die dokumentierte Variable
/// `WGPU_BACKEND`; ohne Vorgabe des Nutzers steht dort Vulkan (D-078).
pub fn prefer_for_wgpu(program: &[u8]) {
    const NAME: &str = "WGPU_BACKEND";
    if std::env::var_os(NAME).is_none() && mentions(program, NAME.as_bytes()) && available() {
        std::env::set_var(NAME, "vulkan");
    }
}
fn mentions(data: &[u8], word: &[u8]) -> bool {
    // SAFETY: beide Bereiche sind gültige Slices, memmem liest nur in ihren Längen
    unsafe { !libc::memmem(data.as_ptr().cast(), data.len(), word.as_ptr().cast(), word.len()).is_null() }
}
/// Funktion der Vulkan-Bibliothek, unverändert (System-V-Aufruf). Sie verteilt selbst auf den
/// Treiber, zu dem das erste Argument gehört.
fn raw(name: &CStr) -> usize {
    // SAFETY: gültiges Handle und nullterminierter Name
    host().map_or(0, |(_, h)| unsafe { libc::dlsym(h as *mut c_void, name.as_ptr()) } as usize)
}

/// Eigene Fassungen anstelle der des Treibers
fn own(name: &str) -> Option<usize> {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { match name { $(stringify!($f) => Some($f as *const () as usize),)* _ => None } };
    }
    t![
        vkGetInstanceProcAddr,
        vkGetDeviceProcAddr,
        vkCreateInstance,
        vkEnumerateInstanceExtensionProperties,
        vkCreateWin32SurfaceKHR,
        vkGetPhysicalDeviceWin32PresentationSupportKHR,
        vkDestroySurfaceKHR,
        vkGetPhysicalDeviceSurfaceCapabilitiesKHR,
        vkGetPhysicalDeviceSurfaceCapabilities2KHR,
    ]
}
fn hidden_function(name: &str) -> bool {
    ["Wayland", "Xlib", "Xcb", "DebugUtils", "DebugReport"].iter().any(|h| name.contains(h))
}

unsafe extern "win64" fn vkGetInstanceProcAddr(instance: usize, name: *const c_char) -> usize {
    if name.is_null() {
        return 0;
    }
    let c = CStr::from_ptr(name);
    let n = c.to_string_lossy();
    if hidden_function(&n) {
        return 0;
    }
    match own(&n) {
        // Ohne Instanz gibt es nur die globalen Funktionen
        Some(f) if instance != 0 || n.starts_with("vkEnumerateInstance") || n == "vkCreateInstance" || n == "vkGetInstanceProcAddr" => f,
        Some(_) => 0,
        None => thunk(&n, host().map_or(0, |(f, _)| f(instance, name))),
    }
}
unsafe extern "win64" fn vkGetDeviceProcAddr(device: usize, name: *const c_char) -> usize {
    if name.is_null() {
        return 0;
    }
    let c = CStr::from_ptr(name);
    let n = c.to_string_lossy();
    if hidden_function(&n) {
        return 0;
    }
    static F: OnceLock<usize> = OnceLock::new();
    let f = *F.get_or_init(|| raw(c"vkGetDeviceProcAddr"));
    if f == 0 {
        return 0;
    }
    let f: GetProc = std::mem::transmute(f);
    let target = f(device, name);
    match own(&n) {
        Some(o) if target != 0 => o,
        Some(_) => 0,
        None => thunk(&n, target),
    }
}

/// VkExtensionProperties: Name (256 Bytes) und Version
#[repr(C)]
#[derive(Clone)]
struct ExtensionProperties {
    name: [c_char; 256],
    version: u32,
}
impl ExtensionProperties {
    fn is(&self, n: &CStr) -> bool {
        // SAFETY: der Treiber liefert nullterminierte Namen
        unsafe { CStr::from_ptr(self.name.as_ptr()) == n }
    }
}

unsafe extern "win64" fn vkEnumerateInstanceExtensionProperties(
    layer: *const c_char,
    count: *mut u32,
    out: *mut ExtensionProperties,
) -> i32 {
    let f = raw(c"vkEnumerateInstanceExtensionProperties");
    if f == 0 || count.is_null() {
        return VK_ERROR_INITIALIZATION_FAILED;
    }
    let f: unsafe extern "C" fn(*const c_char, *mut u32, *mut ExtensionProperties) -> i32 = std::mem::transmute(f);
    let mut n = 0u32;
    let r = f(layer, &mut n, std::ptr::null_mut());
    if r < 0 {
        return r;
    }
    let mut v = vec![ExtensionProperties { name: [0; 256], version: 0 }; n as usize];
    let r = f(layer, &mut n, v.as_mut_ptr());
    if r < 0 {
        return r;
    }
    v.truncate(n as usize);
    v.retain(|e| !HIDDEN.iter().any(|h| e.is(h)));
    for e in v.iter_mut().filter(|e| e.is(WAYLAND_SURFACE)) {
        e.name = [0; 256];
        for (d, s) in e.name.iter_mut().zip(WIN32_SURFACE.to_bytes()) {
            *d = *s as c_char;
        }
        e.version = 6; // VK_KHR_WIN32_SURFACE_SPEC_VERSION
    }
    if out.is_null() {
        *count = v.len() as u32;
        return 0;
    }
    let k = v.len().min(*count as usize);
    std::ptr::copy_nonoverlapping(v.as_ptr(), out, k);
    *count = k as u32;
    if k < v.len() {
        VK_INCOMPLETE
    } else {
        0
    }
}

/// VkInstanceCreateInfo
#[repr(C)]
#[derive(Clone, Copy)]
struct InstanceCreateInfo {
    stype: u32,
    next: *const Chain,
    flags: u32,
    app: usize,
    layers: u32,
    layer_names: usize,
    extensions: u32,
    extension_names: *const *const c_char,
}
/// Kopf jeder Struktur in einer pNext-Kette
#[repr(C)]
struct Chain {
    stype: u32,
    next: *const Chain,
}

unsafe extern "win64" fn vkCreateInstance(ci: *const InstanceCreateInfo, _alloc: usize, out: *mut usize) -> i32 {
    let f = raw(c"vkCreateInstance");
    if f == 0 || ci.is_null() {
        return VK_ERROR_INITIALIZATION_FAILED;
    }
    let mut info = *ci;
    let names: &[*const c_char] =
        if info.extensions == 0 { &[] } else { std::slice::from_raw_parts(info.extension_names, info.extensions as usize) };
    if names.iter().any(|n| HIDDEN.contains(&CStr::from_ptr(*n))) {
        return VK_ERROR_EXTENSION_NOT_PRESENT;
    }
    let names: Vec<*const c_char> =
        names.iter().map(|n| if CStr::from_ptr(*n) == WIN32_SURFACE { WAYLAND_SURFACE.as_ptr() } else { *n }).collect();
    info.extension_names = names.as_ptr();
    // Debug-Rückrufe am Anfang der Kette überspringen (ohne ihre Erweiterung dürfte es keine geben)
    const DEBUG_REPORT: u32 = 1_000_011_000;
    const DEBUG_UTILS: u32 = 1_000_128_004;
    while !info.next.is_null() && matches!((*info.next).stype, DEBUG_REPORT | DEBUG_UTILS) {
        info.next = (*info.next).next;
    }
    let f: unsafe extern "C" fn(*const InstanceCreateInfo, usize, *mut usize) -> i32 = std::mem::transmute(f);
    f(&info, 0, out)
}

// ---- Fenster -----------------------------------------------------------------------------------

/// Fenster zu jeder VkSurfaceKHR
static SURFACES: Mutex<Vec<(u64, usize)>> = Mutex::new(Vec::new());
/// Fenster zu einer Surface (`None`: nicht von uns angelegt)
fn window_of(surface: u64) -> Option<usize> {
    SURFACES.lock().unwrap().iter().find(|s| s.0 == surface).map(|s| s.1)
}

/// VkWin32SurfaceCreateInfoKHR
#[repr(C)]
struct Win32SurfaceCreateInfo {
    stype: u32,
    next: usize,
    flags: u32,
    hinstance: usize,
    hwnd: usize,
}
/// VkWaylandSurfaceCreateInfoKHR
#[repr(C)]
struct WaylandSurfaceCreateInfo {
    stype: u32,
    next: usize,
    flags: u32,
    display: usize,
    surface: usize,
}

unsafe extern "win64" fn vkCreateWin32SurfaceKHR(instance: usize, ci: *const Win32SurfaceCreateInfo, _alloc: usize, out: *mut u64) -> i32 {
    let f = raw(c"vkCreateWaylandSurfaceKHR");
    if f == 0 || ci.is_null() || out.is_null() {
        return VK_ERROR_EXTENSION_NOT_PRESENT;
    }
    let hwnd = (*ci).hwnd;
    let Some((display, surface)) = user32::gpu_acquire(hwnd) else {
        eprintln!("nocta-pe: Vulkan: Fenster {hwnd:#x} hat keine Wayland-Fläche");
        return VK_ERROR_INITIALIZATION_FAILED;
    };
    // VK_STRUCTURE_TYPE_WAYLAND_SURFACE_CREATE_INFO_KHR
    let info = WaylandSurfaceCreateInfo { stype: 1_000_006_000, next: 0, flags: 0, display, surface };
    let f: unsafe extern "C" fn(usize, *const WaylandSurfaceCreateInfo, usize, *mut u64) -> i32 = std::mem::transmute(f);
    let r = f(instance, &info, 0, out);
    if r == 0 {
        SURFACES.lock().unwrap().push((*out, hwnd));
    } else {
        user32::gpu_release(hwnd);
    }
    r
}
unsafe extern "win64" fn vkDestroySurfaceKHR(instance: usize, surface: u64, _alloc: usize) {
    let f = raw(c"vkDestroySurfaceKHR");
    if f == 0 || surface == 0 {
        return;
    }
    let f: unsafe extern "C" fn(usize, u64, usize) = std::mem::transmute(f);
    f(instance, surface, 0);
    let mut s = SURFACES.lock().unwrap();
    if let Some(i) = s.iter().position(|s| s.0 == surface) {
        let hwnd = s.remove(i).1;
        drop(s);
        // Erst jetzt, der Treiber benutzt die Wayland-Fläche bis zuletzt
        user32::gpu_release(hwnd);
    }
}
unsafe extern "win64" fn vkGetPhysicalDeviceWin32PresentationSupportKHR(pd: usize, family: u32) -> u32 {
    let f = raw(c"vkGetPhysicalDeviceWaylandPresentationSupportKHR");
    let Some(display) = user32::gpu_display() else { return 0 };
    if f == 0 {
        return 0;
    }
    let f: unsafe extern "C" fn(usize, u32, usize) -> u32 = std::mem::transmute(f);
    f(pd, family, display)
}

/// Unter Windows ist die Größe der Bilder immer genau die Clientfläche, Wayland überlässt sie dem
/// Programm (0xFFFFFFFF). VkSurfaceCapabilitiesKHR: currentExtent@8, minImageExtent@16,
/// maxImageExtent@24.
unsafe fn fix_extent(surface: u64, caps: *mut u32) -> i32 {
    let Some(hwnd) = window_of(surface) else { return 0 };
    let Some((w, h)) = user32::client_size(hwnd) else { return VK_ERROR_SURFACE_LOST_KHR };
    for i in [2, 4, 6] {
        *caps.add(i) = w as u32;
        *caps.add(i + 1) = h as u32;
    }
    0
}
unsafe extern "win64" fn vkGetPhysicalDeviceSurfaceCapabilitiesKHR(pd: usize, surface: u64, caps: *mut u32) -> i32 {
    let f = raw(c"vkGetPhysicalDeviceSurfaceCapabilitiesKHR");
    if f == 0 {
        return VK_ERROR_EXTENSION_NOT_PRESENT;
    }
    let f: unsafe extern "C" fn(usize, u64, *mut u32) -> i32 = std::mem::transmute(f);
    match f(pd, surface, caps) {
        0 => fix_extent(surface, caps),
        r => r,
    }
}
/// VkPhysicalDeviceSurfaceInfo2KHR: surface@16; VkSurfaceCapabilities2KHR: surfaceCapabilities@16
unsafe extern "win64" fn vkGetPhysicalDeviceSurfaceCapabilities2KHR(pd: usize, info: *const u8, caps: *mut u8) -> i32 {
    let f = raw(c"vkGetPhysicalDeviceSurfaceCapabilities2KHR");
    if f == 0 {
        return VK_ERROR_EXTENSION_NOT_PRESENT;
    }
    let f: unsafe extern "C" fn(usize, *const u8, *mut u8) -> i32 = std::mem::transmute(f);
    match f(pd, info, caps) {
        0 => fix_extent(*(info.add(16) as *const u64), caps.add(16) as *mut u32),
        r => r,
    }
}

/// Direkt importierbare Funktionen: Vulkan 1.0 bis 1.3 und die Fensteranbindung, wie sie auch die
/// Vulkan-Bibliothek unter Windows exportiert
const NAMES: &str = "\
    AcquireNextImage2KHR AcquireNextImageKHR AllocateCommandBuffers AllocateDescriptorSets AllocateMemory \
    BeginCommandBuffer BindBufferMemory BindBufferMemory2 BindImageMemory BindImageMemory2 CmdBeginQuery \
    CmdBeginRenderPass CmdBeginRenderPass2 CmdBeginRendering CmdBindDescriptorSets CmdBindIndexBuffer \
    CmdBindPipeline CmdBindVertexBuffers CmdBindVertexBuffers2 CmdBlitImage CmdBlitImage2 CmdClearAttachments \
    CmdClearColorImage CmdClearDepthStencilImage CmdCopyBuffer CmdCopyBuffer2 CmdCopyBufferToImage \
    CmdCopyBufferToImage2 CmdCopyImage CmdCopyImage2 CmdCopyImageToBuffer CmdCopyImageToBuffer2 \
    CmdCopyQueryPoolResults CmdDispatch CmdDispatchBase CmdDispatchIndirect CmdDraw CmdDrawIndexed \
    CmdDrawIndexedIndirect CmdDrawIndexedIndirectCount CmdDrawIndirect CmdDrawIndirectCount CmdEndQuery \
    CmdEndRenderPass CmdEndRenderPass2 CmdEndRendering CmdExecuteCommands CmdFillBuffer CmdNextSubpass \
    CmdNextSubpass2 CmdPipelineBarrier CmdPipelineBarrier2 CmdPushConstants CmdResetEvent CmdResetEvent2 \
    CmdResetQueryPool CmdResolveImage CmdResolveImage2 CmdSetBlendConstants CmdSetCullMode CmdSetDepthBias \
    CmdSetDepthBiasEnable CmdSetDepthBounds CmdSetDepthBoundsTestEnable CmdSetDepthCompareOp CmdSetDepthTestEnable \
    CmdSetDepthWriteEnable CmdSetDeviceMask CmdSetEvent CmdSetEvent2 CmdSetFrontFace CmdSetLineWidth \
    CmdSetPrimitiveRestartEnable CmdSetPrimitiveTopology CmdSetRasterizerDiscardEnable CmdSetScissor \
    CmdSetScissorWithCount CmdSetStencilCompareMask CmdSetStencilOp CmdSetStencilReference CmdSetStencilTestEnable \
    CmdSetStencilWriteMask CmdSetViewport CmdSetViewportWithCount CmdUpdateBuffer CmdWaitEvents CmdWaitEvents2 \
    CmdWriteTimestamp CmdWriteTimestamp2 CreateBuffer CreateBufferView CreateCommandPool CreateComputePipelines \
    CreateDescriptorPool CreateDescriptorSetLayout CreateDescriptorUpdateTemplate CreateDevice CreateEvent \
    CreateFence CreateFramebuffer CreateGraphicsPipelines CreateImage CreateImageView CreateInstance \
    CreatePipelineCache CreatePipelineLayout CreatePrivateDataSlot CreateQueryPool CreateRenderPass \
    CreateRenderPass2 CreateSampler CreateSamplerYcbcrConversion CreateSemaphore CreateShaderModule \
    CreateSharedSwapchainsKHR CreateSwapchainKHR DestroyBuffer DestroyBufferView DestroyCommandPool \
    DestroyDescriptorPool DestroyDescriptorSetLayout DestroyDescriptorUpdateTemplate DestroyDevice DestroyEvent \
    DestroyFence DestroyFramebuffer DestroyImage DestroyImageView DestroyInstance DestroyPipeline \
    DestroyPipelineCache DestroyPipelineLayout DestroyPrivateDataSlot DestroyQueryPool DestroyRenderPass \
    DestroySampler DestroySamplerYcbcrConversion DestroySemaphore DestroyShaderModule DestroySurfaceKHR \
    DestroySwapchainKHR DeviceWaitIdle EndCommandBuffer EnumerateDeviceExtensionProperties \
    EnumerateDeviceLayerProperties EnumerateInstanceExtensionProperties EnumerateInstanceLayerProperties \
    EnumerateInstanceVersion EnumeratePhysicalDeviceGroups EnumeratePhysicalDevices FlushMappedMemoryRanges \
    FreeCommandBuffers FreeDescriptorSets FreeMemory GetBufferDeviceAddress GetBufferMemoryRequirements \
    GetBufferMemoryRequirements2 GetBufferOpaqueCaptureAddress GetDescriptorSetLayoutSupport \
    GetDeviceBufferMemoryRequirements GetDeviceGroupPeerMemoryFeatures GetDeviceGroupPresentCapabilitiesKHR \
    GetDeviceGroupSurfacePresentModesKHR GetDeviceImageMemoryRequirements GetDeviceImageSparseMemoryRequirements \
    GetDeviceMemoryCommitment GetDeviceMemoryOpaqueCaptureAddress GetDeviceProcAddr GetDeviceQueue GetDeviceQueue2 \
    GetEventStatus GetFenceStatus GetImageMemoryRequirements GetImageMemoryRequirements2 \
    GetImageSparseMemoryRequirements GetImageSparseMemoryRequirements2 GetImageSubresourceLayout \
    GetInstanceProcAddr GetPhysicalDeviceExternalBufferProperties GetPhysicalDeviceExternalFenceProperties \
    GetPhysicalDeviceExternalSemaphoreProperties GetPhysicalDeviceFeatures GetPhysicalDeviceFeatures2 \
    GetPhysicalDeviceFormatProperties GetPhysicalDeviceFormatProperties2 GetPhysicalDeviceImageFormatProperties \
    GetPhysicalDeviceImageFormatProperties2 GetPhysicalDeviceMemoryProperties GetPhysicalDeviceMemoryProperties2 \
    GetPhysicalDevicePresentRectanglesKHR GetPhysicalDeviceProperties GetPhysicalDeviceProperties2 \
    GetPhysicalDeviceQueueFamilyProperties GetPhysicalDeviceQueueFamilyProperties2 \
    GetPhysicalDeviceSparseImageFormatProperties GetPhysicalDeviceSparseImageFormatProperties2 \
    GetPhysicalDeviceSurfaceCapabilities2KHR GetPhysicalDeviceSurfaceCapabilitiesKHR \
    GetPhysicalDeviceSurfaceFormats2KHR GetPhysicalDeviceSurfaceFormatsKHR GetPhysicalDeviceSurfacePresentModesKHR \
    GetPhysicalDeviceSurfaceSupportKHR GetPhysicalDeviceToolProperties GetPipelineCacheData GetPrivateData \
    GetQueryPoolResults GetRenderAreaGranularity GetSemaphoreCounterValue GetSwapchainImagesKHR \
    InvalidateMappedMemoryRanges MapMemory MergePipelineCaches QueueBindSparse QueuePresentKHR QueueSubmit \
    QueueSubmit2 QueueWaitIdle ResetCommandBuffer ResetCommandPool ResetDescriptorPool ResetEvent ResetFences \
    ResetQueryPool SetEvent SetPrivateData SignalSemaphore TrimCommandPool UnmapMemory \
    UpdateDescriptorSetWithTemplate UpdateDescriptorSets WaitForFences WaitSemaphores";

pub fn exports() -> ExportTable {
    static TABLE: OnceLock<ExportTable> = OnceLock::new();
    let t = TABLE.get_or_init(|| {
        let own_only = ["CreateWin32SurfaceKHR", "GetPhysicalDeviceWin32PresentationSupportKHR"];
        NAMES
            .split_whitespace()
            .chain(own_only)
            .filter_map(|n| {
                let n = format!("vk{n}");
                let a = own(&n).unwrap_or_else(|| thunk(&n, raw(&CString::new(n.as_str()).unwrap_or_default())));
                // Einmalig angelegte Liste, die so lange lebt wie der Prozess
                (a != 0).then(|| (&*Box::leak(n.into_boxed_str()), a))
            })
            .collect()
    });
    t.clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Prüft Übergabe von zwölf Ganzzahlen und das Nullen des Allocators
    #[test]
    fn thunk_moves_arguments() {
        #[allow(clippy::too_many_arguments)]
        extern "C" fn sum(a: u64, b: u64, c: u64, d: u64, e: u64, f: u64, g: u64, h: u64, i: u64, j: u64, k: u64, l: u64) -> u64 {
            [a, b, c, d, e, f, g, h, i, j, k, l].iter().enumerate().map(|(n, v)| v * 3u64.pow(n as u32)).sum()
        }
        type F = extern "win64" fn(u64, u64, u64, u64, u64, u64, u64, u64, u64, u64, u64, u64) -> u64;
        let call = |name: &str| {
            // SAFETY: Übergang zu `sum` mit passender Signatur
            let f: F = unsafe { std::mem::transmute(thunk(name, sum as *const () as usize)) };
            f(1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12)
        };
        let want =
            |skip: Option<usize>| (0..12u64).filter(|n| Some(*n as usize) != skip).map(|n| (n + 1) * 3u64.pow(n as u32)).sum::<u64>();
        assert_eq!(call("vkCmdBlitImage"), want(None));
        assert_eq!(call("vkDestroyDevice"), want(Some(1)));
        assert_eq!(call("vkCreateBuffer"), want(Some(2)));
        assert_eq!(call("vkCreateSharedSwapchainsKHR"), want(Some(3)));
        assert_eq!(call("vkCreateGraphicsPipelines"), want(Some(4)));
        assert_eq!(call("vkCreateRayTracingPipelinesKHR"), want(Some(5)));
    }

    #[test]
    fn thunk_moves_floats() {
        extern "C" fn bias(cb: usize, a: f32, b: f32, c: f32) -> i32 {
            (cb as f32 + a * 10.0 + b * 100.0 + c * 1000.0) as i32
        }
        // SAFETY: passende Signatur
        let f: extern "win64" fn(usize, f32, f32, f32) -> i32 =
            unsafe { std::mem::transmute(thunk("vkCmdSetDepthBias", bias as *const () as usize)) };
        assert_eq!(f(1, 2.0, 3.0, 4.0), 4321);
    }
}
