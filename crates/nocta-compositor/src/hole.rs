//! Schließen „wie ein Tuch, das man in der Mitte durch ein Loch zieht“: Kein sichtbares Loch,
//! nur der Sog einer Singularität. Das Standbild des Fensters bleibt eine zusammenhängende
//! Fläche; die Mitte verschwindet zuerst, von dort laufen unregelmäßige strahlenförmige Falten
//! nach außen (das Tuch rafft sich, weil der Umfang schrumpft), dazu feines Knüllen. Ränder und
//! Ecken werden nachgezogen, runden sich nach innen und kommen zuletzt an. Inhalt und Rahmen
//! verformen sich mit den Falten, mit Licht und Schatten darauf.
//!
//! Umgesetzt als Verzerrung auf der CPU: Für jedes Zielpixel wird über eine stetige, umkehrbare
//! Abbildung die Quellstelle im Standbild berechnet und bilinear abgetastet. Dadurch gibt es
//! keine Kacheln, keine Risse und keine Kanten, und der Weg ist auf jedem Renderer gleich
//! (GLES und Pixman-Rückfall). Gegen Flimmern beim Verkleinern wird aus einer Mip-Kette
//! abgetastet; die Zielauflösung folgt einem Pixelbudget und die Arbeit verteilt sich auf bis
//! zu vier Threads, damit es auch auf schwacher Hardware flüssig bleibt.

use std::f32::consts::PI;

/// Höchstzahl Zielpixel je Bild (darüber wird das Ergebnis mit geringerer Auflösung gerechnet
/// und hochskaliert gezeichnet; beim Schrumpfen fällt das nicht auf).
pub const PIXEL_BUDGET: usize = 380_000;

/// Abstand der Gitterpunkte, an denen die Abbildung genau gerechnet wird (Zielpixel)
const GRID: usize = 4;

/// Ergebnis eines Bildes: ARGB8888 (vormultipliziert), Größe und Lage in Quellpixeln.
pub struct Warped {
    pub pixels: Vec<u8>,
    pub size: (i32, i32),
    /// Linke obere Ecke der Zielfläche in Quellpixeln (relativ zur Ecke des Standbilds)
    pub origin: (f32, f32),
    /// Quellpixel je Zielpixel (≥ 1; 1 = volle Auflösung)
    pub step: f32,
}

/// Ein Mip-Level: vormultiplizierte Kanäle als f32 (B, G, R, A).
struct Level {
    w: i32,
    h: i32,
    px: Vec<[f32; 4]>,
}

/// Mip-Kette eines Standbilds (Level 0 = Original).
pub struct Mips {
    levels: Vec<Level>,
}

impl Mips {
    pub fn new(src: &[u8], w: i32, h: i32) -> Mips {
        let mut px = Vec::with_capacity((w * h) as usize);
        for p in src.chunks_exact(4).take((w * h) as usize) {
            px.push([p[0] as f32, p[1] as f32, p[2] as f32, p[3] as f32]);
        }
        let mut levels = vec![Level { w, h, px }];
        while levels.len() < 7 {
            let l = levels.last().unwrap();
            if l.w < 8 || l.h < 8 {
                break;
            }
            let (nw, nh) = (l.w / 2, l.h / 2);
            let mut np = Vec::with_capacity((nw * nh) as usize);
            for y in 0..nh {
                for x in 0..nw {
                    let mut acc = [0.0f32; 4];
                    for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                        let p = l.px[((2 * y + dy) * l.w + 2 * x + dx) as usize];
                        for c in 0..4 {
                            acc[c] += p[c] * 0.25;
                        }
                    }
                    np.push(acc);
                }
            }
            levels.push(Level { w: nw, h: nh, px: np });
        }
        Mips { levels }
    }

    /// Bilinear an (x, y) in Pixeln von Level 0 abtasten; außerhalb ist alles durchsichtig,
    /// so entsteht am Rand von selbst eine weiche Kante.
    fn sample(&self, level: usize, x: f32, y: f32) -> [f32; 4] {
        let l = &self.levels[level.min(self.levels.len() - 1)];
        let k = (l.w as f32) / (self.levels[0].w as f32);
        let (fx, fy) = (x * k - 0.5, y * k - 0.5);
        let (x0, y0) = (fx.floor(), fy.floor());
        let (tx, ty) = (fx - x0, fy - y0);
        let (x0, y0) = (x0 as i32, y0 as i32);
        let get = |xx: i32, yy: i32| -> [f32; 4] {
            if xx < 0 || yy < 0 || xx >= l.w || yy >= l.h {
                [0.0; 4]
            } else {
                l.px[(yy * l.w + xx) as usize]
            }
        };
        let (a, b, c, d) = (get(x0, y0), get(x0 + 1, y0), get(x0, y0 + 1), get(x0 + 1, y0 + 1));
        let mut out = [0.0f32; 4];
        for i in 0..4 {
            let top = a[i] + (b[i] - a[i]) * tx;
            let bot = c[i] + (d[i] - c[i]) * tx;
            out[i] = top + (bot - top) * ty;
        }
        out
    }
}

