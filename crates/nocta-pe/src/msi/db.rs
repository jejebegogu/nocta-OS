//! MSI-Paket als Datenbank: alle Tabellen im Speicher, Datenströme auf Abruf.
//!
//! Das Dateiformat (OLE-Verbunddatei mit Zeichenkettenspeicher und Tabellenströmen) liest die
//! Bibliothek `msi`. Hier kommt dazu, was der Installer braucht: Zugriff nach Spaltennamen und die
//! Abfragesprache der msi.dll (`SELECT … FROM … WHERE …`, siehe `query`).

use std::collections::BTreeMap;
use std::io::{self, Read, Seek};
use std::path::Path;

#[derive(Debug, Clone, PartialEq)]
pub enum Val {
    Null,
    Int(i32),
    Str(String),
    /// Datenstrom (Spalten vom Typ „Object“): Name des Stroms
    Stream(String),
}

impl Val {
    pub fn text(&self) -> String {
        match self {
            Val::Null => String::new(),
            Val::Int(i) => i.to_string(),
            Val::Str(s) | Val::Stream(s) => s.clone(),
        }
    }
    pub fn int(&self) -> Option<i32> {
        match self {
            Val::Int(i) => Some(*i),
            Val::Str(s) => s.trim().parse().ok(),
            _ => None,
        }
    }
    pub fn is_null(&self) -> bool {
        matches!(self, Val::Null) || matches!(self, Val::Str(s) if s.is_empty())
    }
}

#[derive(Debug, Clone)]
pub struct Column {
    pub name: String,
    /// Typ wie MsiViewGetColumnInfo(MSICOLINFO_TYPES): „s72“, „I2“, „V0“ …
    pub kind: String,
    pub key: bool,
}

#[derive(Debug, Clone, Default)]
pub struct Table {
    pub columns: Vec<Column>,
    pub rows: Vec<Vec<Val>>,
}

/// Eine Zeile mit Zugriff nach Spaltennamen
#[derive(Clone, Copy)]
pub struct Row<'a> {
    table: &'a Table,
    vals: &'a [Val],
}

impl<'a> Row<'a> {
    fn get(&self, col: &str) -> &'a Val {
        const NULL: &Val = &Val::Null;
        self.table.columns.iter().position(|c| c.name == col).and_then(|i| self.vals.get(i)).unwrap_or(NULL)
    }
    /// Text der Spalte, leer bei NULL
    pub fn s(&self, col: &str) -> String {
        self.get(col).text()
    }
    pub fn opt(&self, col: &str) -> Option<String> {
        let v = self.get(col);
        (!v.is_null()).then(|| v.text())
    }
    pub fn i(&self, col: &str) -> i32 {
        self.get(col).int().unwrap_or(0)
    }
    pub fn opt_i(&self, col: &str) -> Option<i32> {
        self.get(col).int()
    }
}

/// Angaben aus dem SummaryInformation-Strom
#[derive(Debug, Clone, Default)]
pub struct Summary {
    /// PID_TEMPLATE: Plattform („x64“, „Intel“, „Arm64“)
    pub arch: String,
    pub languages: Vec<u16>,
    pub title: String,
    pub subject: String,
    pub author: String,
    pub comments: String,
    /// PID_REVNUMBER: Paketcode
    pub package_code: String,
    pub word_count: i32,
    pub page_count: i32,
}

pub struct Db {
    pub tables: BTreeMap<String, Table>,
    pub summary: Summary,
    /// Offen gehalten: beim Entfernen verschwindet das Paket, bevor die letzten Aktionen laufen
    file: std::sync::Mutex<std::fs::File>,
}

