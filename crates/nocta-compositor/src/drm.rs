//! DRM/KMS-Backend: Nocta läuft direkt auf der Grafikkarte, ohne andere Sitzung darunter.
//!
//! Ablauf: libseat-Sitzung (Rechte auf /dev/dri und Eingabegeräte, VT-Wechsel) → primäre GPU
//! über udev → DRM-Gerät + GBM + EGL → GLES-Renderer → je angeschlossenem Bildschirm ein
//! `DrmCompositor` (Doppelpufferung, Seitenwechsel bei VBlank). Eingaben kommen über libinput.
//!
//! Grenzen (KNOWN_ISSUES KI-DRM-*): nur eine GPU, Bildschirm-Hotplug über udev (D-046),
//! eigener Zeiger statt Client-Cursor. Spiele im Vollbild gehen ohne Umweg auf den Bildschirm
//! (Direct Scanout, D-139).

use crate::render::{self, NoctaElement};
use crate::state::{Backend, Nocta};
use smithay::backend::allocator::gbm::{GbmAllocator, GbmBufferFlags, GbmDevice};
use smithay::backend::allocator::Fourcc;
use smithay::backend::drm::compositor::{DrmCompositor, FrameFlags, PrimaryPlaneElement};
use smithay::backend::drm::exporter::gbm::GbmFramebufferExporter;
use smithay::backend::drm::{DrmDevice, DrmDeviceFd, DrmEvent, DrmNode};
use smithay::backend::egl::context::ContextPriority;
use smithay::backend::egl::{EGLContext, EGLDisplay};
use smithay::backend::libinput::{LibinputInputBackend, LibinputSessionInterface};
use smithay::backend::renderer::gles::GlesRenderer;
use smithay::backend::session::libseat::LibSeatSession;
use smithay::backend::session::{Event as SessionEvent, Session};
use smithay::backend::udev::{all_gpus, primary_gpu};
use smithay::output::{Mode as WlMode, Output, PhysicalProperties, Subpixel};
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::reexports::calloop::EventLoop;
use smithay::reexports::drm::control::{connector, crtc, Device as ControlDevice, ModeTypeFlags};
use smithay::reexports::drm::Device as BasicDevice;
use smithay::reexports::input::Libinput;
use smithay::reexports::rustix::fs::OFlags;
use smithay::utils::{DeviceFd, Point, Transform};
use smithay::wayland::dmabuf::{DmabufFeedback, DmabufFeedbackBuilder};
use std::time::{Duration, Instant};

type Compositor = DrmCompositor<GbmAllocator<DrmDeviceFd>, GbmFramebufferExporter<DrmDeviceFd>, (), DrmDeviceFd>;

/// Formate für die Scanout-Puffer (8 Bit genügt; 10 Bit folgt mit HDR-Arbeit).
const COLOR_FORMATS: [Fourcc; 2] = [Fourcc::Argb8888, Fourcc::Xrgb8888];

pub struct Surface {
    pub crtc: crtc::Handle,
    pub output: Output,
    compositor: Compositor,
    /// Seit wann ein Bild an die Hardware übergeben ist und auf VBlank wartet (None = keins).
    pending: Option<Instant>,
    /// Letztes Zeichnen, das eine Mausbewegung angestoßen hat (Begrenzung, siehe `kick_pointer`)
    kicked: Instant,
    /// Takt für App-Bilder und Frame-Callbacks (pacing.rs)
    pacer: crate::pacing::Pacer,
    /// Anzahl tatsächlich angezeigter Bilder (VBlank nach Seitenwechsel).
    pub presented: u64,
    /// Modi laut Anschluss (EDID), für die Bildschirmeinstellungen (outputs.rs)
    modes: Vec<smithay::reexports::drm::control::Mode>,
    /// Anschluss (für VRR-Abfrage und Hotplug)
    conn: connector::Handle,
    /// wl_output-Global (beim Abstecken entfernen); None = duplizierter Bildschirm
    global: Option<smithay::reexports::wayland_server::backend::GlobalId>,
    /// Szene des Hauptbildschirms, wenn dieser hier dupliziert (mirror.rs)
    mirror_texture: Option<crate::mirror::MirrorTexture>,
    /// Geht das Bild des Vollbilds gerade direkt auf den Bildschirm? (nur fürs Protokoll)
    direct: bool,
    /// Vollbild, dem Pufferformate für diesen Bildschirm empfohlen wurden
    advised: Option<smithay::desktop::Window>,
}

impl Surface {
    /// Zeigt dieser Bildschirm das Bild des Hauptbildschirms?
    pub fn mirror(&self) -> bool {
        self.global.is_none()
    }
}

pub struct DrmBackend {
    pub session: LibSeatSession,
    pub renderer: GlesRenderer,
    drm: DrmDevice,
    pub surfaces: Vec<Surface>,
    pub node: DrmNode,
    gbm: GbmDevice<DrmDeviceFd>,
    /// Nur Hauptebene (virtuelle Grafik), siehe init
    primary_only: bool,
    /// Vollbilder direkt auf den Bildschirm geben. Aus bei NVIDIA (`scanout_wanted`), bei virtueller
    /// Grafik und für den Rest der Sitzung, sobald der Treiber ein solches Bild ablehnt.
    scanout: bool,
    /// Pufferformate, die alle Apps empfohlen bekommen (linux-dmabuf)
    feedback: Option<DmabufFeedback>,
}

fn fail(what: &str, e: impl std::fmt::Display) -> Box<dyn std::error::Error> {
    format!("{what}: {e}").into()
}