fn smoothstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn hash(ix: i32, iy: i32) -> f32 {
    let mut h = (ix as u32).wrapping_mul(0x8DA6_B343) ^ (iy as u32).wrapping_mul(0xD816_3841);
    h ^= h >> 13;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 16;
    (h & 0xFFFF) as f32 / 65535.0
}

/// Glattes Wertrauschen (0..1)
fn value_noise(x: f32, y: f32) -> f32 {
    let (ix, iy) = (x.floor() as i32, y.floor() as i32);
    let (fx, fy) = (x - x.floor(), y - y.floor());
    let (ux, uy) = (fx * fx * (3.0 - 2.0 * fx), fy * fy * (3.0 - 2.0 * fy));
    let a = hash(ix, iy);
    let b = hash(ix + 1, iy);
    let c = hash(ix, iy + 1);
    let d = hash(ix + 1, iy + 1);
    let top = a + (b - a) * ux;
    let bot = c + (d - c) * ux;
    top + (bot - top) * uy
}

/// Höhe der Knitterfläche: zwei Oktaven, „gratig“ (scharfe Falten statt Hügel).
fn crease_height(x: f32, y: f32) -> f32 {
    let n = value_noise(x, y) * 0.65 + value_noise(x * 2.1 + 17.3, y * 2.1 - 4.7) * 0.35;
    1.0 - (2.0 * n - 1.0).abs()
}

/// Verlauf der Animation bei `t` (0..1).
#[derive(Clone, Copy, Debug)]
pub struct Params {
    /// Knittern 0..1 (setzt sofort ein)
    pub crumple: f32,
    /// Sog 0..1 (Schrumpfen, Trichter)
    pub pull: f32,
    /// Raffen in strahlenförmige Falten 0..1
    pub pleat: f32,
    /// Radius der noch sichtbaren Scheibe relativ zur halben Diagonale
    pub scale: f32,
    /// Deckkraft (nur ganz am Ende)
    pub alpha: f32,
}

pub fn params(t: f32) -> Params {
    let t = t.clamp(0.0, 1.0);
    let crumple = smoothstep(0.0, 0.4, t);
    let pull = smoothstep(0.04, 1.0, t);
    let pleat = smoothstep(0.0, 0.45, t);
    // beschleunigt hinein wie Wasser in den Abfluss
    // erst lange groß und knüllend, dann immer schneller hinein
    let scale = 1.0 - pull.powf(1.7);
    let alpha = 1.0 - smoothstep(0.82, 1.0, t);
    Params { crumple, pull, pleat, scale, alpha }
}

/// Geometrie für ein Standbild der Größe `w`×`h` bei `p`.
struct Geo {
    cx: f32,
    cy: f32,
    r0: f32,
    rs: f32,
    gamma: f32,
    cell: f32,
    amp: f32,
    shade: f32,
    pleat: f32,
    /// Facetten (Papier): Zellgröße in Quellpixeln, Stärke, Verschiebung des Musters
    facet: f32,
    facet_k: f32,
    drift: f32,
    /// Winkel der Ecken (Richtung Mitte → Ecke rechts unten) und wie weit die Ecken schon
    /// zusätzlich zur Mitte gezogen sind (0 = gar nicht, 1 = ganz)
    corner: f32,
    pinch: f32,
}

