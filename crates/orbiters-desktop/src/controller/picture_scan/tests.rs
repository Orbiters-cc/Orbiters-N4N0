//! What may go to the Recycle Bin, each condition broken alone; on folders of the test's own, with a folder for the bin.

use super::*;

pub(crate) fn name(second: u32) -> String {
    format!("VRChat_2026-12-24_16-02-{second:02}.123_1920x1080.png")
}

/// A picture of a grey world with a poster of `text` in it (none: no code); smaller than VRChat's, whose size only its name says here.
pub(crate) fn picture(text: Option<&str>) -> image::RgbaImage {
    let mut out = image::RgbaImage::from_fn(960, 540, |x, y| {
        let v = (80 + (x * 7 + y * 3) % 40) as u8;
        image::Rgba([v, v, v + 10, 255])
    });
    if let Some(text) = text {
        let code = qrcode::QrCode::new(text.as_bytes()).unwrap();
        let (n, colors) = (code.width() as u32, code.to_colors());
        let module = 8;
        for y in 0..(n + 8) * module {
            for x in 0..(n + 8) * module {
                let (mx, my) = ((x / module).wrapping_sub(4), (y / module).wrapping_sub(4));
                let dark = mx < n && my < n && colors[(my * n + mx) as usize] == qrcode::Color::Dark;
                let v = if dark { 20 } else { 235 };
                out.put_pixel(350 + x, 150 + y, image::Rgba([v, v, v, 255]));
            }
        }
    }
    out
}

pub(crate) struct Place {
    pub dir: PathBuf,
    pub pictures: PathBuf,
    pub bin: PathBuf,
    pub log: PathBuf,
}