pub fn init(event_loop: &mut EventLoop<Nocta>, state: &mut Nocta) -> Result<(), Box<dyn std::error::Error>> {
    crate::watchdog::spawn();
    let (mut session, notifier) = LibSeatSession::new().map_err(|e| fail("libseat-Sitzung", e))?;
    let seat_name = session.seat();

    // Primäre GPU: NOCTA_DRM_DEVICE überschreibt (Tests, Mehr-GPU-Systeme)
    let path = match std::env::var_os("NOCTA_DRM_DEVICE") {
        Some(p) => p.into(),
        None => primary_gpu(&seat_name)?.or_else(|| all_gpus(&seat_name).ok()?.into_iter().next()).ok_or("keine GPU gefunden")?,
    };
    tracing::info!(?path, "Nutze GPU");
    let node = DrmNode::from_path(&path).map_err(|e| fail("DRM-Knoten", e))?;
    let fd = session.open(&path, OFlags::RDWR | OFlags::CLOEXEC | OFlags::NOCTTY | OFlags::NONBLOCK).map_err(|e| fail("GPU öffnen", e))?;
    let fd = DrmDeviceFd::new(DeviceFd::from(fd));
    let (drm, drm_notifier) = DrmDevice::new(fd.clone(), true).map_err(|e| fail("DRM-Gerät", e))?;
    let gbm = GbmDevice::new(fd.clone()).map_err(|e| fail("GBM", e))?;
    // SAFETY: das GBM-Gerät (und damit der native Display-Zeiger) lebt im DrmBackend weiter.
    let display = unsafe { EGLDisplay::new(gbm.clone()) }.map_err(|e| fail("EGL-Display", e))?;
    // Vorrang auf der Grafikkarte: Lastet ein Spiel sie aus, wartete Nocta sonst in derselben
    // Schlange, und die Maus hing (D-139). Lehnt der Treiber das ab, normal weiter.
    let context = EGLContext::new_with_priority(&display, ContextPriority::High)
        .or_else(|e| {
            tracing::warn!("EGL-Kontext mit Vorrang abgelehnt: {e}");
            EGLContext::new(&display)
        })
        .map_err(|e| fail("EGL-Kontext", e))?;
    // SAFETY: der EGL-Kontext wird nur in diesem Thread benutzt und lebt so lange wie der Renderer.
    let renderer = unsafe { GlesRenderer::new(context) }.map_err(|e| fail("GLES-Renderer", e))?;
    // Virtuelle Grafik (VirtualBox/VMware, QEMU, Firmware-Framebuffer): nur die Hauptebene nutzen.
    // Overlay- und Cursor-Ebenen werden dort emuliert und flackerten in VirtualBox 7.2 (VMSVGA).
    // NOCTA_DRM_PLANES=all|primary überschreibt die Erkennung.
    let driver = drm.get_driver().map(|d| d.name().to_string_lossy().into_owned()).unwrap_or_default();
    let primary_only = match std::env::var("NOCTA_DRM_PLANES").as_deref() {
        Ok("all") => false,
        Ok("primary") => true,
        _ => matches!(
            driver.as_str(),
            "vmwgfx" | "vboxvideo" | "virtio_gpu" | "qxl" | "bochs-drm" | "bochs" | "simpledrm" | "cirrus" | "efidrm" | "vesadrm"
        ),
    };
    let scanout = !primary_only && scanout_wanted(&driver, std::env::var("NOCTA_SCANOUT").ok().as_deref());
    tracing::info!(%driver, primary_only, scanout, "DRM-Treiber");
    if !primary_only {
        crate::priority::raise();
    }

    let mut b =
        DrmBackend { session: session.clone(), renderer, drm, surfaces: Vec::new(), node, gbm, primary_only, scanout, feedback: None };
    // Bildschirme: jeder angeschlossene Anschluss mit freiem CRTC, nebeneinander angeordnet
    let conns: Vec<connector::Handle> = b.drm.resource_handles().map_err(|e| fail("DRM-Ressourcen", e))?.connectors().to_vec();
    for conn in conns {
        let x = state.right_edge();
        if let Err(e) = add_connector(&mut b, state, conn, x) {
            tracing::warn!(?conn, "Bildschirm nicht eingerichtet: {e}");
        }
    }
    if b.surfaces.is_empty() {
        return Err("kein angeschlossener Bildschirm gefunden".into());
    }

    // GPU-Puffer der Apps (linux-dmabuf v4 mit Feedback: nennt den Apps die Render-GPU; ohne das
    // fallen Mesa- und NVIDIA-EGL-Apps auf Software-Rendering zurück)
    {
        use smithay::backend::drm::NodeType;
        use smithay::backend::renderer::ImportDma;
        let render_node = node.node_with_type(NodeType::Render).and_then(Result::ok).unwrap_or(node);
        let formats = b.renderer.dmabuf_formats();
        match DmabufFeedbackBuilder::new(render_node.dev_id(), formats).build() {
            Ok(feedback) => {
                let global = state.dmabuf_state.create_global_with_default_feedback::<Nocta>(&state.display_handle, &feedback);
                state.dmabuf_global = Some(global);
                b.feedback = Some(feedback);
                tracing::info!(node = %render_node, "linux-dmabuf angeboten");
            }
            Err(e) => tracing::warn!("linux-dmabuf nicht angeboten: {e}"),
        }
        // Explizite Synchronisierung nur, wenn der Treiber syncobj_eventfd kann (NVIDIA ab 555, Mesa)
        if smithay::wayland::drm_syncobj::supports_syncobj_eventfd(&fd) {
            state.syncobj_state = Some(smithay::wayland::drm_syncobj::DrmSyncobjState::new::<Nocta>(&state.display_handle, fd.clone()));
            tracing::info!("linux-drm-syncobj-v1 angeboten");
        } else {
            tracing::info!("linux-drm-syncobj-v1 nicht verfügbar (Treiber ohne syncobj_eventfd)");
        }
    }
    state.backend = Backend::Drm(Box::new(b));
    state.pointer_location = state
        .space
        .outputs()
        .next()
        .and_then(|o| state.space.output_geometry(o))
        .map(|g| (g.loc + Point::from((g.size.w / 2, g.size.h / 2))).to_f64())
        .unwrap_or_default();

    // VBlank: Bild ist sichtbar → nächstes zeichnen
    event_loop.handle().insert_source(drm_notifier, move |event, _, state: &mut Nocta| match event {
        DrmEvent::VBlank(crtc) => {
            if let Backend::Drm(b) = &mut state.backend {
                if let Some(s) = b.surfaces.iter_mut().find(|s| s.crtc == crtc) {
                    let _w = crate::watchdog::enter(crate::watchdog::Stage::Vblank);
                    if let Err(e) = s.compositor.frame_submitted() {
                        tracing::warn!("frame_submitted: {e}");
                    }
                    if let Some(t) = s.pending.take() {
                        crate::watchdog::flip(t.elapsed());
                    }
                    s.presented += 1;
                }
            }
            // Bild von kurz vor dem Ausschalten: ein weiteres würde den Bildschirm wieder einschalten
            if !state.idle.screen_off {
                render_crtc(state, crtc);
            }
        }
        DrmEvent::Error(e) => tracing::error!("DRM-Fehler: {e}"),
    })?;

    // Eingaben über libinput (Geräte der Sitzung)
    let mut libinput = Libinput::new_with_udev::<LibinputSessionInterface<LibSeatSession>>(session.clone().into());
    libinput.udev_assign_seat(&seat_name).map_err(|_| "libinput: Sitz nicht zuweisbar")?;
    let input_backend = LibinputInputBackend::new(libinput.clone());
    event_loop.handle().insert_source(input_backend, |event, _, state: &mut Nocta| {
        let _w = crate::watchdog::enter(crate::watchdog::Stage::Input);
        crate::watchdog::input(&event);
        state.touchpad.device_event(&event);
        state.leds.device_event(&event);
        state.process_input_event(event);
        kick_pointer(state);
    })?;

    // Bildschirme an- und abstecken (D-046): udev meldet Änderungen an der GPU
    match smithay::backend::udev::UdevBackend::new(&seat_name) {
        Ok(udev) => {
            event_loop.handle().insert_source(udev, |event, _, state: &mut Nocta| {
                if let smithay::backend::udev::UdevEvent::Changed { device_id } = event {
                    let ours = matches!(&state.backend, Backend::Drm(b) if b.node.dev_id() == device_id);
                    if ours {
                        rescan_connectors(state);
                    }
                }
            })?;
        }
        Err(e) => tracing::warn!("udev nicht verfügbar, kein Bildschirm-Hotplug: {e}"),
    }

    // Sitzungswechsel (VT): pausieren und beim Zurückkehren neu aktivieren
    event_loop.handle().insert_source(notifier, move |event, _, state: &mut Nocta| match event {
        SessionEvent::PauseSession => {
            libinput.suspend();
            if let Backend::Drm(b) = &mut state.backend {
                b.drm.pause();
            }
        }
        SessionEvent::ActivateSession => {
            if let Err(e) = libinput.resume() {
                tracing::error!("libinput fortsetzen: {e:?}");
            }
            if let Backend::Drm(b) = &mut state.backend {
                if let Err(e) = b.drm.activate(false) {
                    tracing::error!("DRM aktivieren: {e}");
                }
                for s in b.surfaces.iter_mut() {
                    s.pending = None;
                    if let Err(e) = s.compositor.reset_state() {
                        tracing::warn!("Zustand zurücksetzen: {e}");
                    }
                }
            }
            crate::night::reapply(state);
            // Während der Abwesenheit (anderes VT) an- oder abgesteckte Bildschirme übernehmen
            rescan_connectors(state);
            state.needs_redraw = true;
            render_all(state);
        }
    })?;

    // Taktgeber: zeichnet Bildschirme ohne ausstehendes Bild, wenn sich etwas geändert hat
    event_loop.handle().insert_source(Timer::from_duration(Duration::from_millis(16)), |_, _, state| {
        recover_lost_vblank(state);
        if state.needs_redraw | crate::gpu_glass::due() {
            render_all(state);
        }
        state.space.refresh();
        state.popups.cleanup();
        let _ = state.display_handle.flush_clients();
        TimeoutAction::ToDuration(Duration::from_millis(16))
    })?;
    event_loop.handle().insert_idle(|state| {
        state.needs_redraw = true;
        render_all(state);
    });
    Ok(())
}