/// Faktor auf den Außenradius in Richtung `theta`: < 1 nahe den Ecken. So laufen die vier Ecken
/// bis zum Schluss weiter aufeinander zu, statt dass die Form nur noch kleiner wird.
fn corner_k(g: &Geo, theta: f32) -> f32 {
    if g.pinch <= 0.0 {
        return 1.0;
    }
    // Winkelabstand zur nächsten Ecke (Ecken bei ±corner und π ± corner)
    let t = theta.abs();
    let t = if t > PI / 2.0 { PI - t } else { t };
    let d = (t - g.corner).abs();
    let wdt = 0.85 * g.corner.min(PI / 2.0 - g.corner).max(0.35);
    let wgt = if d >= wdt { 0.0 } else { (d / wdt * PI / 2.0).cos().powi(2) };
    1.0 - g.pinch * wgt
}

/// Anzahl der Hauptfalten rundherum
const PLEATS: f32 = 11.0;

/// Unregelmäßiger Faltenwinkel: Falten sind unterschiedlich breit und laufen nicht exakt radial
fn pleat_angle(theta: f32, rho: f32) -> f32 {
    // Rauschen muss bei θ = ±π zusammenpassen: Kreis im Rauschraum statt Gerade
    let (cs, sn) = theta.sin_cos();
    let wobble = value_noise(cs * 2.3 + 5.0, sn * 2.3 + 5.0) - 0.5;
    PLEATS * theta + 2.2 * wobble + 1.4 * rho
}

fn geo(w: i32, h: i32, p: &Params) -> Geo {
    let (wf, hf) = (w as f32, h as f32);
    let r0 = (wf * wf + hf * hf).sqrt() / 2.0;
    Geo {
        cx: wf / 2.0,
        cy: hf / 2.0,
        r0,
        rs: (r0 * p.scale).max(1e-3),
        // < 1: Die Mitte wird zuerst verschluckt, der Rand folgt (Trichter)
        gamma: 1.0 / (1.0 + 1.3 * p.pull),
        // Knüllfalten werden mit dem Sog immer dichter und tiefer (bis zum kleinen Knäuel)
        cell: (r0 / (5.0 + 7.0 * p.pull)).max(6.0),
        amp: 0.03 * r0 * p.crumple * (1.0 + 0.7 * p.pull),
        shade: 0.45 * p.crumple,
        pleat: p.pleat,
        // Facetten auf dem Bildschirm (gerade Kanten wie bei Papier), schrumpfen mit dem Tuch,
        // werden dabei dichter, aber nie kleiner als ~14 Pixel (sonst rauscht es nur noch)
        facet: (r0 * p.scale / (2.6 + 4.5 * p.pull)).max(14.0),
        facet_k: p.crumple * (0.3 + 0.25 * p.pull),
        drift: 2.5 * p.pull,
        corner: hf.atan2(wf),
        pinch: 0.97 * smoothstep(0.12, 1.0, p.pull),
    }
}

/// Vorwärtsabbildung (ohne Knittern) eines Quellpunkts, nur für den Begrenzungsrahmen.
fn forward(g: &Geo, sx: f32, sy: f32) -> (f32, f32) {
    let (dx, dy) = (sx - g.cx, sy - g.cy);
    let rho_s = ((dx * dx + dy * dy).sqrt() / g.r0).min(1.0);
    let rho = rho_s.powf(1.0 / g.gamma);
    let a = dy.atan2(dx);
    let r = rho * g.rs * corner_k(g, a);
    (g.cx + a.cos() * r, g.cy + a.sin() * r)
}

