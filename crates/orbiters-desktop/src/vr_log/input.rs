//! A separate, local input history. Keep two generations. Limit noisy repeated
//! events in bytes so they cannot evict yesterday's diagnosis. Credit is in
//! each record so restarting the overlay cannot start another burst.
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::time::Instant;

pub(super) const FILE: &str = "vr-input.log";
const LIMIT: u64 = 32 * 1024 * 1024;
const RATE: u64 = 180;
const BURST: u64 = 256 * 1024;
const RECORD: usize = 512;

struct Budget {
    credit: u64,
    at: Instant,
    missed: u64,
}

impl Budget {
    fn resume(path: &Path, at: Instant) -> std::io::Result<Self> {
        let mut file = std::fs::OpenOptions::new().create(true).append(true).read(true).open(path)?;
        let len = file.metadata()?.len();
        let mut tail = Vec::new();
        file.seek(SeekFrom::Start(len.saturating_sub((2 * RECORD) as u64)))?;
        file.read_to_end(&mut tail)?;
        let credit = if len == 0 { BURST } else {
            tail.rsplit(|&c| c == b'\n').find_map(|line| {
                let digits = std::str::from_utf8(line.get(..6)?).ok()?;
                digits.parse::<u64>().ok()
            }).unwrap_or(0).min(BURST)
        };
        Ok(Self { credit, at, missed: 0 })
    }

    fn record(&mut self, now: Instant, text: &str) -> Option<String> {
        let seconds = now.saturating_duration_since(self.at).as_secs();
        self.at += std::time::Duration::from_secs(seconds);
        self.credit = BURST.min(self.credit + seconds * RATE);
        let mut row = format!("000000 skipped {} {}", self.missed, text); // i18n: not shown (diagnostics)
        if row.len() > RECORD || row.len() as u64 > self.credit {
            self.missed += 1;
            return None;
        }
        self.missed = 0;
        self.credit -= row.len() as u64;
        row.replace_range(..6, &format!("{:06}", self.credit));
        Some(row)
    }
}

pub(super) fn write(dir: &Path, items: &[super::Item]) -> std::io::Result<()> {
    use orbiters_core::locks::Locked;
    static BUDGET: std::sync::Mutex<Option<Budget>> = std::sync::Mutex::new(None);
    let path = dir.join(FILE);
    let mut budget = BUDGET.locked();
    if budget.is_none() { *budget = Some(Budget::resume(&path, Instant::now())?); }
    let budget = budget.as_mut().unwrap();
    let mut len = std::fs::metadata(&path).map_or(0, |m| m.len());
    for item in items {
        let Some(row) = budget.record(Instant::now(), &item.text) else { continue };
        if len + row.len() as u64 > LIMIT {
            std::fs::rename(&path, path.with_extension("old.log"))?;
            len = 0;
        }
        std::fs::OpenOptions::new().create(true).append(true).open(&path)?.write_all(row.as_bytes())?;
        len += row.len() as u64;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rotation_replaces_only_the_older_generation_and_keeps_complete_records() {
        let dir = super::super::tests::scratch("input-rotate");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(FILE);
        let old = path.with_extension("old.log");
        std::fs::write(&old, "previous").unwrap();
        let mut file = std::fs::File::create(&path).unwrap();
        file.seek(SeekFrom::Start(LIMIT - 21)).unwrap();
        file.write_all(b"\n260000 menu sample!\n").unwrap();
        drop(file);
        super::super::write_batch(&dir, &[super::super::Item { file: FILE, rotate_at: None, text: "menu up\n".into() }]);
        assert_eq!(std::fs::metadata(old).unwrap().len(), LIMIT);
        assert!(std::fs::read_to_string(path).unwrap().ends_with("menu up\n"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn even_a_full_burst_and_48_hours_fit_in_the_previous_generation() {
        assert!(BURST + RATE * 48 * 3600 + (RECORD as u64) < LIMIT);
        let dir = super::super::tests::scratch("input-retention");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(FILE);
        let now = Instant::now();
        let mut budget = Budget::resume(&path, now).unwrap();
        let mut rows = String::new();
        while let Some(row) = budget.record(now, "menu down left\n") { rows.push_str(&row); }
        std::fs::write(&path, rows).unwrap();
        let mut resumed = Budget::resume(&path, now).unwrap();
        assert!(resumed.record(now, "menu down left\n").is_none());
        let next = resumed.record(now + std::time::Duration::from_secs(1), "menu up left\n").unwrap();
        assert!(next.contains("skipped 1"));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