fn connector_name(info: &connector::Info) -> String {
    format!("{}-{}", info.interface().as_str(), info.interface_id())
}

/// Anschlüsse mit Bildschirm, auch ausgeschaltete (projection.rs)
fn connected_connectors(b: &DrmBackend) -> Vec<(connector::Handle, String)> {
    let conns = b.drm.resource_handles().map(|r| r.connectors().to_vec()).unwrap_or_default();
    conns
        .into_iter()
        .filter_map(|c| Some((c, b.drm.get_connector(c, false).ok()?)))
        .filter(|(_, i)| i.state() == connector::State::Connected && !i.modes().is_empty())
        .map(|(c, i)| (c, connector_name(&i)))
        .collect()
}

pub fn connected(b: &DrmBackend) -> Vec<String> {
    connected_connectors(b).into_iter().map(|(_, n)| n).collect()
}

/// Einen angeschlossenen Anschluss als Bildschirm einrichten (Start und Anstecken, D-046).
/// Nicht verbunden oder ohne Modi: nichts zu tun.
fn add_connector(
    b: &mut DrmBackend,
    state: &mut Nocta,
    conn: connector::Handle,
    x: i32,
) -> Result<Option<Output>, Box<dyn std::error::Error>> {
    let info = b.drm.get_connector(conn, false).map_err(|e| fail("Anschluss lesen", e))?;
    if info.state() != connector::State::Connected || info.modes().is_empty() || b.surfaces.iter().any(|s| s.conn == conn) {
        return Ok(None);
    }
    let res = b.drm.resource_handles().map_err(|e| fail("DRM-Ressourcen", e))?;
    let used: Vec<crtc::Handle> = b.surfaces.iter().map(|s| s.crtc).collect();
    let crtc = info
        .encoders()
        .iter()
        .filter_map(|e| b.drm.get_encoder(*e).ok())
        .flat_map(|enc| res.filter_crtcs(enc.possible_crtcs()))
        .find(|c| !used.contains(c))
        .ok_or("kein freier CRTC")?;
    let mode = best_mode(info.modes());
    let name = connector_name(&info);
    let (pw, ph) = info.size().unwrap_or((0, 0));
    let output = Output::new(
        name.clone(),
        PhysicalProperties { size: (pw as i32, ph as i32).into(), subpixel: Subpixel::Unknown, make: "Nocta".into(), model: name.clone() },
    );
    let wl_mode = WlMode::from(mode);
    let global = crate::hotplug::show_global(&state.display_handle, &output);
    output.change_current_state(Some(wl_mode), Some(Transform::Normal), crate::display::initial(&name), Some((x, 0).into()));
    for m in info.modes() {
        output.add_mode(WlMode::from(*m));
    }
    output.set_preferred(wl_mode);
    let surface = match b.drm.create_surface(crtc, mode, &[conn]) {
        Ok(s) => s,
        Err(e) => {
            state.retire_global(&output, global);
            return Err(fail("DRM-Oberfläche", e));
        }
    };
    let allocator = GbmAllocator::new(b.gbm.clone(), GbmBufferFlags::RENDERING | GbmBufferFlags::SCANOUT);
    let exporter = GbmFramebufferExporter::new(b.gbm.clone(), Some(b.node));
    let primary_only = b.primary_only;
    let planes = b.drm.planes(&crtc).ok().map(|mut p| {
        if primary_only {
            p.overlay.clear();
            p.cursor.clear();
        }
        p
    });
    let render_formats = b.renderer.egl_context().dmabuf_render_formats().clone();
    let compositor = match DrmCompositor::new(
        &output,
        surface,
        planes,
        allocator,
        exporter,
        COLOR_FORMATS,
        render_formats,
        b.drm.cursor_size(),
        Some(b.gbm.clone()),
    ) {
        Ok(c) => c,
        Err(e) => {
            state.retire_global(&output, global);
            return Err(fail("DRM-Compositor", e));
        }
    };
    state.space.map_output(&output, (x, 0));
    tracing::info!(output = %name, mode = ?wl_mode, "Bildschirm eingerichtet");
    b.surfaces.push(Surface {
        crtc,
        output: output.clone(),
        compositor,
        pending: None,
        kicked: Instant::now(),
        pacer: Default::default(),
        presented: 0,
        modes: info.modes().to_vec(),
        conn,
        global: Some(global),
        mirror_texture: None,
        direct: false,
        advised: None,
    });
    Ok(Some(output))
}