/// Ein Bild der Animation aus der Mip-Kette eines Standbilds (`w`×`h` Pixel).
pub fn warp(mips: &Mips, t: f32) -> Option<Warped> {
    let (w, h) = (mips.levels[0].w, mips.levels[0].h);
    let p = params(t);
    if p.alpha <= 0.002 || p.scale <= 0.002 || w < 2 || h < 2 {
        return None;
    }
    let g = geo(w, h, &p);
    // Begrenzungsrahmen: Rand des Standbilds vorwärts abbilden, Knitter-Versatz als Rand
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    let n = 48;
    for i in 0..=n {
        let f = i as f32 / n as f32;
        for (sx, sy) in [(f * w as f32, 0.0), (f * w as f32, h as f32), (0.0, f * h as f32), (w as f32, f * h as f32)] {
            let (x, y) = forward(&g, sx, sy);
            x0 = x0.min(x);
            y0 = y0.min(y);
            x1 = x1.max(x);
            y1 = y1.max(y);
        }
    }
    let m = g.amp * 2.0 * p.scale + 0.12 * g.rs + 2.0;
    let (x0, y0, x1, y1) = ((x0 - m).floor(), (y0 - m).floor(), (x1 + m).ceil(), (y1 + m).ceil());
    let (bw, bh) = ((x1 - x0).max(1.0), (y1 - y0).max(1.0));
    let step = ((bw * bh) / PIXEL_BUDGET as f32).sqrt().max(1.0);
    let (ow, oh) = ((bw / step).ceil() as i32, (bh / step).ceil() as i32);
    // Mip-Level aus der mittleren Verkleinerung (Zielpixel deckt step/scale Quellpixel)
    let minify = step / p.scale.max(0.02);
    let level = minify.log2().floor().clamp(0.0, 6.0) as usize;
    // Die teure Abbildung (Winkel, Potenzen, Rauschen) nur auf einem groben Gitter rechnen und
    // dazwischen bilinear einsetzen; abgetastet wird trotzdem jedes Pixel einzeln.
    let gw = (ow as usize).div_ceil(GRID) + 1;
    let gh = (oh as usize).div_ceil(GRID) + 1;
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get()).clamp(1, 4);
    let mut grid: Vec<Option<(f32, f32, f32)>> = vec![None; gw * gh];
    let grows = gh.div_ceil(threads);
    std::thread::scope(|s| {
        for (ti, chunk) in grid.chunks_mut(grows * gw).enumerate() {
            let g = &g;
            s.spawn(move || {
                for (j, row) in chunk.chunks_mut(gw).enumerate() {
                    let y = y0 + ((ti * grows + j) * GRID) as f32 * step;
                    for (gx, cell) in row.iter_mut().enumerate() {
                        *cell = map_point(g, &p, x0 + (gx * GRID) as f32 * step, y);
                    }
                }
            });
        }
    });
    let grid = &grid;
    let mut out = vec![0u8; (ow * oh * 4) as usize];
    let rows_per = (oh as usize).div_ceil(threads);
    std::thread::scope(|s| {
        for (ti, chunk) in out.chunks_mut(rows_per * ow as usize * 4).enumerate() {
            let g = &g;
            s.spawn(move || {
                let y_start = ti * rows_per;
                for (ry, row) in chunk.chunks_mut(ow as usize * 4).enumerate() {
                    let yy = y_start + ry;
                    let py = y0 + (yy as f32 + 0.5) * step;
                    let (gy, fy) = (yy / GRID, (yy % GRID) as f32 / GRID as f32 + 0.5 / GRID as f32);
                    for (rx, px) in row.chunks_mut(4).enumerate() {
                        let pxx = x0 + (rx as f32 + 0.5) * step;
                        let (dx, dy) = (pxx - g.cx, py - g.cy);
                        if dx * dx + dy * dy >= g.rs * g.rs {
                            continue;
                        }
                        let (gx, fx) = (rx / GRID, (rx % GRID) as f32 / GRID as f32 + 0.5 / GRID as f32);
                        let at = |i: usize, j: usize| grid[j * gw + i];
                        let m = match (at(gx, gy), at(gx + 1, gy), at(gx, gy + 1), at(gx + 1, gy + 1)) {
                            (Some(a), Some(b), Some(c), Some(d)) => {
                                let l = |u: f32, v: f32, w: f32, z: f32| {
                                    let top = u + (v - u) * fx;
                                    let bot = w + (z - w) * fx;
                                    top + (bot - top) * fy
                                };
                                Some((l(a.0, b.0, c.0, d.0), l(a.1, b.1, c.1, d.1), l(a.2, b.2, c.2, d.2)))
                            }
                            // am Scheibenrand genau rechnen
                            _ => map_point(g, &p, pxx, py),
                        };
                        if let Some(c) = m.and_then(|(sx, sy, li)| finish(mips, g, &p, level, sx, sy, li, dx, dy)) {
                            px.copy_from_slice(&c);
                        }
                    }
                }
            });
        }
    });
    Some(Warped { pixels: out, size: (ow, oh), origin: (x0, y0), step })
}