impl Db {
    pub fn open(path: &Path) -> io::Result<Db> {
        let file = std::fs::File::open(path)?;
        let mut p = msi::Package::open(file.try_clone()?)?;
        let names: Vec<String> = p.tables().map(|t| t.name().to_string()).collect();
        let mut tables = BTreeMap::new();
        for name in names {
            let rows = p.select_rows(msi::Select::table(name.clone()))?;
            let columns: Vec<Column> = rows.columns().iter().map(column).collect();
            let rows = rows
                .map(|r| {
                    let mut vals: Vec<Val> = (0..r.len())
                        .map(|i| match &r[i] {
                            msi::Value::Null => Val::Null,
                            // Name des Stroms folgt unten aus den Schlüsselspalten
                            msi::Value::Binary => Val::Int(1),
                            msi::Value::Int(i) => Val::Int(*i),
                            msi::Value::Str(s) => Val::Str(s.clone()),
                        })
                        .collect();
                    // Datenströme heißen „Tabelle.Schlüssel1.Schlüssel2…“
                    let keys: Vec<String> = columns.iter().zip(&vals).filter(|(c, _)| c.key).map(|(_, v)| v.text()).collect();
                    for (c, v) in columns.iter().zip(vals.iter_mut()) {
                        if c.kind.eq_ignore_ascii_case("v0") && *v != Val::Null {
                            *v = Val::Stream(format!("{name}.{}", keys.join(".")));
                        }
                    }
                    vals
                })
                .collect();
            tables.insert(name, Table { columns, rows });
        }
        let s = p.summary_info();
        let summary = Summary {
            arch: s.arch().unwrap_or("").to_string(),
            languages: s.languages().iter().map(|l| u16::from(*l)).collect(),
            title: s.title().unwrap_or("").to_string(),
            subject: s.subject().unwrap_or("").to_string(),
            author: s.author().unwrap_or("").to_string(),
            comments: s.comments().unwrap_or("").to_string(),
            package_code: s.uuid().map(|u| format!("{{{}}}", u.to_string().to_uppercase())).unwrap_or_default(),
            word_count: s.word_count().unwrap_or(0),
            page_count: s.page_count().unwrap_or(0),
        };
        Ok(Db { tables, summary, file: std::sync::Mutex::new(file) })
    }

    pub fn rows(&self, table: &str) -> impl Iterator<Item = Row<'_>> {
        self.tables.get(table).into_iter().flat_map(|t| t.rows.iter().map(move |r| Row { table: t, vals: r }))
    }
    /// Erste Zeile, deren Spalte `col` den Text `key` hat
    pub fn find(&self, table: &str, col: &str, key: &str) -> Option<Row<'_>> {
        self.rows(table).find(|r| matches!(r.get(col), Val::Str(s) if s == key))
    }
    pub fn property(&self, name: &str) -> Option<String> {
        self.find("Property", "Property", name).map(|r| r.s("Value"))
    }
    pub fn stream(&self, name: &str) -> io::Result<Vec<u8>> {
        let mut f = self.file.lock().unwrap().try_clone()?;
        f.rewind()?;
        let mut p = msi::Package::open(f)?;
        let mut out = Vec::new();
        p.read_stream(name)?.read_to_end(&mut out)?;
        Ok(out)
    }
}

/// Spaltentyp in der Schreibweise der msi.dll: Kleinbuchstabe = nicht NULL-fähig, Großbuchstabe =
/// NULL erlaubt; s/l Text (l lokalisierbar), i Zahl, v Datenstrom
fn column(c: &msi::Column) -> Column {
    let binary = matches!(c.category(), Some(msi::Category::Binary));
    let (letter, n) = match c.coltype() {
        msi::ColumnType::Binary => ('v', 0),
        _ if binary => ('v', 0),
        msi::ColumnType::Int16 => ('i', 2),
        msi::ColumnType::Int32 => ('i', 4),
        msi::ColumnType::Str(n) => (if c.is_localizable() { 'l' } else { 's' }, n),
    };
    let letter = if c.is_nullable() { letter.to_ascii_uppercase() } else { letter };
    Column { name: c.name().to_string(), kind: format!("{letter}{n}"), key: c.is_primary_key() }
}

/// Ist die Datei eine OLE-Verbunddatei mit der Klassen-ID eines Installer-Pakets?
pub fn is_package(path: &Path) -> bool {
    let Ok(mut f) = std::fs::File::open(path) else { return false };
    let mut magic = [0u8; 8];
    if f.read_exact(&mut magic).is_err() || magic != [0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1] || f.rewind().is_err() {
        return false;
    }
    msi::Package::open(f).is_ok_and(|p| p.package_type() == msi::PackageType::Installer)
}

// ---- Abfragen -------------------------------------------------------------------------------

/// Ergebnis einer Abfrage: Spalten und Zeilen
#[derive(Debug, Clone, Default)]
pub struct Rows {
    pub columns: Vec<Column>,
    pub rows: Vec<Vec<Val>>,
}

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    /// Wort oder `Name in Rückstrichen`
    Name(String),
    Str(String),
    Int(i32),
    Op(&'static str),
}