/// Bildschirme an Anschlüsse und Modus (projection.rs) angleichen: bei einer udev-Meldung, nach
/// einem Sitzungswechsel und beim Umschalten mit Super+P.
///
/// Reihenfolge: abgezogene geben ihren CRTC frei, dann neue einschalten, erst danach die übrigen
/// abmelden. So haben Fenster immer einen Bildschirm, auf den sie umziehen können.
pub fn rescan_connectors(state: &mut Nocta) {
    use crate::projection::Role;
    let Backend::Drm(b) = &state.backend else { return };
    let conns = connected_connectors(b);
    let names: Vec<String> = conns.iter().map(|(_, n)| n.clone()).collect();
    crate::projection::before_sync(state, &names);
    let Backend::Drm(mut b) = std::mem::replace(&mut state.backend, Backend::None) else { return };
    let mut removed = Vec::new();
    // Abgezogen. Ist gar kein Bildschirm mehr da, die alten behalten (sonst gäbe es keinen Ort
    // für Fenster)
    if !conns.is_empty() {
        let (keep, gone): (Vec<_>, Vec<_>) = b.surfaces.drain(..).partition(|s| conns.iter().any(|(c, _)| *c == s.conn));
        b.surfaces = keep;
        // DrmCompositor fällt hier weg und gibt den CRTC frei
        removed.extend(gone.into_iter().map(|s| (s.output, s.global)));
    }
    let mut added = Vec::new();
    for (conn, name) in &conns {
        let role = state.projection.role(name, &names);
        if let Some(s) = b.surfaces.iter_mut().find(|s| s.conn == *conn) {
            if role == Role::On && s.mirror() {
                s.global = Some(state.unmirror_output(&s.output));
                s.mirror_texture = None;
                added.push(s.output.clone());
            }
            continue;
        }
        if role == Role::Off {
            continue;
        }
        let x = state.right_edge();
        match add_connector(&mut b, state, *conn, x) {
            Ok(Some(o)) => added.push(o),
            Ok(None) => {}
            Err(e) => tracing::warn!(?conn, "Bildschirm nicht eingerichtet: {e}"),
        }
    }
    // Ausschalten nur, wenn danach noch ein eigener Bildschirm an ist
    let role = |s: &Surface| state.projection.role(&s.output.name(), &names);
    if b.surfaces.iter().any(|s| !s.mirror() && role(s) == Role::On) {
        let (keep, off): (Vec<_>, Vec<_>) = b.surfaces.drain(..).partition(|s| role(s) != Role::Off);
        b.surfaces = keep;
        removed.extend(off.into_iter().map(|s| (s.output, s.global)));
        for s in b.surfaces.iter_mut().filter(|s| role(s) == Role::Mirror) {
            if let Some(g) = s.global.take() {
                let own = crate::hotplug::unbound_copy(&s.output);
                s.compositor.set_output_mode_source((&own).into());
                removed.push((std::mem::replace(&mut s.output, own), Some(g)));
            }
        }
    }
    state.backend = Backend::Drm(b);
    for (o, global) in removed {
        if let Some(g) = global {
            state.output_removed(&o);
            state.retire_global(&o, g);
        }
    }
    for o in added {
        if state.projection.role(&o.name(), &names) == Role::On {
            state.output_added(&o);
        }
    }
    crate::projection::after_sync(state, &names);
    // Neue Anschlüsse haben noch keine Gamma-Rampe
    crate::night::reapply(state);
    state.needs_redraw = true;
}