/// Abbildung eines Zielpunkts (Quellpixel-Koordinaten) auf Quellstelle und Licht; `None`
/// außerhalb der sichtbaren Scheibe.
fn map_point(g: &Geo, p: &Params, x: f32, y: f32) -> Option<(f32, f32, f32)> {
    let (dx, dy) = (x - g.cx, y - g.cy);
    let r = (dx * dx + dy * dy).sqrt();
    let theta = dy.atan2(dx);
    let rk = g.rs * corner_k(g, theta);
    if r >= rk {
        return None;
    }
    let rho = r / rk;
    // Raffen: Je näher an der Mitte, desto stärker schiebt sich das Tuch rundherum zusammen.
    // Material sammelt sich in den Falten (Winkelversatz), in den Tälern wird es tiefer in den
    // Sog gezogen (Radiusversatz, der Rand wird dadurch wellig).
    // Am äußersten Rand klingt der Radiusversatz aus: Sonst lösen sich Wellenspitzen als
    // Inseln vom Tuch. Ganz innen ebenfalls weich, damit kein harter Stern entsteht.
    let ps = g.pleat * (1.0 - rho).powf(0.5).max(0.25) * smoothstep(0.0, 0.14, rho);
    let rim = 1.0 - smoothstep(0.86, 1.0, rho);
    // Dreieckswelle statt Sinus: Falten mit Kanten, der Rand wird eckig gezackt. Mit dem Sog
    // kommt ein zweiter, feinerer Faltensatz dazu.
    let pa = pleat_angle(theta, rho);
    let tri = |a: f32| (2.0 / PI) * a.sin().asin();
    let dtri = |a: f32| {
        let c = a.cos();
        c / (c * c + 0.06).sqrt()
    };
    let fine = g.pleat * smoothstep(0.3, 0.9, g.gamma.recip() - 1.0);
    let pb = 1.62 * pa + 0.9;
    let ps_sin = (tri(pa) + 0.45 * fine * tri(pb)) / (1.0 + 0.45 * fine);
    let ps_cos = (dtri(pa) + 0.45 * fine * dtri(pb)) / (1.0 + 0.45 * fine);
    // Winkelversatz klein halten: Die Ableitung nach θ muss unter 1 bleiben, sonst klappt die
    // Abbildung um und am Rand erscheinen doppelte Streifen als lose Fetzen
    let a = theta + ps * 0.016 * ps_cos;
    let rho_s = (rho.powf(g.gamma) * (1.0 + ps * rim * 0.09 * (ps_sin - 1.0) * 0.5)).max(0.0);
    let (mut sx, mut sy) = (g.cx + a.cos() * rho_s * g.r0, g.cy + a.sin() * rho_s * g.r0);
    let mut light = 1.0;
    // Licht von oben links auf den Faltenflanken: Neigung entlang des Umfangs
    let (tx, ty) = (-theta.sin(), theta.cos());
    let slope = ps_cos * ps;
    light += 0.42 * slope * (tx * -0.6 + ty * -0.8);
    // Faltentäler dunkler, Grate mit etwas Glanz
    light -= 0.28 * ps * (1.0 - ps_sin) * 0.5;
    light += 0.10 * ps * smoothstep(0.7, 1.0, ps_sin);
    // Knüllen: unregelmäßige Falten als Höhenfeld auf der Quelle; das Material wird zu den
    // Graten gezogen, die Neigung bestimmt Licht (oben links) und Schatten
    if p.crumple > 0.001 {
        let (nx, ny) = (sx / g.cell + g.drift, sy / g.cell - 0.6 * g.drift);
        let e = 0.08;
        let h0 = crease_height(nx, ny);
        let gx = (crease_height(nx + e, ny) - h0) / e;
        let gy = (crease_height(nx, ny + e) - h0) / e;
        // Versatz begrenzen und zur Bildkante hin ausklingen lassen: Sonst schlägt die Kante
        // um und es lösen sich Inseln vom Tuch
        let gl = (gx * gx + gy * gy).sqrt();
        let k = if gl > 1.5 { 1.5 / gl } else { 1.0 };
        let edge = sx.min(sy).min(g.cx * 2.0 - sx).min(g.cy * 2.0 - sy);
        let fade = smoothstep(0.0, 6.0 * g.amp.max(1.0), edge).powi(2) * rim;
        sx -= gx * k * g.amp * fade;
        sy -= gy * k * g.amp * fade;
        // Licht von oben links: zum Licht geneigte Flächen heller, abgewandte dunkler
        let tilt = (-gx * 0.6 - gy * 0.8) * 0.5;
        light += g.shade * tilt.clamp(-1.2, 1.2) * 0.55;
        // Faltenkniffe (Täler) etwas dunkler
        light -= g.shade * 0.35 * (1.0 - smoothstep(0.0, 0.25, h0));
    }
    // Sog: nahe am Punkt verschwindet das Licht (ohne aufgeklebte Scheibe)
    light *= 1.0 - 0.7 * p.pull * (1.0 - rho).powi(3);
    Some((sx, sy, light))
}

