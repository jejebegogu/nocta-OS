//! Shader der Modelle 4.0 und 4.1 auf dem Prozessor ausführen.
//!
//! Der Behälter (DXBC) enthält neben dem Programm die Listen der Ein- und Ausgänge. Das Programm besteht
//! aus 32-Bit-Wörtern; hier wird es einmal in Befehle zerlegt und dann für [`N`] Pixel oder Ecken
//! gleichzeitig gerechnet. Jede Spur (lane) hat ihren Platz in allen Registern; Verzweigungen schalten
//! Spuren ab. Bei Pixelshadern sind die Spuren zwei Zeilen zu je [`N`]/2 Pixeln, damit sich Ableitungen
//! aus Nachbarpixeln ergeben.
//!
//! Quellen: Microsoft-Dokumentation „Shader Model 4 Assembly“ (Befehle und ihre Sonderfälle), „Semantics“;
//! Kodierung der Wörter nach Microsofts öffentlicher Beschreibung „D3D Tokenized Program Format“.
//! Grenzen (KI-PE-077): keine Geometrie-Shader, kein `switch`, keine Unterprogramme, keine
//! Mehrfachabtastung; Shader mit solchen Befehlen lassen sich nicht anlegen.

use super::raster::{Sampler, View};

/// Gleichzeitig gerechnete Spuren
pub const N: usize = 64;
/// Ein Register: vier Komponenten zu je [`N`] Spuren, als Bitmuster
pub type Reg = [[u32; N]; 4];
type Lanes = [u32; N];
pub const ZERO: Reg = [[0; N]; 4];