impl Place {
    pub fn new(called: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("orbiters-picture-scan-{called}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (pictures, bin, log) = (dir.join("VRChat"), dir.join("bin"), dir.join("output_log.txt"));
        std::fs::create_dir_all(pictures.join("2026-12")).unwrap();
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::write(&log, "2026.12.24 16:00:00 Debug      -  [VRC Camera] Took screenshot to: before\n").unwrap(); // i18n: not shown (a test's)
        Self { dir, pictures, bin, log }
    }

    pub fn month(&self) -> PathBuf {
        self.pictures.join("2026-12")
    }

    pub fn scan(&self) -> Scan {
        Scan::begin(std::slice::from_ref(&self.pictures), "2026-12", &self.log).unwrap()
    }

    /// VRChat's log says it took this one.
    pub fn say(&self, path: &Path) {
        use std::io::Write as _;
        let mut log = std::fs::OpenOptions::new().append(true).open(&self.log).unwrap();
        writeln!(log, "2026.12.24 16:02:03 Debug      -  [VRC Camera] Took screenshot to: {}\r", path.display()).unwrap();
    }

    fn bin(&self) -> impl FnOnce(&Path) -> anyhow::Result<()> + '_ {
        |path| Ok(std::fs::rename(path, self.bin.join(path.file_name().unwrap()))?)
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

const LINK: &str = "https://orbiters.cc/w/a";

/// The whole way: taken while scanning, named by the log, read, gone to the bin.
#[test]
fn a_new_picture_with_a_web_code_goes_to_the_bin() {
    let place = Place::new("goes");
    let mut scan = place.scan();
    assert!(scan.named().is_empty(), "what the log said before is not new");
    let path = place.month().join(name(1));
    picture(Some(LINK)).save(&path).unwrap();
    place.say(&path);
    assert_eq!(scan.named(), [path.clone()]);
    assert!(scan.named().is_empty(), "once");
    assert_eq!(scan.is_new(&path), Ok(()));
    let taken = scan.read(&path).expect("whole");
    assert_eq!((taken.links.as_slice(), taken.code), (&[LINK.to_string()][..], true));
    assert_eq!(taken.may_go(&scan), Ok(()));
    assert!(taken.go(&scan, place.bin()));
    assert!(!path.exists() && place.bin.join(name(1)).exists());
}

/// Each condition broken alone: the picture stays, and the bin is not even asked.
#[test]
fn whatever_is_in_doubt_stays() {
    let place = Place::new("stays");
    let old = place.month().join(name(1));
    picture(Some(LINK)).save(&old).unwrap();
    let scan = place.scan();
    let stays = |path: &Path, taken: &Taken, why: Stays| {
        assert_eq!(taken.may_go(&scan), Err(why), "{}", path.display());
        assert!(!taken.go(&scan, |_| panic!("the bin was asked for {}", path.display())));
    };
    let read = |path: &Path, text: Option<&str>| {
        picture(text).save(path).unwrap();
        scan.read(path).unwrap()
    };
    // There before the scan.
    stays(&old, &scan.read(&old).unwrap(), Stays::WasThere);
    // No code; a code that is no web link.
    let path = place.month().join(name(2));
    let taken = read(&path, None);
    assert!(!taken.code);
    stays(&path, &taken, Stays::NoLink);
    let path = place.month().join(name(3));
    let taken = read(&path, Some("WIFI:S:a;T:WPA;P:b;;"));
    assert!(taken.code);
    stays(&path, &taken, Stays::NoLink);
    // Not a name of VRChat's, or one something else has added to.
    for wrong in ["holiday.png".to_string(), name(4).replace(".png", "_edited.png"), name(4).replace(".png", ".jpg.png"), name(4).replace("2026", "202a")] {
        let path = place.month().join(&wrong);
        stays(&path, &read(&path, Some(LINK)), Stays::NotAPictureOfIts);
    }
    // Elsewhere than VRChat's folders: another folder, one below, one reached through `..`.
    std::fs::create_dir_all(place.month().join("mine")).unwrap();
    for folder in [place.dir.clone(), place.month().join("mine"), place.month().join("mine").join("..")] {
        let path = folder.join(name(5));
        stays(&path, &read(&path, Some(LINK)), Stays::NotVrchatsFolder);
        std::fs::remove_file(&path).unwrap();
    }
    // Changed since it was read: another content, then the same size and time with other bytes.
    let path = place.month().join(name(6));
    let taken = read(&path, Some(LINK));
    picture(None).save(&path).unwrap();
    stays(&path, &taken, Stays::Changed);
    let path = place.month().join(name(7));
    let taken = read(&path, Some(LINK));
    let mut bytes = std::fs::read(&path).unwrap();
    *bytes.last_mut().unwrap() ^= 1;
    std::fs::write(&path, bytes).unwrap();
    std::fs::File::options().write(true).open(&path).unwrap().set_modified(taken.modified.unwrap()).unwrap();
    stays(&path, &taken, Stays::Changed);
    // Moved or deleted by the person meanwhile.
    let path = place.month().join(name(8));
    let taken = read(&path, Some(LINK));
    std::fs::remove_file(&path).unwrap();
    stays(&path, &taken, Stays::Gone);
    // An old picture put there under a new name.
    let path = place.month().join(name(9));
    picture(Some(LINK)).save(&path).unwrap();
    std::fs::File::options().write(true).open(&path).unwrap().set_modified(SystemTime::now() - Duration::from_secs(3600)).unwrap();
    stays(&path, &scan.read(&path).unwrap(), Stays::WasThere);
    // A folder in a picture's place.
    let path = place.month().join(name(10));
    std::fs::create_dir(&path).unwrap();
    assert_eq!(scan.is_new(&path), Err(Stays::NotAPlainFile));
    // The bin refusing it: still there.
    let path = place.month().join(name(11));
    let taken = read(&path, Some(LINK));
    assert!(!taken.go(&scan, |_| anyhow::bail!("no bin here")) && path.exists());
}

/// A month begun after the scan did: its folder was not looked at, so its pictures stay.
#[test]
fn a_folder_not_listed_at_the_start_is_not_touched() {
    let place = Place::new("month");
    let scan = place.scan();
    let next = place.pictures.join("2027-01");
    std::fs::create_dir(&next).unwrap();
    let path = next.join(name(1));
    picture(Some(LINK)).save(&path).unwrap();
    assert_eq!(scan.is_new(&path), Err(Stays::NotVrchatsFolder));
}

/// A line half written, then its end; a picture half written is not read yet.
#[test]
fn half_a_line_and_half_a_picture_wait() {
    use std::io::Write as _;
    let place = Place::new("half");
    let mut scan = place.scan();
    let path = place.month().join(name(1));
    let line = format!("2026.12.24 16:02:03 Debug      -  [VRC Camera] Took screenshot to: {}\r\n", path.display());
    let mut log = std::fs::OpenOptions::new().append(true).open(&place.log).unwrap();
    let (first, second) = line.split_at(line.len() - 9);
    log.write_all(first.as_bytes()).unwrap();
    assert!(scan.named().is_empty());
    log.write_all(second.as_bytes()).unwrap();
    assert_eq!(scan.named(), [path.clone()]);
    assert_eq!(scan.is_new(&path), Err(Stays::Gone), "not on the disk yet");
    let whole = place.dir.join("whole.png");
    picture(Some(LINK)).save(&whole).unwrap();
    let bytes = std::fs::read(&whole).unwrap();
    std::fs::write(&path, &bytes[..bytes.len() / 2]).unwrap();
    assert_eq!(scan.read(&path), None);
    std::fs::write(&path, &bytes).unwrap();
    assert!(scan.read(&path).is_some());
}

#[test]
fn no_log_no_scan() {
    let place = Place::new("nolog");
    assert!(Scan::begin(std::slice::from_ref(&place.pictures), "2026-12", &place.dir.join("none.txt")).is_none());
}