/// Papierfacetten: Zellen (Worley) mit je eigener, ebener Neigung; an den Zellgrenzen scharfe
/// Knicke (helle Grate bzw. dunkle Kniffe). In Zielkoordinaten (`dx`, `dy` relativ zur Mitte)
/// und je Pixel gerechnet, damit die Kanten gerade und scharf bleiben.
fn facet_light(g: &Geo, dx: f32, dy: f32) -> f32 {
    let (x, y) = (dx / g.facet + 0.37, dy / g.facet + 0.61);
    let (ix, iy) = (x.floor() as i32, y.floor() as i32);
    let (mut d1, mut d2, mut best) = (f32::MAX, f32::MAX, (0, 0));
    for j in -1..=1 {
        for i in -1..=1 {
            let (cx, cy) = (ix + i, iy + j);
            let px = cx as f32 + 0.15 + 0.7 * hash(cx, cy);
            let py = cy as f32 + 0.15 + 0.7 * hash(cy.wrapping_add(911), cx.wrapping_mul(3));
            let d = (px - x).powi(2) + (py - y).powi(2);
            if d < d1 {
                d2 = d1;
                d1 = d;
                best = (cx, cy);
            } else if d < d2 {
                d2 = d;
            }
        }
    }
    // Neigung der Facette: fester Zufallswinkel je Zelle, Licht von oben links
    let a = hash(best.0.wrapping_mul(7), best.1.wrapping_add(13)) * 2.0 * PI;
    let tilt = hash(best.1.wrapping_mul(5), best.0.wrapping_add(29));
    let lit = (a.cos() * -0.6 + a.sin() * -0.8) * (0.35 + 0.65 * tilt);
    let edge = d2.sqrt() - d1.sqrt();
    // Knick: schmale Linie an der Grenze (etwa 1 px), abwechselnd Grat (hell) und Kniff (dunkel)
    let w = 1.2 / g.facet;
    let crease = 1.0 - smoothstep(0.0, w, edge);
    let ridge = if (best.0 + best.1) & 1 == 0 { 0.7 } else { -0.9 };
    1.0 + g.facet_k * (1.0 * lit + ridge * crease)
}