/// Leerlauf (idle.rs): alle Bildschirme aus (DPMS aus, Ebenen leer). Ohne DRM nichts zu tun.
/// Lehnt der Treiber es ab, versucht es `idle_tick` erneut (`idle.off_failed`).
pub fn screens_off(state: &mut Nocta) {
    let mut failed = false;
    if let Backend::Drm(b) = &mut state.backend {
        for s in b.surfaces.iter_mut() {
            if let Err(e) = s.compositor.clear() {
                failed = true;
                if !state.idle.off_failed {
                    tracing::warn!("Bildschirm ausschalten, nächster Versuch folgt: {e}");
                }
            } else {
                s.pending = None;
            }
        }
    }
    state.idle.off_failed = failed;
}

/// Bildschirme wieder an: der nächste queue_frame schaltet sie ein, Zustand neu aufbauen.
pub fn screens_on(state: &mut Nocta) {
    if let Backend::Drm(b) = &mut state.backend {
        for s in b.surfaces.iter_mut() {
            if let Err(e) = s.compositor.reset_state() {
                tracing::warn!("Bildschirm einschalten: {e}");
            }
            s.pending = None;
        }
    }
}

fn render_all(state: &mut Nocta) {
    if state.idle.screen_off {
        return;
    }
    let crtcs: Vec<crtc::Handle> = match &state.backend {
        Backend::Drm(b) => b.surfaces.iter().filter(|s| s.pending.is_none()).map(|s| s.crtc).collect(),
        _ => return,
    };
    // Vor dem Zeichnen zurücksetzen: schlägt ein Bild fehl, bleibt der neue Wunsch bestehen
    state.needs_redraw = false;
    for c in crtcs {
        render_crtc(state, c);
    }
    state.tick_animations();
}

/// Nach einer Eingabe den Bildschirm unter dem Zeiger sofort zeichnen, statt bis zu 16 ms auf den
/// Taktgeber zu warten: sonst liefe der Zeiger auf einem 144-Hz-Bildschirm nur mit 60 Hz.
/// Höchstens alle 4 ms und nie, solange noch ein Bild auf VBlank wartet; `needs_redraw` bleibt
/// für die übrigen Bildschirme stehen.
fn kick_pointer(state: &mut Nocta) {
    if !state.needs_redraw || state.idle.screen_off {
        return;
    }
    let output = state.output_at(state.pointer_location);
    let now = Instant::now();
    let crtc = match (&mut state.backend, output) {
        (Backend::Drm(b), Some(o)) => b
            .surfaces
            .iter_mut()
            .find(|s| s.output == o && s.pending.is_none() && now.duration_since(s.kicked) >= Duration::from_millis(4))
            .map(|s| {
                s.kicked = now;
                s.crtc
            }),
        _ => None,
    };
    if let Some(c) = crtc {
        render_crtc(state, c);
    }
}

/// Eine App auf `output` hat ein neues Bild geliefert: gleich nach dem Bedienen der Clients zeichnen,
/// statt bis zu 16 ms auf den Taktgeber zu warten (pacing.rs, D-137).
pub fn kick_commit(state: &mut Nocta, output: &Output) {
    if !matches!(state.backend, Backend::Drm(_)) || state.commit_kicks.contains(output) {
        return;
    }
    state.commit_kicks.push(output.clone());
    if state.commit_kicks.len() == 1 {
        state.loop_handle.insert_idle(|state| {
            for o in std::mem::take(&mut state.commit_kicks) {
                render_commit(state, &o);
            }
        });
    }
}

fn render_commit(state: &mut Nocta, output: &Output) {
    use crate::pacing::When;
    if state.idle.screen_off {
        return;
    }
    let primary = state.primary_output().is_some_and(|p| p == *output);
    let now = Instant::now();
    let Backend::Drm(b) = &mut state.backend else { return };
    let mut due = Vec::new();
    // Duplizierte Bildschirme zeigen den Hauptbildschirm und ziehen mit
    for s in b.surfaces.iter_mut().filter(|s| s.pending.is_none() && (s.output == *output || (primary && s.mirror()))) {
        match s.pacer.on_commit(now) {
            When::Now => due.push(s.crtc),
            When::In(d) => {
                let crtc = s.crtc;
                let r = state.loop_handle.insert_source(Timer::from_duration(d), move |_, _, state: &mut Nocta| {
                    if let Backend::Drm(b) = &mut state.backend {
                        if let Some(s) = b.surfaces.iter_mut().find(|s| s.crtc == crtc) {
                            s.pacer.render_timer_fired();
                        }
                    }
                    if !state.idle.screen_off {
                        render_crtc(state, crtc);
                    }
                    TimeoutAction::Drop
                });
                if r.is_err() {
                    s.pacer.render_timer_fired(); // ohne Wecker zeichnet der Taktgeber
                }
            }
            When::Waiting => {}
        }
    }
    for crtc in due {
        render_crtc(state, crtc);
    }
}