fn lex(sql: &str) -> Option<Vec<Tok>> {
    let c: Vec<char> = sql.chars().collect();
    let mut i = 0;
    let mut out = Vec::new();
    while i < c.len() {
        match c[i] {
            ' ' | '\t' | '\r' | '\n' => i += 1,
            q @ ('`' | '\'') => {
                let end = (i + 1..c.len()).find(|&k| c[k] == q)?;
                let s: String = c[i + 1..end].iter().collect();
                out.push(if q == '`' { Tok::Name(s) } else { Tok::Str(s) });
                i = end + 1;
            }
            d if d.is_ascii_digit() || d == '-' => {
                let end = (i + 1..c.len()).find(|&k| !c[k].is_ascii_digit()).unwrap_or(c.len());
                out.push(Tok::Int(c[i..end].iter().collect::<String>().parse().ok()?));
                i = end;
            }
            a if a.is_alphanumeric() || a == '_' => {
                let end = (i + 1..c.len()).find(|&k| !(c[k].is_alphanumeric() || c[k] == '_')).unwrap_or(c.len());
                out.push(Tok::Name(c[i..end].iter().collect()));
                i = end;
            }
            _ => {
                let two: String = c[i..(i + 2).min(c.len())].iter().collect();
                let ops = ["<>", "<=", ">=", "=", "<", ">", "(", ")", ",", ".", "*", "?"];
                let op = ops.into_iter().find(|o| two.starts_with(o))?;
                out.push(Tok::Op(op));
                i += op.len();
            }
        }
    }
    Some(out)
}

#[derive(Debug, Clone)]
enum Operand {
    /// Spalte: Index in der verbundenen Zeile
    Col(usize),
    Lit(Val),
    /// `?`: Feld aus dem übergebenen Datensatz
    Param(usize),
}
#[derive(Debug, Clone)]
enum Cond {
    And(Box<Cond>, Box<Cond>),
    Or(Box<Cond>, Box<Cond>),
    Cmp(Operand, &'static str, Operand),
    /// `IS NULL` bzw. (true) `IS NOT NULL`
    Null(Operand, bool),
}

/// Geprüfte SELECT-Abfrage
#[derive(Debug, Clone)]
pub struct Query {
    tables: Vec<String>,
    /// Verbundene Spalten aller Tabellen
    all: Vec<Column>,
    pick: Vec<usize>,
    filter: Option<Cond>,
    order: Vec<usize>,
    distinct: bool,
}

impl Query {
    pub fn columns(&self) -> Vec<Column> {
        self.pick.iter().map(|&i| self.all[i].clone()).collect()
    }
}

struct Parser<'a> {
    toks: Vec<Tok>,
    at: usize,
    db: &'a Db,
    tables: Vec<String>,
    params: usize,
}

impl Parser<'_> {
    fn word(&mut self, w: &str) -> bool {
        let hit = matches!(self.toks.get(self.at), Some(Tok::Name(n)) if n.eq_ignore_ascii_case(w));
        self.at += hit as usize;
        hit
    }
    fn op(&mut self, o: &str) -> bool {
        let hit = matches!(self.toks.get(self.at), Some(Tok::Op(x)) if *x == o);
        self.at += hit as usize;
        hit
    }
    fn name(&mut self) -> Option<String> {
        let Some(Tok::Name(n)) = self.toks.get(self.at) else { return None };
        self.at += 1;
        Some(n.clone())
    }
    /// `Spalte` oder `Tabelle`.`Spalte`; manche Pakete schreiben beides in ein Paar Rückstriche
    fn column_name(&mut self) -> Option<(Option<String>, String)> {
        let a = self.name()?;
        if self.op(".") {
            return Some((Some(a), self.name()?));
        }
        Some(match a.split_once('.') {
            Some((t, c)) => (Some(t.to_string()), c.to_string()),
            None => (None, a),
        })
    }
    fn resolve(&self, (table, col): &(Option<String>, String)) -> Option<usize> {
        let mut base = 0;
        for t in &self.tables {
            let cols = &self.db.tables.get(t)?.columns;
            if table.as_ref().is_none_or(|w| w == t) {
                if let Some(i) = cols.iter().position(|c| c.name == *col) {
                    return Some(base + i);
                }
            }
            base += cols.len();
        }
        None
    }
    fn operand(&mut self) -> Option<Operand> {
        match self.toks.get(self.at)?.clone() {
            Tok::Int(i) => {
                self.at += 1;
                Some(Operand::Lit(Val::Int(i)))
            }
            Tok::Str(s) => {
                self.at += 1;
                Some(Operand::Lit(if s.is_empty() { Val::Null } else { Val::Str(s) }))
            }
            Tok::Op("?") => {
                self.at += 1;
                self.params += 1;
                Some(Operand::Param(self.params - 1))
            }
            _ => {
                let c = self.column_name()?;
                self.resolve(&c).map(Operand::Col)
            }
        }
    }
    fn or(&mut self) -> Option<Cond> {
        let mut a = self.and()?;
        while self.word("OR") {
            a = Cond::Or(Box::new(a), Box::new(self.and()?));
        }
        Some(a)
    }
    fn and(&mut self) -> Option<Cond> {
        let mut a = self.term()?;
        while self.word("AND") {
            a = Cond::And(Box::new(a), Box::new(self.term()?));
        }
        Some(a)
    }
    fn term(&mut self) -> Option<Cond> {
        if self.op("(") {
            let c = self.or()?;
            return self.op(")").then_some(c);
        }
        let a = self.operand()?;
        if self.word("IS") {
            let not = self.word("NOT");
            return self.word("NULL").then_some(Cond::Null(a, not));
        }
        let Some(Tok::Op(o @ ("=" | "<>" | "<" | ">" | "<=" | ">="))) = self.toks.get(self.at).cloned() else { return None };
        self.at += 1;
        Some(Cond::Cmp(a, o, self.operand()?))
    }
}