/// Eintrag der Ein- oder Ausgangsliste
#[derive(Clone, Debug)]
pub struct Semantic {
    pub name: String,
    pub index: u32,
    pub register: usize,
    pub mask: u8,
    /// D3D_NAME (Systemwert): 1 Position, 6 Eckennummer, 8 Instanz, 9 Vorderseite, 64 Ziel
    pub system: u32,
}
/// Wie ein Eingang des Pixelshaders zwischen den Ecken läuft
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Blend {
    Constant,
    Perspective,
    Screen,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Stage {
    Pixel,
    Vertex,
}

pub struct Shader {
    pub stage: Stage,
    pub inputs: Vec<Semantic>,
    pub outputs: Vec<Semantic>,
    /// Interpolation je Eingangsregister (Pixelshader)
    pub blend: Vec<Blend>,
    temps: usize,
    /// Felder: Zahl der Register je Feld
    arrays: Vec<usize>,
    constants: Vec<[u32; 4]>,
    code: Vec<Instr>,
    /// Größtes Ein- und Ausgangsregister + 1
    pub in_regs: usize,
    pub out_regs: usize,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum File {
    Temp,
    Input,
    Output,
    Array,
    Immediate,
    Sampler,
    Resource,
    Constant,
    ImmediateConstant,
    Depth,
    Null,
}
#[derive(Clone, Debug, Default)]
struct Index {
    base: u32,
    /// Zusätzlich der Wert eines Registers (indirekte Adressierung)
    relative: Option<Box<Operand>>,
}
#[derive(Clone, Debug)]
struct Operand {
    file: File,
    /// Ziel: beschriebene Komponenten; Quelle: welche Komponente je Platz
    mask: u8,
    swizzle: [u8; 4],
    index: [Index; 2],
    value: [u32; 4],
    neg: bool,
    abs: bool,
}
#[derive(Debug)]
struct Instr {
    op: u32,
    saturate: bool,
    /// Bedingung „ungleich null“ (sonst „gleich null“)
    nonzero: bool,
    /// Verschiebung in Texeln (sample_aoffimmi)
    offset: [i32; 2],
    args: Vec<Operand>,
}

mod op {
    pub const ADD: u32 = 0;
    pub const AND: u32 = 1;
    pub const BREAK: u32 = 2;
    pub const BREAKC: u32 = 3;
    pub const CONTINUE: u32 = 7;
    pub const CONTINUEC: u32 = 8;
    pub const DERIV_X: u32 = 11;
    pub const DERIV_Y: u32 = 12;
    pub const DISCARD: u32 = 13;
    pub const DIV: u32 = 14;
    pub const DP2: u32 = 15;
    pub const DP3: u32 = 16;
    pub const DP4: u32 = 17;
    pub const ELSE: u32 = 18;
    pub const ENDIF: u32 = 21;
    pub const ENDLOOP: u32 = 22;
    pub const EQ: u32 = 24;
    pub const EXP: u32 = 25;
    pub const FRC: u32 = 26;
    pub const FTOI: u32 = 27;
    pub const FTOU: u32 = 28;
    pub const GE: u32 = 29;
    pub const IADD: u32 = 30;
    pub const IF: u32 = 31;
    pub const IEQ: u32 = 32;
    pub const IGE: u32 = 33;
    pub const ILT: u32 = 34;
    pub const IMAD: u32 = 35;
    pub const IMAX: u32 = 36;
    pub const IMIN: u32 = 37;
    pub const IMUL: u32 = 38;
    pub const INE: u32 = 39;
    pub const INEG: u32 = 40;
    pub const ISHL: u32 = 41;
    pub const ISHR: u32 = 42;
    pub const ITOF: u32 = 43;
    pub const LD: u32 = 45;
    pub const LOG: u32 = 47;
    pub const LOOP: u32 = 48;
    pub const LT: u32 = 49;
    pub const MAD: u32 = 50;
    pub const MIN: u32 = 51;
    pub const MAX: u32 = 52;
    pub const CUSTOM: u32 = 53;
    pub const MOV: u32 = 54;
    pub const MOVC: u32 = 55;
    pub const MUL: u32 = 56;
    pub const NE: u32 = 57;
    pub const NOP: u32 = 58;
    pub const NOT: u32 = 59;
    pub const OR: u32 = 60;
    pub const RESINFO: u32 = 61;
    pub const RET: u32 = 62;
    pub const RETC: u32 = 63;
    pub const ROUND_NE: u32 = 64;
    pub const ROUND_NI: u32 = 65;
    pub const ROUND_PI: u32 = 66;
    pub const ROUND_Z: u32 = 67;
    pub const RSQ: u32 = 68;
    pub const SAMPLE: u32 = 69;
    pub const SAMPLE_L: u32 = 72;
    pub const SAMPLE_D: u32 = 73;
    pub const SAMPLE_B: u32 = 74;
    pub const SQRT: u32 = 75;
    pub const SINCOS: u32 = 77;
    pub const UDIV: u32 = 78;
    pub const ULT: u32 = 79;
    pub const UGE: u32 = 80;
    pub const UMUL: u32 = 81;
    pub const UMAD: u32 = 82;
    pub const UMAX: u32 = 83;
    pub const UMIN: u32 = 84;
    pub const USHR: u32 = 85;
    pub const UTOF: u32 = 86;
    pub const XOR: u32 = 87;
    pub const DCL_FIRST: u32 = 88;
    pub const DCL_INPUT_PS: u32 = 98;
    pub const DCL_INPUT_PS_SIV: u32 = 100;
    pub const DCL_TEMPS: u32 = 104;
    pub const DCL_ARRAY: u32 = 105;
    pub const DCL_LAST: u32 = 106;
}

// ---- Zerlegen ------------------------------------------------------------------------------------------

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at.checked_add(4)?)?.try_into().ok()?))
}
/// Teil des Behälters mit dieser Kennung
fn chunk<'a>(b: &'a [u8], tag: &[u8; 4]) -> Option<&'a [u8]> {
    if b.get(..4)? != b"DXBC" {
        return None;
    }
    let n = u32_at(b, 28)? as usize;
    (0..n.min(64)).find_map(|i| {
        let at = u32_at(b, 32 + i * 4)? as usize;
        let size = u32_at(b, at + 4)? as usize;
        (b.get(at..at + 4)? == tag).then(|| b.get(at + 8..(at + 8).checked_add(size)?)).flatten()
    })
}
fn semantics(b: &[u8], tag: &[u8; 4]) -> Option<Vec<Semantic>> {
    let c = chunk(b, tag)?;
    let n = u32_at(c, 0)? as usize;
    (0..n.min(64))
        .map(|i| {
            let e = 8 + i * 24;
            let name = c.get(u32_at(c, e)? as usize..)?;
            let name = &name[..name.iter().position(|&x| x == 0)?];
            Some(Semantic {
                name: String::from_utf8_lossy(name).to_ascii_uppercase(),
                index: u32_at(c, e + 4)?,
                system: u32_at(c, e + 8)?,
                register: u32_at(c, e + 16)? as usize,
                mask: *c.get(e + 20)?,
            })
        })
        .collect()
}
/// Eingangsliste eines Shaders (für CreateInputLayout)
pub fn input_semantics(b: &[u8]) -> Option<Vec<Semantic>> {
    semantics(b, b"ISGN")
}
/// Länge eines Behälters laut Kopf
pub unsafe fn container<'a>(p: *const u8, given: usize) -> Option<&'a [u8]> {
    if p.is_null() || given < 32 {
        return None;
    }
    let head = std::slice::from_raw_parts(p, 32);
    let size = u32_at(head, 24)? as usize;
    (head.starts_with(b"DXBC") && (32..=given).contains(&size)).then(|| std::slice::from_raw_parts(p, size))
}