/// Frame-Callbacks nach einem Bild: sofort, wenn es an die Hardware ging, sonst höchstens einmal je
/// Bildwechsel (ein Bild ohne Änderung löst keinen VBlank aus, der bremsen würde).
fn pace_frames(state: &mut Nocta, crtc: crtc::Handle, output: &Output, shown: bool) {
    use crate::pacing::{refresh_interval, When};
    let Backend::Drm(b) = &mut state.backend else { return };
    let Some(s) = b.surfaces.iter_mut().find(|s| s.crtc == crtc) else { return };
    match s.pacer.on_render(Instant::now(), shown, refresh_interval(output)) {
        When::Now => render::send_frames(state, output),
        When::Waiting => {}
        When::In(d) => {
            let r = state.loop_handle.insert_source(Timer::from_duration(d), move |_, _, state: &mut Nocta| {
                let Backend::Drm(b) = &mut state.backend else { return TimeoutAction::Drop };
                let Some(s) = b.surfaces.iter_mut().find(|s| s.crtc == crtc) else { return TimeoutAction::Drop };
                s.pacer.callback_timer_fired(Instant::now());
                let output = s.output.clone();
                if !s.mirror() && !state.idle.screen_off {
                    render::send_frames(state, &output);
                }
                TimeoutAction::Drop
            });
            if r.is_err() {
                s.pacer.callback_timer_fired(Instant::now());
                render::send_frames(state, output);
            }
        }
    }
}

/// Bleibt die VBlank-Meldung zu einem übergebenen Bild aus (Treiber, Moduswechsel), würde dieser
/// Bildschirm nie wieder gezeichnet. Nach einer Sekunde gilt das Bild als angezeigt.
fn recover_lost_vblank(state: &mut Nocta) {
    let Backend::Drm(b) = &mut state.backend else { return };
    if !b.session.is_active() {
        return;
    }
    for s in b.surfaces.iter_mut() {
        if s.pending.is_some_and(|t| t.elapsed() > Duration::from_secs(1)) {
            crate::watchdog::note("VBlank fehlt", 1000, &s.output.name());
            s.pending = None;
            if let Err(e) = s.compositor.frame_submitted() {
                tracing::warn!("frame_submitted: {e}");
            }
            state.needs_redraw = true;
        }
    }
}

fn render_crtc(state: &mut Nocta, crtc: crtc::Handle) {
    let Backend::Drm(mut b) = std::mem::replace(&mut state.backend, Backend::None) else {
        return;
    };
    if !b.session.is_active() {
        state.backend = Backend::Drm(b);
        return;
    }
    let DrmBackend { renderer, surfaces, scanout, feedback, node, .. } = &mut *b;
    if let Some(s) = surfaces.iter_mut().find(|s| s.crtc == crtc && s.pending.is_none()) {
        let mut elements: Vec<NoctaElement<GlesRenderer>> = Vec::new();
        // Zeiger obenauf (eigener Pfeil, beim Schütteln vergrößert) und Strg-Tropfen
        // (pointer_fx.rs); Client-Cursor folgen – KI-DRM-003
        let mirror = s.mirror();
        let source = if mirror { state.primary_output() } else { Some(s.output.clone()) };
        {
            let _w = crate::watchdog::enter(crate::watchdog::Stage::Elements);
            if let Some(source) = &source {
                elements.extend(crate::mirror::source_elements(renderer, state, source, true));
            }
            if let (true, Some(source)) = (mirror, &source) {
                let sizes = crate::mirror::upright(source).zip(crate::mirror::upright(&s.output));
                let scale = source.current_scale().fractional_scale();
                elements = sizes
                    .and_then(|(from, to)| crate::mirror::gles_elements(renderer, &mut s.mirror_texture, &elements, from, scale, to))
                    .into_iter()
                    .collect();
            }
        }
        let game = if mirror || !*scanout { None } else { state.covered.borrow().get(&s.output.name()).cloned() };
        advise_formats(s, game.as_ref(), feedback.as_ref(), node, renderer);
        let clear = if mirror { [0.0, 0.0, 0.0, 1.0] } else { render::clear_color() };
        let rendered = {
            let _w = crate::watchdog::enter(crate::watchdog::Stage::RenderFrame);
            s.compositor.render_frame(renderer, &elements, clear, frame_flags(game.is_some()))
        };
        let mut shown = false;
        match rendered {
            Ok(result) => {
                let direct = matches!(result.primary_element, PrimaryPlaneElement::Element(_));
                if !result.is_empty {
                    if std::mem::replace(&mut s.direct, direct) != direct {
                        tracing::info!(output = %s.output.name(), direct, "Vollbild direkt auf den Bildschirm");
                    }
                    let _w = crate::watchdog::enter(crate::watchdog::Stage::QueueFrame);
                    match s.compositor.queue_frame(()) {
                        Ok(()) => {
                            s.pending = Some(Instant::now());
                            shown = true;
                        }
                        // Nicht angenommen: gleich noch einmal, sonst stünde das Bild bis zur nächsten Änderung
                        Err(e) => {
                            crate::watchdog::note("queue_frame", 0, &e.to_string());
                            if direct {
                                tracing::warn!("Direkte Ausgabe abgelehnt, für diese Sitzung aus");
                                *scanout = false;
                            }
                            state.needs_redraw = true;
                        }
                    }
                }
            }
            Err(e) => {
                crate::watchdog::note("render_frame", 0, &e.to_string());
                state.needs_redraw = true;
            }
        }
        let output = s.output.clone();
        state.backend = Backend::Drm(b);
        if mirror {
            return; // Apps und Sperre richten sich nach dem Hauptbildschirm
        }
        state.lock_frame_rendered(&output);
        pace_frames(state, crtc, &output, shown);
        return;
    }
    state.backend = Backend::Drm(b);
}

/// Sollen Vollbilder direkt auf den Bildschirm? `NOCTA_SCANOUT=on|off` entscheidet, sonst der Treiber.
///
/// Bei NVIDIA vorerst nicht: Auf RTX-50-Karten frieren Spiele sekundenlang ein, und Nutzer von KDE
/// und GNOME berichten von deutlich weniger Aussetzern ohne direkte Ausgabe
/// (https://github.com/NVIDIA/open-gpu-kernel-modules/issues/880, KI-PERF-001).
fn scanout_wanted(driver: &str, choice: Option<&str>) -> bool {
    match choice {
        Some("on") => true,
        Some("off") => false,
        _ => !driver.starts_with("nvidia"),
    }
}