impl Cond {
    fn test(&self, row: &[Val], params: &[Val]) -> bool {
        let value = |o: &Operand| match o {
            Operand::Col(i) => row.get(*i).cloned().unwrap_or(Val::Null),
            Operand::Lit(v) => v.clone(),
            Operand::Param(i) => params.get(*i).cloned().unwrap_or(Val::Null),
        };
        match self {
            Cond::And(a, b) => a.test(row, params) && b.test(row, params),
            Cond::Or(a, b) => a.test(row, params) || b.test(row, params),
            Cond::Null(o, not) => value(o).is_null() != *not,
            Cond::Cmp(a, op, b) => {
                let (a, b) = (value(a), value(b));
                let ord = match (&a, &b) {
                    (Val::Int(x), Val::Int(y)) => x.cmp(y),
                    _ => a.text().cmp(&b.text()),
                };
                match *op {
                    "=" => ord.is_eq(),
                    "<>" => ord.is_ne(),
                    "<" => ord.is_lt(),
                    ">" => ord.is_gt(),
                    "<=" => ord.is_le(),
                    _ => ord.is_ge(),
                }
            }
        }
    }
}

impl Db {
    /// SELECT-Abfrage prüfen (MsiDatabaseOpenView). `None` bei Syntaxfehler, unbekannter Tabelle
    /// oder Spalte und bei anderen Anweisungen als SELECT.
    pub fn prepare(&self, sql: &str) -> Option<Query> {
        let mut p = Parser { toks: lex(sql)?, at: 0, db: self, tables: vec![], params: 0 };
        if !p.word("SELECT") {
            return None;
        }
        let distinct = p.word("DISTINCT");
        let mut wanted = Vec::new();
        let star = p.op("*");
        if !star {
            loop {
                wanted.push(p.column_name()?);
                if !p.op(",") {
                    break;
                }
            }
        }
        if !p.word("FROM") {
            return None;
        }
        loop {
            let t = p.name()?;
            self.tables.get(&t)?;
            p.tables.push(t);
            if !p.op(",") {
                break;
            }
        }
        let filter = if p.word("WHERE") { Some(p.or()?) } else { None };
        let mut order = Vec::new();
        if p.word("ORDER") {
            if !p.word("BY") {
                return None;
            }
            loop {
                let c = p.column_name()?;
                order.push(p.resolve(&c)?);
                if !p.op(",") {
                    break;
                }
            }
        }
        if p.at != p.toks.len() {
            return None;
        }
        let all: Vec<Column> = p.tables.iter().flat_map(|t| self.tables[t].columns.clone()).collect();
        let pick = if star { (0..all.len()).collect() } else { wanted.iter().map(|w| p.resolve(w)).collect::<Option<Vec<_>>>()? };
        Some(Query { tables: p.tables, all, pick, filter, order, distinct })
    }