struct Reader<'a> {
    t: &'a [u32],
    at: usize,
}
impl Reader<'_> {
    fn next(&mut self) -> Result<u32, String> {
        let v = *self.t.get(self.at).ok_or("Programm bricht ab")?;
        self.at += 1;
        Ok(v)
    }
    fn operand(&mut self) -> Result<Operand, String> {
        let t = self.next()?;
        let file = match t >> 12 & 0xFF {
            0 => File::Temp,
            1 => File::Input,
            2 => File::Output,
            3 => File::Array,
            4 => File::Immediate,
            6 => File::Sampler,
            7 => File::Resource,
            8 => File::Constant,
            9 => File::ImmediateConstant,
            12 => File::Depth,
            13 => File::Null,
            k => return Err(format!("Operand der Art {k}")),
        };
        let (mut neg, mut abs, mut more) = (false, false, t >> 31 != 0);
        while more {
            let e = self.next()?;
            if e & 0x3F == 1 {
                neg = e >> 6 & 1 != 0;
                abs = e >> 7 & 1 != 0;
            }
            more = e >> 31 != 0;
        }
        let four = t & 3 == 2;
        let mut o = Operand { file, mask: 1, swizzle: [0; 4], index: Default::default(), value: [0; 4], neg, abs };
        if four {
            match t >> 2 & 3 {
                0 => {
                    o.mask = (t >> 4 & 15) as u8;
                    o.swizzle = [0, 1, 2, 3];
                }
                1 => o.swizzle = std::array::from_fn(|i| (t >> (4 + 2 * i) & 3) as u8),
                _ => o.swizzle = [(t >> 4 & 3) as u8; 4],
            }
        }
        if file == File::Immediate {
            for i in 0..if four { 4 } else { 1 } {
                o.value[i] = self.next()?;
            }
            if four {
                o.swizzle = [0, 1, 2, 3];
            }
            return Ok(o);
        }
        for i in 0..(t >> 20 & 3) as usize {
            let kind = t >> (22 + 3 * i) & 7;
            let mut x = Index::default();
            match kind {
                0 => x.base = self.next()?,
                2 => x.relative = Some(Box::new(self.operand()?)),
                3 => {
                    x.base = self.next()?;
                    x.relative = Some(Box::new(self.operand()?));
                }
                k => return Err(format!("Adressierung der Art {k}")),
            }
            *o.index.get_mut(i).ok_or("Operand mit drei Adressen")? = x;
        }
        Ok(o)
    }
}

/// Befehl → Zahl seiner Operanden; `None`: gibt es hier nicht
fn operands(op: u32) -> Option<usize> {
    use op::*;
    Some(match op {
        BREAK | CONTINUE | ELSE | ENDIF | ENDLOOP | LOOP | NOP | RET => 0,
        BREAKC | CONTINUEC | DISCARD | IF | RETC => 1,
        DERIV_X | DERIV_Y | EXP | FRC | FTOI | FTOU | INEG | ITOF | LOG | MOV | NOT | ROUND_NE | ROUND_NI | ROUND_PI | ROUND_Z | RSQ
        | SQRT | UTOF => 2,
        ADD | AND | DIV | DP2 | DP3 | DP4 | EQ | GE | IADD | IEQ | IGE | ILT | IMAX | IMIN | INE | ISHL | ISHR | LT | MIN | MAX | MUL
        | NE | OR | ULT | UGE | UMAX | UMIN | USHR | XOR | SINCOS | LD | RESINFO => 3,
        IMAD | IMUL | MAD | MOVC | UDIV | UMUL | UMAD | SAMPLE => 4,
        SAMPLE_L | SAMPLE_B => 5,
        SAMPLE_D => 6,
        _ => return None,
    })
}