/// Welche Ebenen des Bildschirms ein Bild nutzen darf. Zusatzebenen (Overlay) bleiben außen vor:
/// Sie kosten bei jeder Änderung Proben beim Treiber und bringen auf dem Desktop aus Glas nichts.
/// Ein Vollbild darf die Hauptebene in jedem Format übernehmen, das der Bildschirm lesen kann;
/// Spiele liefern meist eines ohne Transparenz, Noctas eigene Puffer haben welche.
fn frame_flags(fullscreen: bool) -> FrameFlags {
    let mut f = FrameFlags::ALLOW_CURSOR_PLANE_SCANOUT;
    if fullscreen {
        f |= FrameFlags::ALLOW_PRIMARY_PLANE_SCANOUT | FrameFlags::ALLOW_PRIMARY_PLANE_SCANOUT_ANY;
    }
    f
}

/// Einem neuen Vollbild die Pufferformate empfehlen, die dieser Bildschirm direkt anzeigen kann,
/// und dem vorigen wieder die allgemeinen.
fn advise_formats(
    s: &mut Surface,
    game: Option<&smithay::desktop::Window>,
    general: Option<&DmabufFeedback>,
    node: &DrmNode,
    renderer: &GlesRenderer,
) {
    if s.advised.as_ref() == game {
        return;
    }
    let Some(general) = general else { return };
    let send = |w: &smithay::desktop::Window, f: &DmabufFeedback| {
        w.send_dmabuf_feedback(&s.output, |_, _| Some(s.output.clone()), |_, _| f);
    };
    if let Some(old) = &s.advised {
        send(old, general);
    }
    if let Some(new) = game {
        match scanout_feedback(&s.compositor, node, renderer) {
            Ok(f) => send(new, &f),
            Err(e) => tracing::warn!("Formate für direkte Ausgabe nicht ermittelbar: {e}"),
        }
    }
    s.advised = game.cloned();
}

fn scanout_feedback(c: &Compositor, node: &DrmNode, renderer: &GlesRenderer) -> std::io::Result<DmabufFeedback> {
    use smithay::backend::drm::NodeType;
    use smithay::backend::renderer::ImportDma;
    use smithay::reexports::wayland_protocols::wp::linux_dmabuf::zv1::server::zwp_linux_dmabuf_feedback_v1::TrancheFlags;
    let formats = renderer.dmabuf_formats();
    // Nur, was Nocta im Zweifel auch selbst zeichnen kann (Menü über dem Spiel, Bildschirmfoto)
    let direct: Vec<_> = c.surface().plane_info().formats.iter().filter(|f| formats.contains(f)).copied().collect();
    let render_node = node.node_with_type(NodeType::Render).and_then(Result::ok).unwrap_or(*node);
    DmabufFeedbackBuilder::new(render_node.dev_id(), formats)
        .add_preference_tranche(node.dev_id(), Some(TrancheFlags::Scanout), direct)
        .build()
}

/// Modi eines Bildschirms (Auflösung + Bildwiederholrate)
pub fn modes(b: &DrmBackend, output: &Output) -> Vec<WlMode> {
    b.surfaces.iter().find(|s| &s.output == output).map(|s| s.modes.iter().map(|m| WlMode::from(*m)).collect()).unwrap_or_default()
}

/// Modus wechseln: Der DRM-Compositor setzt ihn mit dem nächsten Bild (atomarer Modeset).
pub fn set_mode(b: &mut DrmBackend, output: &Output, mode: WlMode) -> Result<(), String> {
    let s = b.surfaces.iter_mut().find(|s| &s.output == output).ok_or("Bildschirm unbekannt")?;
    let m = *s.modes.iter().find(|m| WlMode::from(**m) == mode).ok_or("Modus wird vom Bildschirm nicht angeboten")?;
    s.compositor.use_mode(m).map_err(|e| format!("Modus nicht setzbar: {e}"))?;
    tracing::info!(output = %output.name(), ?mode, "Bildschirmmodus gewechselt");
    Ok(())
}

/// Hat mindestens ein CRTC eine Gamma-Tabelle? (Nachtlicht)
pub fn gamma_supported(b: &DrmBackend) -> bool {
    b.surfaces.iter().any(|s| b.drm.get_crtc(s.crtc).is_ok_and(|c| c.gamma_length() > 1))
}

/// Gamma-Rampe für eine Farbtemperatur auf alle Bildschirme setzen (night.rs)
pub fn set_gamma(b: &mut DrmBackend, kelvin: f32) -> Result<(), String> {
    for s in &b.surfaces {
        let len = b.drm.get_crtc(s.crtc).map_err(|e| e.to_string())?.gamma_length() as usize;
        if len < 2 {
            continue;
        }
        let [r, g, bl] = crate::night::ramp(kelvin, len);
        b.drm.set_gamma(s.crtc, &r, &g, &bl).map_err(|e| format!("{}: {e}", s.output.name()))?;
    }
    Ok(())
}

/// VRR-Fähigkeit: "supported", "modeset" (Umschalten braucht einen Modeset) oder "unsupported"
pub fn vrr_support(b: &DrmBackend, output: &Output) -> &'static str {
    use smithay::backend::drm::VrrSupport;
    match b.surfaces.iter().find(|s| &s.output == output).map(|s| s.compositor.vrr_supported(s.conn)) {
        Some(Ok(VrrSupport::Supported)) => "supported",
        Some(Ok(VrrSupport::RequiresModeset)) => "modeset",
        _ => "unsupported",
    }
}

pub fn vrr_enabled(b: &DrmBackend, output: &Output) -> bool {
    b.surfaces.iter().find(|s| &s.output == output).is_some_and(|s| s.compositor.vrr_enabled())
}

