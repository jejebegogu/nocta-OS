#![allow(non_snake_case)]
//! Sortierte Tabellen aus ntdll (`RTL_AVL_TABLE`): ein ausgeglichener Baum im Speicher des Programms.
//! Vergleich, Speicheranforderung und Freigabe übernimmt das Programm über drei Rückrufe.
//!
//! Quellen: Microsoft-Dokumentation „RtlInitializeGenericTableAvl“, „RtlInsertElementGenericTableAvl“,
//! „RtlDeleteElementGenericTableAvl“, „RtlLookupElementGenericTableAvl“, „RtlEnumerateGenericTableAvl“,
//! „RtlEnumerateGenericTableWithoutSplayingAvl“, „RtlGetElementGenericTableAvl“ und die Strukturen
//! `RTL_AVL_TABLE` und `RTL_BALANCED_LINKS` aus ntddk.h. Das Ausgleichen folgt dem Lehrbuch
//! (Adelson-Velski und Landis); im Feld `Balance` steht die Höhe des Teilbaums.

use crate::wow::{self, call_app, get_ptr, ptr_size, put_ptr};

/// Ein Knoten; hinter dem Kopf liegen die Daten des Programms
type Node = usize;
const PARENT: usize = 0;
const LEFT: usize = 1;
const RIGHT: usize = 2;

/// Größe von RTL_BALANCED_LINKS: drei Zeiger und die Balance, aufgerundet
fn head() -> usize {
    4 * ptr_size()
}
/// Felder von RTL_AVL_TABLE hinter dem eingebetteten Wurzelknoten
struct Fields {
    ordered: usize,
    which: usize,
    count: usize,
    restart: usize,
    deletes: usize,
    compare: usize,
    allocate: usize,
    free: usize,
    context: usize,
}
fn fields() -> Fields {
    let (h, p) = (head(), ptr_size());
    // OrderedPointer, WhichOrderedElement, NumberGenericTableElements, DepthOfTree, RestartKey, DeleteCount, …
    let restart = (h + p + 12).next_multiple_of(p);
    let compare = (restart + p + 4).next_multiple_of(p);
    Fields {
        ordered: h,
        which: h + p,
        count: h + p + 4,
        restart,
        deletes: restart + p,
        compare,
        allocate: compare + p,
        free: compare + 2 * p,
        context: compare + 3 * p,
    }
}

/// Baum einer Tabelle des Programms. Die Wurzel hängt rechts am eingebetteten Knoten.
struct Tree(*mut u8);