impl Shader {
    pub fn parse(b: &[u8]) -> Result<Shader, String> {
        let code = chunk(b, b"SHDR").or_else(|| chunk(b, b"SHEX")).ok_or("kein Programm für Shadermodell 4")?;
        let t: Vec<u32> = code.chunks_exact(4).map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect();
        let (&version, &len) = (t.first().ok_or("leer")?, t.get(1).ok_or("leer")?);
        let stage = match (version >> 16, version >> 4 & 15) {
            (0, 4) => Stage::Pixel,
            (1, 4) => Stage::Vertex,
            (k, m) => return Err(format!("Shader der Art {k} im Modell {m}")),
        };
        let inputs = semantics(b, b"ISGN").ok_or("Eingangsliste fehlt")?;
        let outputs = semantics(b, b"OSGN").ok_or("Ausgangsliste fehlt")?;
        let regs = |l: &[Semantic]| l.iter().filter(|s| s.register < 32).map(|s| s.register + 1).max().unwrap_or(0);
        let mut s = Shader {
            stage,
            in_regs: regs(&inputs),
            out_regs: regs(&outputs),
            blend: vec![Blend::Perspective; regs(&inputs)],
            inputs,
            outputs,
            temps: 0,
            arrays: Vec::new(),
            constants: Vec::new(),
            code: Vec::new(),
        };
        let end = (len as usize).min(t.len());
        let mut r = Reader { t: &t[..end], at: 2 };
        while r.at < end {
            let start = r.at;
            let head = r.next()?;
            let code = head & 0x7FF;
            if code == op::CUSTOM {
                let len = r.next()? as usize;
                if head >> 11 == 3 {
                    let data = t.get(start + 2..start + len).ok_or("Konstanten brechen ab")?;
                    s.constants = data.chunks_exact(4).map(|c| [c[0], c[1], c[2], c[3]]).collect();
                }
                r.at = start + len.max(2);
                continue;
            }
            let len = (head >> 24 & 0x7F) as usize;
            if len == 0 {
                return Err("Befehl ohne Länge".into());
            }
            if (op::DCL_FIRST..=op::DCL_LAST).contains(&code) {
                s.declare(code, head, &mut r)?;
                r.at = start + len;
                continue;
            }
            if code == op::RESINFO && head >> 11 & 3 != 0 {
                return Err("resinfo mit Ganzzahlen oder Kehrwerten".into());
            }
            let mut i = Instr { op: code, saturate: head >> 13 & 1 != 0, nonzero: head >> 18 & 1 != 0, offset: [0; 2], args: Vec::new() };
            let mut more = head >> 31 != 0;
            while more {
                let e = r.next()?;
                if e & 0x3F == 1 {
                    let signed = |v: u32| ((v & 15) as i32) << 28 >> 28;
                    i.offset = [signed(e >> 9), signed(e >> 13)];
                }
                more = e >> 31 != 0;
            }
            for _ in 0..operands(code).ok_or_else(|| format!("Shaderbefehl {code}"))? {
                i.args.push(r.operand()?);
            }
            r.at = start + len;
            s.check(&i)?;
            s.code.push(i);
        }
        s.nesting()?;
        Ok(s)
    }
    fn declare(&mut self, code: u32, head: u32, r: &mut Reader) -> Result<(), String> {
        match code {
            op::DCL_TEMPS => self.temps = (r.next()? as usize).min(4096),
            op::DCL_ARRAY => {
                let (i, n) = (r.next()? as usize, r.next()? as usize);
                if i > 64 || n > 4096 {
                    return Err("zu großes Feld".into());
                }
                self.arrays.resize(self.arrays.len().max(i + 1), 0);
                self.arrays[i] = n;
            }
            op::DCL_INPUT_PS..=op::DCL_INPUT_PS_SIV => {
                let o = r.operand()?;
                let mode = match head >> 11 & 15 {
                    1 => Blend::Constant,
                    4 | 5 | 7 => Blend::Screen,
                    _ if code != op::DCL_INPUT_PS => Blend::Constant,
                    _ => Blend::Perspective,
                };
                if let Some(b) = self.blend.get_mut(o.index[0].base as usize) {
                    *b = mode;
                }
            }
            _ => {}
        }
        Ok(())
    }
    /// Feste Registernummern liegen in ihren Grenzen, damit die Ausführung sich darauf verlassen kann.
    fn check(&self, i: &Instr) -> Result<(), String> {
        for a in &i.args {
            let x = a.index[0].base as usize;
            let fine = match a.file {
                File::Temp => x < self.temps,
                File::Input => x < self.in_regs,
                File::Output => x < self.out_regs,
                File::Array => x < self.arrays.len(),
                _ => true,
            };
            if !fine {
                return Err(format!("Register {:?} {x} außerhalb", a.file));
            }
        }
        Ok(())
    }
    /// Verzweigungen und Schleifen sind richtig geschachtelt.
    fn nesting(&self) -> Result<(), String> {
        let mut open = Vec::new();
        for i in &self.code {
            let fine = match i.op {
                op::IF | op::LOOP => {
                    open.push(i.op);
                    true
                }
                op::ELSE => open.last() == Some(&op::IF),
                op::ENDIF => open.pop() == Some(op::IF),
                op::ENDLOOP => open.pop() == Some(op::LOOP),
                op::BREAK | op::BREAKC | op::CONTINUE | op::CONTINUEC => open.contains(&op::LOOP),
                _ => true,
            };
            if !fine {
                return Err("falsch geschachtelt".into());
            }
        }
        open.is_empty().then_some(()).ok_or_else(|| "offene Verzweigung".into())
    }
}