/// Farbe aus Quellstelle und Licht, `None` = durchsichtig.
#[allow(clippy::too_many_arguments)]
fn finish(mips: &Mips, g: &Geo, p: &Params, level: usize, sx: f32, sy: f32, light: f32, dx: f32, dy: f32) -> Option<[u8; 4]> {
    let c = mips.sample(level, sx, sy);
    if c[3] <= 0.5 {
        return None;
    }
    let light = if g.facet_k > 0.001 { light * facet_light(g, dx, dy) } else { light };
    let al = p.alpha;
    let lit = |v: f32| (v * light * al).clamp(0.0, c[3] * al);
    Some([lit(c[0]) as u8, lit(c[1]) as u8, lit(c[2]) as u8, (c[3] * al) as u8])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn checker(w: i32, h: i32) -> Vec<u8> {
        let mut v = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            for x in 0..w {
                let on = ((x / 8) + (y / 8)) % 2 == 0;
                let c = if on { 230 } else { 40 };
                v.extend_from_slice(&[c, c, c, 255]);
            }
        }
        v
    }

    fn alpha_at(wp: &Warped, x: i32, y: i32) -> u8 {
        wp.pixels[((y * wp.size.0 + x) * 4 + 3) as usize]
    }

    #[test]
    fn starts_as_the_window_and_ends_empty() {
        let (w, h) = (160, 100);
        let src = checker(w, h);
        let mips = Mips::new(&src, w, h);
        let first = warp(&mips, 0.0).unwrap();
        assert_eq!(first.step, 1.0);
        // t = 0: Abbildung ist die Identität (noch keine Falten), Bild deckt das Fenster
        let ox = (-first.origin.0) as i32;
        let oy = (-first.origin.1) as i32;
        let at = |x: i32, y: i32| first.pixels[(((y + oy) * first.size.0 + x + ox) * 4) as usize];
        assert_eq!(at(4, 4), 230);
        assert_eq!(at(12, 4), 40);
        assert!(warp(&mips, 1.0).is_none(), "am Ende ist alles verschluckt");
    }

    #[test]
    fn surface_stays_connected_without_holes() {
        // Mitten im Sog: Alles, was innerhalb des sicher im Fenster liegenden Bereichs abgebildet
        // wird, ist lückenlos deckend (keine Kachelfugen, keine Risse); der Rand darf wellig sein
        let (w, h) = (240, 160);
        let mips = Mips::new(&checker(w, h), w, h);
        let r0 = ((w * w + h * h) as f32).sqrt() / 2.0;
        for t in [0.15f32, 0.35, 0.55] {
            let wp = warp(&mips, t).unwrap();
            let p = params(t);
            let gamma = 1.0 / (1.0 + 1.3 * p.pull);
            let inner = r0 * p.scale * ((h as f32 / 2.0 * 0.8) / r0).powf(1.0 / gamma);
            let mut checked = 0;
            for y in 0..wp.size.1 {
                for x in 0..wp.size.0 {
                    let px = wp.origin.0 + (x as f32 + 0.5) * wp.step - w as f32 / 2.0;
                    let py = wp.origin.1 + (y as f32 + 0.5) * wp.step - h as f32 / 2.0;
                    if (px * px + py * py).sqrt() < inner {
                        checked += 1;
                        assert!(alpha_at(&wp, x, y) > 200, "t = {t}: Loch bei ({x}, {y})");
                    }
                }
            }
            assert!(checked > 20, "t = {t}: zu wenig geprüft ({checked})");
        }
    }

    #[test]
    fn shrinks_into_the_center() {
        let (w, h) = (240, 160);
        let mips = Mips::new(&checker(w, h), w, h);
        let a = warp(&mips, 0.3).unwrap();
        let b = warp(&mips, 0.8).unwrap();
        let area = |wp: &Warped| wp.size.0 as f32 * wp.size.1 as f32 * wp.step * wp.step;
        assert!(area(&b) < area(&a) * 0.5);
        // Mittelpunkt des Rahmens bleibt die Fenstermitte
        let cx = b.origin.0 + b.size.0 as f32 * b.step / 2.0;
        assert!((cx - 120.0).abs() < 6.0, "{cx}");
    }
}

#[cfg(test)]
mod bench {
    /// Laufzeit je Bild messen: `cargo test --release -p nocta-compositor hole_frame_time -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn hole_frame_time() {
        let (w, h) = (1100, 760);
        let src = vec![200u8; (w * h * 4) as usize];
        let t0 = std::time::Instant::now();
        let mips = super::Mips::new(&src, w, h);
        println!("Mip-Kette: {:?}", t0.elapsed());
        for t in [0.1f32, 0.3, 0.5, 0.7, 0.9] {
            let t1 = std::time::Instant::now();
            let _ = super::warp(&mips, t);
            println!("t = {t}: {:?}", t1.elapsed());
        }
    }
}