// SAFETY (alle Methoden): Die Tabelle hat das Programm mit RtlInitializeGenericTableAvl angelegt; die
// Knoten darin stammen aus seinem Rückruf zur Speicheranforderung und werden nur hier verkettet.
impl Tree {
    unsafe fn link(&self, n: Node, which: usize) -> Node {
        get_ptr((n + which * ptr_size()) as *const u8)
    }
    unsafe fn set(&self, n: Node, which: usize, v: Node) {
        put_ptr((n + which * ptr_size()) as *mut u8, v);
    }
    unsafe fn field(&self, at: usize) -> usize {
        get_ptr(self.0.add(at))
    }
    unsafe fn num(&self, at: usize) -> *mut u32 {
        self.0.add(at) as *mut u32
    }
    fn anchor(&self) -> Node {
        self.0 as usize
    }
    unsafe fn root(&self) -> Node {
        self.link(self.anchor(), RIGHT)
    }
    unsafe fn height(&self, n: Node) -> i8 {
        if n == 0 {
            0
        } else {
            ((n + 3 * ptr_size()) as *const i8).read()
        }
    }
    unsafe fn update(&self, n: Node) {
        let h = 1 + self.height(self.link(n, LEFT)).max(self.height(self.link(n, RIGHT)));
        ((n + 3 * ptr_size()) as *mut i8).write(h);
    }
    /// Hängt `new` an die Stelle von `old` unter dessen Elternknoten
    unsafe fn replace(&self, old: Node, new: Node) {
        let up = self.link(old, PARENT);
        let side = if up != self.anchor() && self.link(up, LEFT) == old { LEFT } else { RIGHT };
        self.set(up, side, new);
        if new != 0 {
            self.set(new, PARENT, up);
        }
    }
    /// Dreht das Kind auf der Seite `side` nach oben und gibt es zurück
    unsafe fn rotate(&self, n: Node, side: usize) -> Node {
        let other = LEFT + RIGHT - side;
        let child = self.link(n, side);
        let inner = self.link(child, other);
        self.replace(n, child);
        self.set(n, side, inner);
        if inner != 0 {
            self.set(inner, PARENT, n);
        }
        self.set(child, other, n);
        self.set(n, PARENT, child);
        self.update(n);
        self.update(child);
        child
    }
    /// Gleicht von `n` an aufwärts aus
    unsafe fn rebalance(&self, mut n: Node) {
        while n != self.anchor() {
            self.update(n);
            let tilt = self.height(self.link(n, LEFT)) - self.height(self.link(n, RIGHT));
            if tilt.abs() > 1 {
                let side = if tilt > 0 { LEFT } else { RIGHT };
                let other = LEFT + RIGHT - side;
                let child = self.link(n, side);
                if self.height(self.link(child, other)) > self.height(self.link(child, side)) {
                    self.rotate(child, other);
                }
                n = self.rotate(n, side);
            }
            n = self.link(n, PARENT);
        }
    }
    /// Der äußerste Knoten unter `n` auf einer Seite
    unsafe fn outer(&self, mut n: Node, side: usize) -> Node {
        while n != 0 && self.link(n, side) != 0 {
            n = self.link(n, side);
        }
        n
    }
    /// Nachbar in der Reihenfolge: `RIGHT` der nächste, `LEFT` der vorige; 0 am Ende
    unsafe fn neighbour(&self, mut n: Node, side: usize) -> Node {
        let below = self.link(n, side);
        if below != 0 {
            return self.outer(below, LEFT + RIGHT - side);
        }
        loop {
            let up = self.link(n, PARENT);
            if up == self.anchor() {
                return 0;
            }
            if self.link(up, side) != n {
                return up;
            }
            n = up;
        }
    }
    /// Gefundener Knoten oder die Stelle, an die er gehört
    unsafe fn find(&self, data: usize) -> Result<Node, (Node, usize)> {
        let mut at = (self.anchor(), RIGHT);
        loop {
            let n = self.link(at.0, at.1);
            if n == 0 {
                return Err(at);
            }
            // RTL_GENERIC_COMPARE_RESULTS: GenericLessThan, GenericGreaterThan, GenericEqual
            match call_app(self.field(fields().compare), &[self.anchor(), data, n + head()]) as u32 {
                0 => at = (n, LEFT),
                1 => at = (n, RIGHT),
                _ => return Ok(n),
            }
        }
    }
    unsafe fn insert(&self, n: Node, at: (Node, usize)) {
        std::ptr::write_bytes(n as *mut u8, 0, head());
        self.set(n, PARENT, at.0);
        self.set(at.0, at.1, n);
        *self.num(fields().count) += 1;
        self.forget_order();
        self.rebalance(n);
    }
    unsafe fn remove(&self, n: Node) {
        let f = fields();
        // Eine laufende Aufzählung macht beim Vorgänger weiter
        if self.field(f.restart) == n {
            put_ptr(self.0.add(f.restart), self.neighbour(n, LEFT));
        }
        let (l, r) = (self.link(n, LEFT), self.link(n, RIGHT));
        let from = if l == 0 || r == 0 {
            self.replace(n, l | r);
            self.link(n, PARENT)
        } else {
            // Der Nachfolger hat kein linkes Kind und rückt an die Stelle
            let s = self.outer(r, LEFT);
            let mut from = self.link(s, PARENT);
            if from == n {
                from = s;
            } else {
                self.replace(s, self.link(s, RIGHT));
                self.set(s, RIGHT, r);
                self.set(r, PARENT, s);
            }
            self.set(s, LEFT, l);
            self.set(l, PARENT, s);
            self.replace(n, s);
            from
        };
        *self.num(f.count) -= 1;
        let d = self.num(f.deletes);
        *d = (*d).wrapping_add(1);
        self.forget_order();
        self.rebalance(from);
    }
    /// Merker für den Zugriff über die laufende Nummer
    unsafe fn forget_order(&self) {
        let f = fields();
        put_ptr(self.0.add(f.ordered), 0);
        *self.num(f.which) = 0;
    }
}
/// Zeiger auf die Daten, wie ihn das Programm bekommt
fn data_of(n: Node) -> usize {
    if n == 0 {
        0
    } else {
        n + head()
    }
}