// ---- Ausführen -----------------------------------------------------------------------------------------

/// Womit ein Shader rechnet
pub struct Bindings<'a> {
    pub constants: &'a [Option<&'a [u32]>],
    pub views: &'a [Option<View<'a>>],
    pub samplers: &'a [Sampler],
}
/// Arbeitsspeicher eines Shaders, über viele Aufrufe wiederverwendet
pub struct State {
    temps: Vec<Reg>,
    arrays: Vec<Vec<Reg>>,
    pub inputs: Vec<Reg>,
    pub outputs: Vec<Reg>,
}

enum Scope {
    If { entry: u64, taken: u64 },
    Loop { start: usize, entry: u64, broken: u64, continued: u64 },
}

const fn f(x: u32) -> f32 {
    f32::from_bits(x)
}
fn truth(b: bool) -> u32 {
    if b {
        u32::MAX
    } else {
        0
    }
}
/// Runden zur nächsten ganzen Zahl, bei Gleichstand zur geraden
fn round_even(x: f32) -> f32 {
    x.round_ties_even()
}
/// Wandlung wie „ftoi“/„ftou“: NaN wird 0, außerhalb wird begrenzt (so rechnet `as`)
fn to_int(x: f32) -> u32 {
    x as i32 as u32
}

impl State {
    pub fn new(s: &Shader) -> State {
        State {
            temps: vec![ZERO; s.temps],
            arrays: s.arrays.iter().map(|&n| vec![ZERO; n]).collect(),
            inputs: vec![ZERO; s.in_regs],
            outputs: vec![ZERO; s.out_regs],
        }
    }

