//! How long the first reading of a worn avatar's Unity project takes (`docs/avatar-link-design.md`). The project is made up here,
//! nothing of it is anybody's; the reader is the app's own (`orbiters_projects::character::load`), and packing too.
//!
//! In this folder, with the workspace's own versions (`cp ../../Cargo.lock .`), then `cargo build --release`:
//!
//! ```text
//! avatar-cold-read make  <folder>                 makes <folder>/project; <folder> must be new
//! avatar-cold-read evict <folder> <other folder>… Mac only: what memory holds of the project is dropped
//! avatar-cold-read read  <folder> [no-database] [kept] [what]
//! ```
//!
//! `read` forgets what the reader kept of the project before, unless `kept`; `no-database` puts Unity's own list of the project's
//! files away meanwhile, as in a project never opened; `what` also says what was read. All it keeps is in `<folder>/cache`,
//! never in the app's.
//!
//! `evict`: every page of the project's files is dropped and looked for again; the other folders then need more files than the
//! system remembers (`sysctl kern.maxvnodes`), whose names push the project's out: `/System/Library /usr`.
mod fbx;
mod make;
use orbiters_projects::character::{self, Source};
use orbiters_projects::scene::Limits;
use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

/// What this process read from the disk so far, and the most memory it had, in bytes. Not known elsewhere than on a Mac.
#[cfg(target_os = "macos")]
fn used() -> Option<(u64, u64)> {
    // SAFETY: the structure is plain numbers, of the version asked for.
    unsafe {
        let mut r: libc::rusage_info_v4 = std::mem::zeroed();
        let ok = libc::proc_pid_rusage(libc::getpid(), libc::RUSAGE_INFO_V4, (&mut r as *mut libc::rusage_info_v4).cast()) == 0;
        ok.then_some((r.ri_diskio_bytesread, r.ri_lifetime_max_phys_footprint))
    }
}
#[cfg(not(target_os = "macos"))]
fn used() -> Option<(u64, u64)> {
    None
}

/// Drops a file's pages from memory: how many it has, and how many are still there.
#[cfg(target_os = "macos")]
fn drop_pages(p: &Path) -> std::io::Result<(usize, usize)> {
    use std::os::fd::AsRawFd;
    let f = fs::File::open(p)?;
    let len = f.metadata()?.len() as usize;
    if len == 0 {
        return Ok((0, 0));
    }
    // SAFETY: a mapping of its own, read by nobody, of the file's length; one byte a page for `mincore`.
    unsafe {
        let at = libc::mmap(std::ptr::null_mut(), len, libc::PROT_READ, libc::MAP_SHARED, f.as_raw_fd(), 0);
        if at == libc::MAP_FAILED {
            return Err(std::io::Error::last_os_error());
        }
        libc::msync(at, len, libc::MS_INVALIDATE | libc::MS_SYNC);
        let mut pages = vec![0i8; len.div_ceil(libc::sysconf(libc::_SC_PAGESIZE) as usize)];
        libc::mincore(at, len, pages.as_mut_ptr());
        libc::munmap(at, len);
        Ok((pages.len(), pages.iter().filter(|x| **x & 1 != 0).count()))
    }
}

#[cfg(target_os = "macos")]
fn evict(project: &Path, others: &[String]) {
    // SAFETY: a plain call. What was just written is not dropped before it is on the disk.
    unsafe { libc::sync() }
    let (mut files, mut pages, mut left) = (0, 0, 0);
    for e in walkdir::WalkDir::new(project).into_iter().flatten().filter(|e| e.file_type().is_file()) {
        let (all, there) = drop_pages(e.path()).unwrap();
        (files, pages, left) = (files + 1, pages + all, left + there);
    }
    let other = others.iter().flat_map(|d| walkdir::WalkDir::new(d).into_iter().flatten()).filter(|e| e.metadata().is_ok()).count();
    println!("{files} files dropped: {left} of {pages} pages still in memory; then {other} other files looked at");
}
#[cfg(not(target_os = "macos"))]
fn evict(_: &Path, _: &[String]) {
    panic!("only on a Mac: elsewhere the project has to be put out of memory another way, a restart for one");
}

fn read(project: &Path, what: bool) {
    let source =
        Source { project: project.into(), scene_or_prefab: project.join("Assets/Paper/Stage.unity"), object: "Paper".into(), avatar_id: "avtr_paper".into() };
    let before = used();
    let t = Instant::now();
    let c = character::load(&source, &Limits::new(Duration::from_secs(600))).unwrap();
    let read = t.elapsed().as_secs_f64();
    let after = used();
    let t = Instant::now();
    let (_, parts) = orbiters_character::packed::pack(&c, &|| false).unwrap();
    println!("read in {read:.2} s, packed in {:.2} s: {} KB", t.elapsed().as_secs_f64(), parts.iter().map(Vec::len).sum::<usize>() >> 10);
    if let (Some(b), Some(a)) = (before, after) {
        println!("{:.1} MB from the disk, at most {} MB of memory", (a.0 - b.0) as f64 / 1e6, a.1 >> 20);
    }
    if what {
        let triangles = c.meshes.iter().map(|m| m.indices.len() / 3).sum::<usize>();
        let shapes = c.meshes.iter().map(|m| m.shapes.len()).sum::<usize>();
        println!("{} meshes, {triangles} triangles, {shapes} shapes, {} bones, {} pictures", c.meshes.len(), c.skeleton.names.len(), c.pictures.len());
        println!("left out: {:?}", c.left_out);
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [mode, folder, rest @ ..] = args.as_slice() else { panic!("make, evict or read, and a folder") };
    let folder = std::path::absolute(folder).unwrap();
    let (project, cache) = (folder.join("project"), folder.join("cache"));
    // SAFETY: before any other thread.
    unsafe { std::env::set_var("ORBITERS_PREVIEW_CACHE", &cache) };
    let is = |word: &str| rest.iter().any(|a| a == word);
    match mode.as_str() {
        "make" => {
            assert!(!folder.exists(), "the folder is there already");
            fs::create_dir_all(&project).unwrap();
            make::project(&project);
        }
        "evict" => evict(&project, rest),
        "read" => {
            if !is("kept") {
                let _ = fs::remove_dir_all(&cache);
            }
            let (database, away) = (project.join("Library/SourceAssetDB"), folder.join("SourceAssetDB"));
            if is("no-database") {
                fs::rename(&database, &away).unwrap();
            }
            let done = std::panic::catch_unwind(|| read(&project, is("what")));
            if is("no-database") {
                fs::rename(&away, &database).unwrap();
            }
            if done.is_err() {
                std::process::exit(1);
            }
        }
        _ => panic!("make, evict or read"),
    }
}
