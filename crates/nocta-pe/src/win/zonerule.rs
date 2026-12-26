//! Zeitzonen, die ein Programm selbst mitbringt (TIME_ZONE_INFORMATION).
//!
//! Quelle: Microsoft-Dokumentation „TIME_ZONE_INFORMATION“, „SystemTimeToTzSpecificLocalTime“ und
//! „TzSpecificLocalTimeToSystemTime“.

use super::nls::{ft_to_st, st_to_ft};

/// SYSTEMTIME: Jahr, Monat, Wochentag, Tag, Stunde, Minute, Sekunde, Millisekunde
type Time = [u16; 8];
const MINUTE: i64 = 600_000_000;
const DAY: i64 = 1440 * MINUTE;

/// Abstände in Minuten: UTC = Ortszeit + Abstand
pub struct Zone {
    normal: i32,
    summer: i32,
    /// Umstellung auf Sommerzeit und zurück, beide in der Ortszeit unmittelbar davor
    change: Option<(Time, Time)>,
}

/// Zeitpunkt einer Umstellung im Jahr `year` (100 ns seit 1601)
fn moment(rule: &Time, year: u16) -> Option<i64> {
    let [fixed, month, weekday, day, hour, minute, second, milli] = *rule;
    if fixed != 0 {
        // Ein festes Datum gilt nur in seinem Jahr
        return st_to_ft(rule).filter(|_| fixed == year).map(|t| t as i64);
    }
    if !(1..=5).contains(&day) || weekday > 6 {
        return None;
    }
    let first = st_to_ft(&[year, month, 0, 1, hour, minute, second, milli])? as i64;
    let starts_on = (first / DAY + 1) % 7; // Der 1. Januar 1601 war ein Montag
    let mut at = first + ((weekday as i64 - starts_on).rem_euclid(7) + 7 * (day as i64 - 1)) * DAY;
    // Die fünfte Woche meint die letzte
    while ft_to_st(at as u64)?[1] != month {
        at -= 7 * DAY;
    }
    Some(at)
}

impl Zone {
    /// # Safety
    /// `p` zeigt auf eine TIME_ZONE_INFORMATION (172 Byte).
    pub unsafe fn read(p: *const u8) -> Zone {
        let number = |at: usize| (p.add(at) as *const i32).read_unaligned();
        let time = |at: usize| (p.add(at) as *const Time).read_unaligned();
        let (bias, back, forth) = (number(0), time(68), time(152));
        if back[1] == 0 || forth[1] == 0 {
            return Zone { normal: bias, summer: bias, change: None };
        }
        Zone { normal: bias.wrapping_add(number(84)), summer: bias.wrapping_add(number(168)), change: Some((forth, back)) }
    }
    /// Gilt Sommerzeit? `t` ist um `forth` und `back` Minuten gegen die Ortszeit vor der jeweiligen Umstellung verschoben.
    fn is_summer(&self, t: i64, year: u16, forth: i32, back: i32) -> bool {
        let Some((f, b)) = &self.change else { return false };
        let (Some(f), Some(b)) = (moment(f, year), moment(b, year)) else { return false };
        let (f, b) = (f + forth as i64 * MINUTE, b + back as i64 * MINUTE);
        if f < b {
            (f..b).contains(&t)
        } else {
            !(b..f).contains(&t) // Südhalbkugel: Sommer über den Jahreswechsel
        }
    }
    pub fn to_local(&self, utc: &Time) -> Option<Time> {
        let t = st_to_ft(utc)? as i64;
        let year = ft_to_st((t - self.normal as i64 * MINUTE) as u64)?[0];
        let bias = if self.is_summer(t, year, self.normal, self.summer) { self.summer } else { self.normal };
        ft_to_st((t - bias as i64 * MINUTE) as u64)
    }
    /// Die doppelte Stunde im Herbst zählt als Sommerzeit.
    pub fn to_utc(&self, local: &Time) -> Option<Time> {
        let t = st_to_ft(local)? as i64;
        let bias = if self.is_summer(t, local[0], 0, 0) { self.summer } else { self.normal };
        ft_to_st((t + bias as i64 * MINUTE) as u64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changes_on_the_right_day() {
        // New York: zweiter Sonntag im März, erster im November, je 2 Uhr
        let z = Zone { normal: 300, summer: 240, change: Some(([0, 3, 0, 2, 2, 0, 0, 0], [0, 11, 0, 1, 2, 0, 0, 0])) };
        let clock = |t: Option<Time>| t.map(|t| (t[1], t[3], t[4], t[5]));
        for (utc, local) in [
            ([2026, 3, 0, 8, 6, 59, 0, 0], (3, 8, 1, 59)),
            ([2026, 3, 0, 8, 7, 0, 0, 0], (3, 8, 3, 0)),
            ([2026, 11, 0, 1, 5, 59, 0, 0], (11, 1, 1, 59)),
            ([2026, 11, 0, 1, 7, 0, 0, 0], (11, 1, 2, 0)),
            ([2027, 1, 0, 1, 4, 0, 0, 0], (12, 31, 23, 0)),
        ] {
            assert_eq!(clock(z.to_local(&utc)), Some(local), "{utc:?}");
            let back = z.to_local(&utc).and_then(|l| z.to_utc(&l));
            assert_eq!(clock(back), clock(Some(utc)), "{utc:?}");
        }
        // Sydney: erster Sonntag im Oktober bis erster im April
        let z = Zone { normal: -600, summer: -660, change: Some(([0, 10, 0, 1, 2, 0, 0, 0], [0, 4, 0, 1, 3, 0, 0, 0])) };
        assert_eq!(clock(z.to_local(&[2026, 1, 0, 10, 0, 0, 0, 0])), Some((1, 10, 11, 0)));
        assert_eq!(clock(z.to_local(&[2026, 7, 0, 10, 0, 0, 0, 0])), Some((7, 10, 10, 0)));
        // „Fünfter“ Sonntag im März 2026 ist der 29.
        assert_eq!(moment(&[0, 3, 0, 5, 1, 0, 0, 0], 2026), st_to_ft(&[2026, 3, 0, 29, 1, 0, 0, 0]).map(|t| t as i64));
    }
}