    /// Adresse je Spur; ohne indirekte Adressierung überall gleich
    fn address(&self, s: &Shader, b: &Bindings, x: &Index) -> Lanes {
        match &x.relative {
            None => [x.base; N],
            Some(o) => {
                let mut v = self.read(s, b, o, 0);
                v.iter_mut().for_each(|v| *v = v.wrapping_add(x.base));
                v
            }
        }
    }
    /// Komponente `c` (nach Umordnung) einer Quelle
    fn read(&self, s: &Shader, b: &Bindings, o: &Operand, c: usize) -> Lanes {
        let k = o.swizzle[c] as usize;
        let direct = |x: &Index| x.relative.is_none().then_some(x.base as usize);
        let mut v = match o.file {
            File::Immediate => [o.value[k]; N],
            File::Temp => self.temps[o.index[0].base as usize][k],
            File::Input => match direct(&o.index[0]) {
                Some(i) => self.inputs[i][k],
                None => {
                    let at = self.address(s, b, &o.index[0]);
                    std::array::from_fn(|l| self.inputs.get(at[l] as usize).map_or(0, |r| r[k][l]))
                }
            },
            File::Output => self.outputs[o.index[0].base as usize][k],
            File::Array => {
                let (a, at) = (&self.arrays[o.index[0].base as usize], self.address(s, b, &o.index[1]));
                std::array::from_fn(|l| a.get(at[l] as usize).map_or(0, |r| r[k][l]))
            }
            // Lesen hinter dem Ende eines Konstantenpuffers liefert 0.
            File::Constant => {
                let buffer = b.constants.get(o.index[0].base as usize).copied().flatten().unwrap_or(&[]);
                match direct(&o.index[1]) {
                    Some(i) => [buffer.get(i * 4 + k).copied().unwrap_or(0); N],
                    None => {
                        let at = self.address(s, b, &o.index[1]);
                        std::array::from_fn(|l| buffer.get(at[l] as usize * 4 + k).copied().unwrap_or(0))
                    }
                }
            }
            File::ImmediateConstant => {
                let at = self.address(s, b, &o.index[0]);
                std::array::from_fn(|l| s.constants.get(at[l] as usize).map_or(0, |r| r[k]))
            }
            _ => [0; N],
        };
        if o.abs {
            v.iter_mut().for_each(|x| *x &= 0x7FFF_FFFF);
        }
        if o.neg {
            v.iter_mut().for_each(|x| *x ^= 0x8000_0000);
        }
        v
    }
    /// Ganzzahlige Quelle: dort bedeutet das Vorzeichen eine Ganzzahl-Negation
    fn read_int(&self, s: &Shader, b: &Bindings, o: &Operand, c: usize) -> Lanes {
        if !o.neg {
            return self.read(s, b, o, c);
        }
        let mut v = self.read(s, b, &Operand { neg: false, ..o.clone() }, c);
        v.iter_mut().for_each(|x| *x = x.wrapping_neg());
        v
    }
    fn write(&mut self, at: &Lanes, o: &Operand, c: usize, v: &Lanes, active: u64) {
        let put = |to: &mut Lanes| {
            if active == u64::MAX {
                *to = *v;
            } else {
                for l in 0..N {
                    if active >> l & 1 != 0 {
                        to[l] = v[l];
                    }
                }
            }
        };
        match o.file {
            File::Temp => put(&mut self.temps[o.index[0].base as usize][c]),
            File::Output => put(&mut self.outputs[o.index[0].base as usize][c]),
            File::Array => {
                let a = &mut self.arrays[o.index[0].base as usize];
                for l in (0..N).filter(|l| active >> l & 1 != 0) {
                    if let Some(r) = a.get_mut(at[l] as usize) {
                        r[c][l] = v[l];
                    }
                }
            }
            _ => {}
        }
    }
    /// Ergebnis (schon in Zielreihenfolge) in das Ziel schreiben
    fn store(&mut self, s: &Shader, b: &Bindings, i: &Instr, to: usize, mut v: Reg, active: u64) {
        let o = &i.args[to];
        let at = if o.file == File::Array { self.address(s, b, &o.index[1]) } else { [0; N] };
        for (c, v) in v.iter_mut().enumerate() {
            if o.mask >> c & 1 != 0 {
                if i.saturate {
                    // NaN wird 0
                    v.iter_mut().for_each(|x| *x = f(*x).max(0.0).min(1.0).to_bits());
                }
                self.write(&at, o, c, v, active);
            }
        }
    }

    /// Rechnet alle Spuren in `active`; Ergebnis sind die Spuren, die nicht verworfen wurden.
    pub fn run(&mut self, s: &Shader, b: &Bindings, active: u64) -> u64 {
        let mut live = active;
        // Ausgestiegen (ret) und verworfen (discard); verworfene rechnen für die Ableitungen mit
        let (mut returned, mut dropped) = (0u64, 0u64);
        let mut scopes: Vec<Scope> = Vec::new();
        let mut pc = 0;
        while let Some(i) = s.code.get(pc) {
            pc += 1;
            let condition = |st: &State| -> u64 {
                let v = st.read(s, b, &i.args[0], 0);
                let set = v.iter().enumerate().fold(0u64, |m, (l, &x)| m | ((x != 0) as u64) << l);
                if i.nonzero {
                    set
                } else {
                    !set
                }
            };
            /// Spuren aus der innersten Schleife nehmen
            fn leave(scopes: &mut [Scope], lanes: u64, end: bool) {
                if let Some(Scope::Loop { broken, continued, .. }) = scopes.iter_mut().rev().find(|x| matches!(x, Scope::Loop { .. })) {
                    *(if end { broken } else { continued }) |= lanes;
                }
            }
            let out = |scopes: &[Scope]| {
                scopes.iter().fold(0u64, |m, x| match x {
                    Scope::Loop { broken, continued, .. } => m | broken | continued,
                    _ => m,
                })
            };
            match i.op {
                op::NOP => {}
                op::IF => {
                    let taken = live & condition(self);
                    scopes.push(Scope::If { entry: live, taken });
                    live = taken;
                }
                op::ELSE => {
                    if let Some(Scope::If { entry, taken }) = scopes.last() {
                        live = entry & !taken;
                    }
                }
                op::ENDIF => {
                    if let Some(Scope::If { entry, .. }) = scopes.pop() {
                        live = entry & !returned & !out(&scopes);
                    }
                }
                op::LOOP => scopes.push(Scope::Loop { start: pc, entry: live, broken: 0, continued: 0 }),
                op::ENDLOOP => {
                    if let Some(Scope::Loop { start, entry, broken, continued }) = scopes.last_mut() {
                        *continued = 0;
                        live = *entry & !returned & !*broken;
                        if live != 0 {
                            pc = *start;
                        } else {
                            live = *entry & !returned;
                            scopes.pop();
                        }
                    }
                }
                op::BREAK | op::BREAKC | op::CONTINUE | op::CONTINUEC => {
                    let lanes = if i.args.is_empty() { live } else { live & condition(self) };
                    leave(&mut scopes, lanes, matches!(i.op, op::BREAK | op::BREAKC));
                    live &= !lanes;
                }
                op::RET | op::RETC => {
                    let lanes = if i.args.is_empty() { live } else { live & condition(self) };
                    returned |= lanes;
                    live &= !lanes;
                    if scopes.is_empty() && live == 0 {
                        break;
                    }
                }
                op::DISCARD => dropped |= live & condition(self),
                _ if live == 0 => {}
                _ => self.compute(s, b, i, live),
            }
        }
        active & !dropped
    }