pub fn set_vrr(b: &mut DrmBackend, output: &Output, on: bool) -> Result<(), String> {
    if on && vrr_support(b, output) == "unsupported" {
        return Err(format!("{} unterstützt keine variable Bildwiederholrate", output.name()));
    }
    let s = b.surfaces.iter_mut().find(|s| &s.output == output).ok_or("Bildschirm unbekannt")?;
    s.compositor.use_vrr(on).map_err(|e| format!("VRR nicht setzbar: {e}"))
}

/// Kernel-Treiber und OpenGL-Renderer, z. B. („nvidia-drm“, „NVIDIA GeForce RTX …“): zeigt, ob die
/// Grafikkarte zeichnet oder Mesa in Software (llvmpipe).
pub fn graphics(b: &mut DrmBackend) -> (String, String) {
    let driver = b.drm.get_driver().map(|d| d.name().to_string_lossy().into_owned()).unwrap_or_default();
    let gl = b.renderer.with_context(|gl| {
        // SAFETY: Kontext ist aktiv; glGetString liefert NULL oder einen statischen C-String.
        unsafe {
            let p = gl.GetString(smithay::backend::renderer::gles::ffi::RENDERER);
            if p.is_null() {
                String::new()
            } else {
                std::ffi::CStr::from_ptr(p.cast()).to_string_lossy().into_owned()
            }
        }
    });
    (driver, gl.unwrap_or_default())
}

/// Für IPC/Tests: Kurzbeschreibung der DRM-Bildschirme.
pub fn describe(b: &DrmBackend) -> Vec<serde_json::Value> {
    b.surfaces
        .iter()
        .map(|s| {
            let m = s.output.current_mode();
            serde_json::json!({"name": s.output.name(), "width": m.map(|m| m.size.w), "height": m.map(|m| m.size.h),
                "refresh_mhz": m.map(|m| m.refresh), "presented": s.presented, "gpu": b.node.to_string()})
        })
        .collect()
}

/// Bildschirminhalt des ersten DRM-Bildschirms als RGBA8 (ohne Zeiger) – über dieselbe
/// Offscreen-Auslesung wie das Glas. Für IPC `screenshot` und den VM-Test.
pub fn capture(state: &mut Nocta) -> Result<(u32, u32, Vec<u8>), String> {
    let (w, h, bgra) = capture_output(state, None)?;
    Ok((w, h, bgra.chunks_exact(4).flat_map(|p| [p[2], p[1], p[0], p[3]]).collect()))
}

/// Bildinhalt eines Bildschirms (ohne: des ersten) in Gerätepixeln als B, G, R, A (wie
/// ARGB8888/XRGB8888 im Speicher). Für Screenshots und Bildschirmfreigabe (screencopy.rs).
pub fn capture_output(state: &mut Nocta, output: Option<&Output>) -> Result<(u32, u32, Vec<u8>), String> {
    let Backend::Drm(mut b) = std::mem::replace(&mut state.backend, Backend::None) else {
        return Err("kein DRM-Backend".into());
    };
    let _w = crate::watchdog::enter(crate::watchdog::Stage::Capture);
    let result = (|| {
        let output = match output {
            Some(o) => o.clone(),
            None => b.surfaces.first().map(|s| s.output.clone()).ok_or("kein Bildschirm")?,
        };
        // Gedrehter Bildschirm: aufrecht zeichnen, dann in die Ausrichtung des Modus drehen
        let (size, px) = crate::freeze::capture_upright(&mut b.renderer, state, &output).ok_or("Auslesen fehlgeschlagen")?;
        let (w, h, bgra) = crate::freeze::to_mode_orientation(px, size, output.current_transform());
        Ok((w as u32, h as u32, bgra))
    })();
    state.backend = Backend::Drm(b);
    result
}

impl DrmBackend {
    /// Einen App-Puffer (dmabuf) probeweise importieren: Erfolg = die GPU kann ihn darstellen.
    pub fn import_dmabuf(&mut self, dmabuf: &smithay::backend::allocator::dmabuf::Dmabuf) -> bool {
        use smithay::backend::renderer::ImportDma;
        let ok = self.renderer.import_dmabuf(dmabuf, None).is_ok();
        if ok {
            // Herkunft vermerken: Ohne sie gibt Smithay den Puffer nie direkt an den Bildschirm
            dmabuf.set_node(self.node);
        }
        ok
    }
}

/// Startmodus eines Bildschirms ohne gespeicherte Einstellung: die bevorzugte (native) Auflösung
/// mit der höchsten Bildrate, die der Bildschirm dafür anbietet. Breitbild- und Gaming-Monitore
/// melden als „bevorzugt“ oft nur 60 Hz, obwohl 144 Hz oder mehr gehen. Zeilensprung nie.
pub fn best_mode(modes: &[smithay::reexports::drm::control::Mode]) -> smithay::reexports::drm::control::Mode {
    let preferred = modes.iter().find(|m| m.mode_type().contains(ModeTypeFlags::PREFERRED)).copied().unwrap_or(modes[0]);
    let interlaced =
        |m: &smithay::reexports::drm::control::Mode| m.flags().contains(smithay::reexports::drm::control::ModeFlags::INTERLACE);
    modes.iter().filter(|m| m.size() == preferred.size() && !interlaced(m)).max_by_key(|m| m.vrefresh()).copied().unwrap_or(preferred)
}

#[cfg(test)]
mod tests {
    use super::scanout_wanted;

    #[test]
    fn scanout_is_off_on_nvidia_unless_asked_for() {
        assert!(!scanout_wanted("nvidia-drm", None));
        assert!(scanout_wanted("nvidia-drm", Some("on")));
        assert!(scanout_wanted("i915", None) && scanout_wanted("amdgpu", None));
        assert!(!scanout_wanted("i915", Some("off")));
    }
}