unsafe extern "win64" fn RtlInitializeGenericTableAvl(t: *mut u8, compare: usize, allocate: usize, free: usize, context: usize) {
    let f = fields();
    std::ptr::write_bytes(t, 0, f.context + ptr_size());
    put_ptr(t, t as usize);
    for (at, v) in [(f.compare, compare), (f.allocate, allocate), (f.free, free), (f.context, context)] {
        put_ptr(t.add(at), v);
    }
}
/// Fügt eine Kopie ein; gibt es schon ein gleiches Element, kommt das vorhandene zurück
unsafe extern "win64" fn RtlInsertElementGenericTableAvl(t: *mut u8, data: *const u8, size: u32, new: *mut u8) -> usize {
    let tree = Tree(t);
    let (node, fresh) = match tree.find(data as usize) {
        Ok(n) => (n, false),
        Err(at) => {
            let n = call_app(tree.field(fields().allocate), &[t as usize, head() + size as usize]);
            // 32 Bit: Adressen über 2 GiB kommen mit Vorzeichen zurück
            let n = if wow::active() { n as u32 as usize } else { n };
            if n != 0 {
                tree.insert(n, at);
                std::ptr::copy_nonoverlapping(data, (n + head()) as *mut u8, size as usize);
            }
            (n, n != 0)
        }
    };
    if !new.is_null() {
        *new = fresh as u8;
    }
    data_of(node)
}
unsafe extern "win64" fn RtlDeleteElementGenericTableAvl(t: *mut u8, data: usize) -> u8 {
    let tree = Tree(t);
    match tree.find(data) {
        Ok(n) => {
            tree.remove(n);
            call_app(tree.field(fields().free), &[t as usize, n]);
            1
        }
        Err(_) => 0,
    }
}
unsafe extern "win64" fn RtlLookupElementGenericTableAvl(t: *mut u8, data: usize) -> usize {
    data_of(Tree(t).find(data).unwrap_or(0))
}
/// `key` merkt sich den zuletzt gelieferten Knoten, NULL fängt vorn an
unsafe extern "win64" fn RtlEnumerateGenericTableWithoutSplayingAvl(t: *mut u8, key: *mut u8) -> usize {
    let tree = Tree(t);
    let n = match get_ptr(key) {
        0 => tree.outer(tree.root(), LEFT),
        last => tree.neighbour(last, RIGHT),
    };
    if n != 0 {
        put_ptr(key, n);
    }
    data_of(n)
}
/// Wie oben, der Merker steht in der Tabelle selbst
unsafe extern "win64" fn RtlEnumerateGenericTableAvl(t: *mut u8, restart: u8) -> usize {
    let key = t.add(fields().restart);
    if restart != 0 {
        put_ptr(key, 0);
    }
    RtlEnumerateGenericTableWithoutSplayingAvl(t, key)
}
unsafe extern "win64" fn RtlGetElementGenericTableAvl(t: *mut u8, index: u32) -> usize {
    let tree = Tree(t);
    let mut n = tree.outer(tree.root(), LEFT);
    for _ in 0..index {
        if n == 0 {
            break;
        }
        n = tree.neighbour(n, RIGHT);
    }
    data_of(n)
}
unsafe extern "win64" fn RtlNumberGenericTableElementsAvl(t: *mut u8) -> u32 {
    *Tree(t).num(fields().count)
}
unsafe extern "win64" fn RtlIsGenericTableEmptyAvl(t: *mut u8) -> u8 {
    (*Tree(t).num(fields().count) == 0) as u8
}