    fn compute(&mut self, s: &Shader, b: &Bindings, i: &Instr, active: u64) {
        use op::*;
        let mut v = ZERO;
        let mask = i.args[0].mask;
        /// Je Zielkomponente über alle Spuren rechnen
        macro_rules! each {
            ($read:ident, |$($x:ident),*| $e:expr) => {{
                for c in (0..4).filter(|c| mask >> c & 1 != 0) {
                    let mut k = 0;
                    $( k += 1; let $x = self.$read(s, b, &i.args[k], c); )*
                    let _ = k;
                    for l in 0..N {
                        $( let $x = $x[l]; )*
                        v[c][l] = $e;
                    }
                }
            }};
        }
        match i.op {
            MOV => each!(read, |a| a),
            ADD => each!(read, |a, b| (f(a) + f(b)).to_bits()),
            MUL => each!(read, |a, b| (f(a) * f(b)).to_bits()),
            MAD => each!(read, |a, b, c| (f(a) * f(b) + f(c)).to_bits()),
            DIV => each!(read, |a, b| (f(a) / f(b)).to_bits()),
            MIN => each!(read, |a, b| f(a).min(f(b)).to_bits()),
            MAX => each!(read, |a, b| f(a).max(f(b)).to_bits()),
            EQ => each!(read, |a, b| truth(f(a) == f(b))),
            NE => each!(read, |a, b| truth(f(a) != f(b))),
            LT => each!(read, |a, b| truth(f(a) < f(b))),
            GE => each!(read, |a, b| truth(f(a) >= f(b))),
            EXP => each!(read, |a| f(a).exp2().to_bits()),
            LOG => each!(read, |a| f(a).log2().to_bits()),
            FRC => each!(read, |a| (f(a) - f(a).floor()).to_bits()),
            SQRT => each!(read, |a| f(a).sqrt().to_bits()),
            RSQ => each!(read, |a| (1.0 / f(a).sqrt()).to_bits()),
            ROUND_NE => each!(read, |a| round_even(f(a)).to_bits()),
            ROUND_NI => each!(read, |a| f(a).floor().to_bits()),
            ROUND_PI => each!(read, |a| f(a).ceil().to_bits()),
            ROUND_Z => each!(read, |a| f(a).trunc().to_bits()),
            FTOI => each!(read, |a| to_int(f(a))),
            FTOU => each!(read, |a| f(a) as u32),
            ITOF => each!(read_int, |a| (a as i32 as f32).to_bits()),
            UTOF => each!(read_int, |a| (a as f32).to_bits()),
            AND => each!(read_int, |a, b| a & b),
            OR => each!(read_int, |a, b| a | b),
            XOR => each!(read_int, |a, b| a ^ b),
            NOT => each!(read_int, |a| !a),
            INEG => each!(read_int, |a| a.wrapping_neg()),
            IADD => each!(read_int, |a, b| a.wrapping_add(b)),
            IMAD | UMAD => each!(read_int, |a, b, c| a.wrapping_mul(b).wrapping_add(c)),
            IEQ => each!(read_int, |a, b| truth(a == b)),
            INE => each!(read_int, |a, b| truth(a != b)),
            IGE => each!(read_int, |a, b| truth(a as i32 >= b as i32)),
            ILT => each!(read_int, |a, b| truth((a as i32) < b as i32)),
            UGE => each!(read_int, |a, b| truth(a >= b)),
            ULT => each!(read_int, |a, b| truth(a < b)),
            IMAX => each!(read_int, |a, b| (a as i32).max(b as i32) as u32),
            IMIN => each!(read_int, |a, b| (a as i32).min(b as i32) as u32),
            UMAX => each!(read_int, |a, b| a.max(b)),
            UMIN => each!(read_int, |a, b| a.min(b)),
            ISHL => each!(read_int, |a, b| a << (b & 31)),
            ISHR => each!(read_int, |a, b| ((a as i32) >> (b & 31)) as u32),
            USHR => each!(read_int, |a, b| a >> (b & 31)),
            MOVC => each!(read, |t, a, b| if t != 0 { a } else { b }),
            DP2 | DP3 | DP4 => {
                let mut sum = [0.0f32; N];
                for c in 0..(i.op - DP2 + 2) as usize {
                    let (x, y) = (self.read(s, b, &i.args[1], c), self.read(s, b, &i.args[2], c));
                    for l in 0..N {
                        sum[l] += f(x[l]) * f(y[l]);
                    }
                }
                v = [sum.map(f32::to_bits); 4];
            }
            DERIV_X | DERIV_Y => {
                for c in (0..4).filter(|c| mask >> c & 1 != 0) {
                    let x = self.read(s, b, &i.args[1], c);
                    // Nachbar rechts bzw. in der zweiten Zeile (siehe Kopf der Datei)
                    let step = if i.op == DERIV_X { 1 } else { N / 2 };
                    v[c] = std::array::from_fn(|l| {
                        let first = l & !step;
                        (f(x[first | step]) - f(x[first])).to_bits()
                    });
                }
            }
            SINCOS => {
                let mut w = ZERO;
                for c in 0..4 {
                    let x = self.read(s, b, &i.args[2], c);
                    for l in 0..N {
                        let (sin, cos) = f(x[l]).sin_cos();
                        v[c][l] = sin.to_bits();
                        w[c][l] = cos.to_bits();
                    }
                }
                self.store(s, b, i, 1, w, active);
            }
            // Zwei Ziele: obere und untere Hälfte bzw. Ergebnis und Rest; Division durch 0 ergibt lauter Einsen
            IMUL | UMUL | UDIV => {
                let mut w = ZERO;
                for c in 0..4 {
                    let (x, y) = (self.read_int(s, b, &i.args[2], c), self.read_int(s, b, &i.args[3], c));
                    for l in 0..N {
                        (v[c][l], w[c][l]) = match i.op {
                            UDIV => (x[l].checked_div(y[l]).unwrap_or(u32::MAX), x[l].checked_rem(y[l]).unwrap_or(u32::MAX)),
                            IMUL => {
                                let p = x[l] as i32 as i64 * y[l] as i32 as i64;
                                ((p >> 32) as u32, p as u32)
                            }
                            _ => {
                                let p = x[l] as u64 * y[l] as u64;
                                ((p >> 32) as u32, p as u32)
                            }
                        };
                    }
                }
                self.store(s, b, i, 1, w, active);
            }
            SAMPLE | SAMPLE_L | SAMPLE_D | SAMPLE_B | LD => {
                let (x, y) = (self.read(s, b, &i.args[1], 0), self.read(s, b, &i.args[1], 1));
                let r = &i.args[2];
                if let Some(Some(view)) = b.views.get(r.index[0].base as usize) {
                    let texels = if i.op == LD {
                        view.load(&x, &y, i.offset, active)
                    } else {
                        let sampler = b.samplers.get(i.args[3].index[0].base as usize).copied().unwrap_or_default();
                        view.sample(&sampler, &x.map(f32::from_bits), &y.map(f32::from_bits), i.offset, active)
                    };
                    v = std::array::from_fn(|c| texels[r.swizzle[c] as usize]);
                }
            }
            RESINFO => {
                if let Some(Some(view)) = b.views.get(i.args[2].index[0].base as usize) {
                    let (w, h) = view.size();
                    let all = [w as f32, h as f32, 0.0, 1.0].map(|x| [x.to_bits(); N]);
                    v = std::array::from_fn(|c| all[i.args[2].swizzle[c] as usize]);
                }
            }
            _ => {}
        }
        self.store(s, b, i, 0, v, active);
    }
}