    pub fn run(&self, q: &Query, params: &[Val]) -> Rows {
        // Verbund: jede Zeile mit jeder; die Tabellen in Paketen sind klein genug
        let mut joined: Vec<Vec<Val>> = vec![vec![]];
        for (n, t) in q.tables.iter().enumerate() {
            let rows = &self.tables[t].rows;
            let last = n + 1 == q.tables.len();
            let mut next = Vec::new();
            for left in &joined {
                for r in rows {
                    let row: Vec<Val> = left.iter().chain(r).cloned().collect();
                    if !last || q.filter.as_ref().is_none_or(|f| f.test(&row, params)) {
                        next.push(row);
                    }
                }
            }
            joined = next;
        }
        if !q.order.is_empty() {
            joined.sort_by(|a, b| {
                let by = q.order.iter().map(|&i| match (&a[i], &b[i]) {
                    (Val::Int(x), Val::Int(y)) => x.cmp(y),
                    (x, y) => x.text().cmp(&y.text()),
                });
                by.fold(std::cmp::Ordering::Equal, |acc, o| acc.then(o))
            });
        }
        let mut rows: Vec<Vec<Val>> = joined.iter().map(|r| q.pick.iter().map(|&i| r[i].clone()).collect()).collect();
        if q.distinct {
            let mut seen: Vec<Vec<Val>> = Vec::new();
            rows.retain(|r| !seen.contains(r) && (seen.push(r.clone()), true).1);
        }
        Rows { columns: q.pick.iter().map(|&i| q.all[i].clone()).collect(), rows }
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    pub fn sample(name: &str) -> std::path::PathBuf {
        let path = std::env::temp_dir().join(format!("nocta-msi-{name}-{}.msi", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let f = std::fs::File::options().read(true).write(true).create(true).truncate(true).open(&path).unwrap();
        let mut p = msi::Package::create(msi::PackageType::Installer, f).unwrap();
        let s = |n: &str| msi::Column::build(n).primary_key().string(72);
        p.create_table("Property", vec![s("Property"), msi::Column::build("Value").nullable().string(0)]).unwrap();
        p.create_table("Feature", vec![s("Feature"), msi::Column::build("Level").int16()]).unwrap();
        let row = |a: &str, b: &str| vec![msi::Value::Str(a.into()), msi::Value::Str(b.into())];
        p.insert_rows(msi::Insert::into("Property").rows(vec![row("UpgradeCode", "{U}"), row("ProductName", "Probe"), row("Z", "Main")]))
            .unwrap();
        p.insert_rows(msi::Insert::into("Feature").rows(vec![
            vec![msi::Value::Str("Main".into()), msi::Value::Int(1)],
            vec![msi::Value::Str("Extra".into()), msi::Value::Int(200)],
        ]))
        .unwrap();
        p.flush().unwrap();
        path
    }

    #[test]
    fn select_like_msi_dll() {
        let path = sample("abfrage");
        assert!(is_package(&path));
        let db = Db::open(&path).unwrap();
        assert_eq!(db.property("ProductName").as_deref(), Some("Probe"));
        let get = |sql: &str, params: &[Val]| db.prepare(sql).map(|q| db.run(&q, params).rows);
        let s = |t: &str| Val::Str(t.into());
        assert_eq!(get("SELECT `Value` FROM `Property` WHERE `Property` = 'UpgradeCode'", &[]), Some(vec![vec![s("{U}")]]));
        assert_eq!(get("SELECT Value FROM Property WHERE Property=?", &[s("Z")]), Some(vec![vec![s("Main")]]));
        assert_eq!(get("SELECT `Feature` FROM `Feature` WHERE `Level` > 1 OR `Level`=-5", &[]), Some(vec![vec![s("Extra")]]));
        assert_eq!(
            get("SELECT `Feature`.`Level` FROM `Property`, `Feature` WHERE `Property`.`Value`=`Feature`.`Feature`", &[]),
            Some(vec![vec![Val::Int(1)]])
        );
        assert_eq!(get("SELECT `Feature` FROM `Feature` ORDER BY `Level`", &[]).unwrap()[1], vec![s("Extra")]);
        assert!(get("SELECT `Nix` FROM `Property`", &[]).is_none());
        assert!(get("SELECT * FROM `Fehlt`", &[]).is_none());
        assert!(get("DELETE FROM `Property`", &[]).is_none());
        assert_eq!(db.prepare("SELECT * FROM `Feature`").unwrap().all[1].kind, "i2");
        let _ = std::fs::remove_file(path);
    }
}