pub fn exports() -> super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![
        RtlDeleteElementGenericTableAvl,
        RtlEnumerateGenericTableAvl,
        RtlEnumerateGenericTableWithoutSplayingAvl,
        RtlGetElementGenericTableAvl,
        RtlInitializeGenericTableAvl,
        RtlInsertElementGenericTableAvl,
        RtlIsGenericTableEmptyAvl,
        RtlLookupElementGenericTableAvl,
        RtlNumberGenericTableElementsAvl,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    extern "win64" fn rank(_t: usize, a: *const u32, b: *const u32) -> u32 {
        // SAFETY: Der Baum reicht nur Zeiger auf die Zahlen dieses Tests herein.
        let (a, b) = unsafe { (a.read_unaligned(), b.read_unaligned()) };
        match a.cmp(&b) {
            std::cmp::Ordering::Less => 0,
            std::cmp::Ordering::Greater => 1,
            std::cmp::Ordering::Equal => 2,
        }
    }
    extern "win64" fn hand_out(_t: usize, n: u32) -> *mut u8 {
        // SAFETY: Speicher anzufordern hat keine Vorbedingung.
        unsafe { super::super::heap::malloc(n as usize) }
    }
    extern "win64" fn give_back(_t: usize, p: *mut u8) {
        // SAFETY: `p` stammt aus `allocate`.
        unsafe { super::super::heap::free(p) }
    }

    /// Prüft Höhen, Elternzeiger und Ausgleich; liefert die Höhe
    unsafe fn check(t: &Tree, n: Node, up: Node) -> i8 {
        if n == 0 {
            return 0;
        }
        assert_eq!(t.link(n, PARENT), up);
        let (l, r) = (check(t, t.link(n, LEFT), n), check(t, t.link(n, RIGHT), n));
        assert!((l - r).abs() <= 1);
        assert_eq!(t.height(n), 1 + l.max(r));
        1 + l.max(r)
    }

    #[test]
    fn behaves_like_a_sorted_set() {
        let mut room = [0u64; 32];
        let t = room.as_mut_ptr() as *mut u8;
        let mut model = BTreeSet::new();
        let mut x = 12345u32;
        // SAFETY: `room` ist größer als RTL_AVL_TABLE, die Rückrufe haben die verlangte Form.
        unsafe {
            RtlInitializeGenericTableAvl(t, rank as *const () as usize, hand_out as *const () as usize, give_back as *const () as usize, 7);
            for _ in 0..4000 {
                x = x.wrapping_mul(1_103_515_245).wrapping_add(12345);
                let v = x >> 16 & 0xFF;
                let p = &v as *const u32;
                if x >> 30 & 1 == 0 {
                    let mut new = 9;
                    let at = RtlInsertElementGenericTableAvl(t, p as *const u8, 4, &mut new);
                    assert_eq!((at as *const u32).read_unaligned(), v);
                    assert_eq!(new == 1, model.insert(v));
                } else {
                    assert_eq!(RtlDeleteElementGenericTableAvl(t, p as usize) == 1, model.remove(&v));
                }
                let tree = Tree(t);
                check(&tree, tree.root(), tree.anchor());
                assert_eq!(RtlNumberGenericTableElementsAvl(t) as usize, model.len());
                assert_eq!(RtlLookupElementGenericTableAvl(t, p as usize) != 0, model.contains(&v));
            }
            // Löschen während der Aufzählung: Es fehlt keiner und keiner kommt doppelt
            let (mut seen, mut first) = (Vec::new(), 1);
            loop {
                let d = RtlEnumerateGenericTableAvl(t, first);
                if d == 0 {
                    break;
                }
                first = 0;
                let v = (d as *const u32).read_unaligned();
                seen.push(v);
                if v % 3 == 0 {
                    RtlDeleteElementGenericTableAvl(t, d);
                }
            }
            assert_eq!(seen, model.iter().copied().collect::<Vec<_>>());
            for v in model {
                RtlDeleteElementGenericTableAvl(t, &v as *const u32 as usize);
            }
            assert_eq!(RtlIsGenericTableEmptyAvl(t), 1);
        }
    }
}
