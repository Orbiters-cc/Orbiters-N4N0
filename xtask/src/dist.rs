//! `cargo xtask dist`: `target/dist/<version>/OrbitersSetup-<version>.exe` and the signed `<channel>.json` that
//! announces it.
//!
//! 1. The programs are built in release (`target/release`, as every other release build here); a development build
//!    with [`Profile::Dev`]'s settings, which compile several times faster.
//! 2. The setup program is built with the C runtime linked in (`+crt-static`, its own target folder), so that it starts on
//!    a Windows without Visual C++'s runtime, and with Control Flow Guard: as it is, it is the uninstaller left in the
//!    install folder. Both builds run at the same time.
//! 3. The programs, their libraries, Visual C++'s runtime (`vcruntime140.dll`, which they need and a clean Windows
//!    lacks), the licences and the uninstaller are gathered; each file is checked to need nothing else, and each of ours
//!    to carry its version resource (publisher, product, its name, this version: `crates/build_resources.rs`).
//! 4. Ours are signed (Azure Artifact Signing), then packed (`orbiters_update::payload`).
//! 5. The setup is the same program with the payload appended after it, as Windows installers carry theirs
//!    (`orbiters-setup`'s `overlay.rs`), then signed: the one people download and apps update with.
//! 6. The release file names it (size, SHA-256) and is signed with the release key.

use crate::{cargo, pe, run, Config, Profile};
use anyhow::Context as _;
use orbiters_update::{payload, Artifact, Release, SignedRelease, PRODUCT, SETUP_EXE};
use std::path::{Path, PathBuf};
use std::process::Command;

/// The programs the setup installs (`scripts/third_party_licenses.py` lists the same).
pub(crate) const PROGRAMS: [&str; 5] = ["orbiters-desktop", "orbiters-capture", "orbiters-reconstruct", "orbiters-voice", "orbiters-call"];
/// The libraries they load, beside them in `target/release` (sherpa-onnx's prebuilt ones, which its build copies there).
const LIBRARIES: [&str; 3] = ["onnxruntime.dll", "onnxruntime_providers_shared.dll", "sherpa-onnx-c-api.dll"];
/// The reconstruction's face detector (orbiters_reconstruct::portraits), from the repository; the worker finds it beside
/// itself, and without it trains as it did. See THIRD_PARTY_NOTICES.md.
const FACE_MODEL: &str = "crates/orbiters-reconstruct/assets/faces-v1-int8.onnx";
/// Tracking smoothing's SteamVR driver (`orbiters-smooth-driver`), which the app installs for SteamVR when it is
/// switched on.
pub(crate) const DRIVER: &str = "driver_orbiters_smooth.dll";
/// What it may weigh, in bytes: three times what it does.
const DRIVER_MOST: u64 = 1 << 20;
/// The licences, from the repository's root.
const DOCUMENTS: [&str; 3] = ["LICENSE.md", "THIRD_PARTY_LICENSES.md", "THIRD_PARTY_NOTICES.md"];
/// The C runtime the programs link to, shipped beside them (Microsoft allows it, app-local).
const VCRUNTIME: &str = "vcruntime140.dll";
/// The setup's own target, so its static C runtime does not mix with the programs' build.
const SETUP_TRIPLE: &str = "x86_64-pc-windows-msvc";
/// Microsoft's timestamp server for Artifact Signing: its certificates last three days, the timestamp keeps a
/// signature valid after.
const TIMESTAMP: &str = "http://timestamp.acs.microsoft.com";

pub struct Options<'a> {
    /// Without Authenticode signatures (until Azure Artifact Signing is set up): Windows' SmartScreen warns about such
    /// a setup when it is downloaded by hand; installed apps update to it as to any release the release key signed.
    pub unsigned: bool,
    pub channel: String,
    pub notes: String,
    /// Packs the programs (and their libraries) already in this folder instead of building them: a test of the
    /// setup with another build's programs. `release` never does.
    pub programs: Option<PathBuf>,
    /// How the programs and the setup are compiled.
    pub profile: Profile,
    /// What they are compiled from: the release file names it.
    pub source: &'a crate::commit::Source,
}

pub fn dist(config: &Config, options: &Options<'_>) -> anyhow::Result<PathBuf> {
    let version = crate::release_version()?;
    // Whoever asks: a stable version's programs are never compiled as development builds are.
    options.profile.for_version(&version)?;
    crate::ensure_versions_agree(&version)?;
    let mut clock = Clock::start();
    crate::licenses::check(&PROGRAMS)?;
    clock.lap("licences");
    let target = crate::target_dir();
    let signer = Signer::new(config)?;
    anyhow::ensure!(signer.is_some() || options.unsigned, "{}", SIGNING_HELP);
    // A test build (another build's programs) gets no release file: `publish` cannot put it out. A setup without
    // Authenticode signatures still gets one: installed apps trust a release for the release key's signature, and
    // only a setup downloaded by hand meets SmartScreen.
    let test = options.programs.is_some();
    let key = if test { None } else { Some(crate::private_key(config)?) };

    let dist = target.join("dist").join(&version);
    if dist.exists() {
        std::fs::remove_dir_all(&dist).with_context(|| format!("{} cannot be emptied", dist.display()))?;
    }
    let stage = dist.join("stage");
    std::fs::create_dir_all(&stage)?;

    println!("\n== Programs {version}");
    // The setup program is built beside them, in its own target folder: after them it was 100 to 145 s of every release's build, most of it
    // libraries the programs' last and longest crate needs nothing of. (One target folder for both: cargo has one wait for the other.)
    let setup_target = config.setup_target_dir.clone().unwrap_or_else(|| target.clone());
    let profile = options.profile;
    let (bin, stub) = std::thread::scope(|both| {
        let setup = both.spawn(|| build_setup(&setup_target, profile));
        let bin = match &options.programs {
            Some(dir) => {
                println!("Taken from {} (a test build)", dir.display());
                Ok(dir.clone())
            }
            None => build_programs(&target, profile),
        };
        clock.lap("programs");
        (bin, setup.join().unwrap_or_else(|_| Err(anyhow::anyhow!("the setup program's build stopped on a panic"))))
    });
    let (bin, stub) = (bin?, stub?);
    check_programs(&bin, &version)?;
    let mut ours = Vec::new();
    for program in PROGRAMS {
        let name = format!("{program}.exe");
        copy(&bin.join(&name), &stage.join(&name))?;
        ours.push(stage.join(&name));
    }
    for library in LIBRARIES {
        copy(&bin.join(library), &stage.join(library))?;
    }
    let face_model = crate::root().join(FACE_MODEL);
    copy(&face_model, &stage.join(face_model.file_name().expect("a file")))?;
    copy(&bin.join(DRIVER), &stage.join(DRIVER))?;
    // Loaded into SteamVR's server: the app's translations got into it once (2.9 MB of it), through one text of the crate they share.
    let driver_size = std::fs::metadata(stage.join(DRIVER))?.len();
    anyhow::ensure!(driver_size < DRIVER_MOST, "{DRIVER} is {driver_size} bytes: more than a driver with nothing of the app in it ({DRIVER_MOST})");
    ours.push(stage.join(DRIVER));
    check_staged(&stage, &version)?;
    let runtime = vcruntime(config)?;
    copy(&runtime, &stage.join(VCRUNTIME))?;
    // The camera/WebView desktop also imports the x64 exception-handling runtime. Keep both from the same redist.
    let companion = "vcruntime140_1.dll";
    copy(&runtime.with_file_name(companion), &stage.join(companion))?;
    for document in DOCUMENTS {
        copy(&crate::root().join(document), &stage.join(document))?;
    }

    println!("\n== Setup program");
    // One program for both: the uninstaller kept in the install folder, and with the payload appended, the setup.
    // Appended to before any signature: the copy in the payload is signed on its own, this one stays as built.
    let unsigned_stub = dist.join("setup-program.exe");
    copy(&stub, &unsigned_stub)?;
    copy(&stub, &stage.join(SETUP_EXE))?;
    ours.push(stage.join(SETUP_EXE));
    // Every file of ours says who made it, what it is, and this release's version.
    for file in &ours {
        check_resources(file, &version)?;
    }
    // Nor does any name a folder of this computer. (A test build's programs may be any build's: nobody else gets them.)
    let places = crate::private::Places::here(&target)?;
    for entry in std::fs::read_dir(&stage)?.flatten() {
        match crate::private::refuse(&entry.path(), &places) {
            Err(e) if test => println!("WARNING: {e:#}"),
            other => other?,
        }
    }
    clock.lap("uninstaller");

    // Everything a file needs is Windows' or shipped: a clean Windows runs it.
    let files: Vec<PathBuf> =
        std::fs::read_dir(&stage)?.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "exe" || x == "dll")).collect();
    let shipped: Vec<String> = files.iter().filter_map(|p| p.file_name().map(|n| n.to_string_lossy().into_owned())).collect();
    let missing = pe::missing(&files, &shipped)?;
    anyhow::ensure!(missing.is_empty(), "files need DLLs that are neither Windows' nor shipped: {missing:?}");

    // Nothing is signed unless the sources still are the commit's.
    options.source.built()?;
    if let Some(signer) = &signer {
        println!("\n== Signing the programs");
        signer.sign(&ours)?;
    }

    println!("\n== Payload");
    let mut entries: Vec<(String, PathBuf)> = std::fs::read_dir(&stage)?.flatten().map(|e| (e.file_name().to_string_lossy().into_owned(), e.path())).collect();
    entries.sort();
    let packed = dist.join("payload.tar.zst");
    let index = payload::pack(&version, &entries, &packed)?;
    println!("{} files, {} MB, packed to {} MB", index.files.len(), index.total() >> 20, std::fs::metadata(&packed)?.len() >> 20);
    clock.lap("payload");

    println!("\n== Setup");
    let setup = dist.join(format!("OrbitersSetup-{version}.exe"));
    append_payload(&unsigned_stub, &packed, &setup)?;
    let _ = std::fs::remove_file(&unsigned_stub);
    check_resources(&setup, &version)?;
    let missing = pe::missing(std::slice::from_ref(&setup), &[])?;
    anyhow::ensure!(missing.is_empty(), "the setup needs DLLs a clean Windows lacks: {missing:?}");
    let commit = options.source.built()?;
    if !test {
        // What a crash report's address is read with. A release without it is as good for whoever installs it.
        let built: Vec<PathBuf> = PROGRAMS.iter().map(|p| bin.join(format!("{p}.exe"))).chain([bin.join(DRIVER), stub.clone()]).collect();
        match crate::symbols::keep(&version, &commit, &built) {
            Ok(bytes) => println!("Symbols kept: {:.1} MB", bytes as f64 / 1048576.0),
            Err(e) => println!("WARNING: this build's symbols are NOT kept, its crash addresses cannot be read: {e:#}"),
        }
        clock.lap("symbols");
    }
    if let Some(signer) = &signer {
        signer.sign(std::slice::from_ref(&setup))?;
    }
    clock.lap("setup");

    let installer = Artifact {
        url: format!("{version}/OrbitersSetup-{version}.exe"),
        sha256: orbiters_update::sha256_file(&setup)?,
        size: std::fs::metadata(&setup)?.len(),
    };
    if let Some(key) = key {
        let release = Release {
            data_format: orbiters_update::channels::DATA_FORMAT,
            product: PRODUCT.into(),
            channel: options.channel.clone(),
            version: version.clone(),
            released: time::OffsetDateTime::now_utc().format(&time::format_description::well_known::Rfc3339)?,
            commit,
            notes: options.notes.clone(),
            installer: installer.clone(),
        };
        let signed = SignedRelease::sign(&release, &key)?;
        std::fs::write(dist.join(format!("{}.json", options.channel)), serde_json::to_vec_pretty(&signed)?)?;
    }
    // The setup holds them: only it and the release file stay.
    let _ = std::fs::remove_dir_all(&stage);
    let _ = std::fs::remove_file(&packed);

    println!(
        "\n{}\n  {} MB, SHA-256 {}{}",
        setup.display(),
        installer.size >> 20,
        installer.sha256,
        if test { "\n  A TEST BUILD: no release file, never to publish." } else { "" }
    );
    Ok(dist)
}

/// How long each part of `dist` took, said as it ends (`[time] programs 297.1 s, 298.6 s in all`): what the release
/// logs are read for when a release is slow.
struct Clock {
    began: std::time::Instant,
    last: std::time::Instant,
}

impl Clock {
    fn start() -> Self {
        let now = std::time::Instant::now();
        Self { began: now, last: now }
    }

    fn lap(&mut self, part: &str) {
        let now = std::time::Instant::now();
        println!("[time] {part} {:.1} s, {:.1} s in all", (now - self.last).as_secs_f64(), (now - self.began).as_secs_f64());
        self.last = now;
    }
}

/// Builds the programs and the driver; returns the folder they are in. None names a folder of this computer ([`crate::private`]), and
/// the linker lists each one's functions beside it ([`crate::symbols`]).
/// CMake for the dependencies that are built with it, where the shell that releases has none: the folder of the newest one kept in the
/// home's tools, first on the PATH. Those dependencies are compiled only now and then, so a release had gone without for months, and a
/// target folder emptied for its space would have stopped the next. (The PATH is no part of what cargo names a dependency by.)
fn with_cmake(build: &mut std::process::Command) {
    let path = std::env::var_os("PATH").unwrap_or_default();
    if let Some(path) = dirs::home_dir().and_then(|home| path_with_cmake(&path, &home.join(".local").join("tools"))) {
        build.env("PATH", path);
    }
}

/// `path` with the newest `cmake-<version>…/bin` of `tools` before it; `None` when `path` has a CMake already, or `tools` has none.
fn path_with_cmake(path: &std::ffi::OsStr, tools: &Path) -> Option<std::ffi::OsString> {
    let program = format!("cmake{}", std::env::consts::EXE_SUFFIX);
    if std::env::split_paths(path).any(|folder| folder.join(&program).is_file()) {
        return None;
    }
    let version = |name: &str| -> Option<Vec<u32>> { name.strip_prefix("cmake-")?.split('-').next()?.split('.').map(|n| n.parse().ok()).collect() };
    let kept = std::fs::read_dir(tools).ok()?.flatten().filter_map(|e| Some((version(&e.file_name().to_string_lossy())?, e.path().join("bin"))));
    let (_, newest) = kept.filter(|(_, bin)| bin.join(&program).is_file()).max()?;
    std::env::join_paths(std::iter::once(newest).chain(std::env::split_paths(path))).ok()
}

fn build_programs(target: &Path, profile: Profile) -> anyhow::Result<PathBuf> {
    // (The flags said below replace this variable's.)
    let own: Vec<String> = std::env::var("RUSTFLAGS").unwrap_or_default().split_whitespace().map(str::to_owned).collect();
    let mut build = cargo();
    build
        .args(["build", "--release", "--locked"])
        .args(profile.cargo_args())
        .env("CARGO_TARGET_DIR", target)
        .envs(crate::private::flags(&crate::private::Places::here(target)?, &own))
        .env(crate::symbols::ASKED, "1");
    for program in PROGRAMS {
        build.args(["-p", program]);
    }
    build.args(["-p", "orbiters-smooth-driver"]);
    with_cmake(&mut build);
    run(&mut build)?;
    Ok(target.join("release"))
}

/// `cargo xtask dist --build-only`: compiles the programs and the setup exactly as [`dist`] does, into the same folders, and checks them,
/// with no setup made and no release key read. What a change of the compilers' flags is tried with, and what has the next release find
/// its dependencies compiled.
pub fn build_only(config: &Config, profile: Profile) -> anyhow::Result<()> {
    let mut clock = Clock::start();
    let target = crate::target_dir();
    let bin = build_programs(&target, profile)?;
    clock.lap("programs");
    let stub = build_setup(config.setup_target_dir.as_ref().unwrap_or(&target), profile)?;
    clock.lap("setup program");
    let places = crate::private::Places::here(&target)?;
    let files = PROGRAMS.iter().map(|p| format!("{p}.exe")).chain(LIBRARIES.map(String::from)).chain([DRIVER.to_string()]).map(|name| bin.join(name)).chain([stub]);
    let refused: Vec<String> = files.filter_map(|file| crate::private::refuse(&file, &places).err()).map(|e| format!("{e:#}")).collect();
    clock.lap("check");
    anyhow::ensure!(refused.is_empty(), "{}", refused.join("\n"));
    println!("None of them names a folder of this computer.");
    Ok(())
}

/// Builds the setup program: the uninstaller as it is, the setup once [`append_payload`] gave it the programs.
fn build_setup(target: &Path, profile: Profile) -> anyhow::Result<PathBuf> {
    let mut build = cargo();
    build
        .args(["build", "--release", "--locked", "-p", "orbiters-setup", "--target", SETUP_TRIPLE])
        .args(profile.cargo_args())
        .env("CARGO_TARGET_DIR", target)
        // Control Flow Guard, as Windows' own programs have it: the one program people download and run by hand.
        // (In the variable cargo takes before every other one: `+crt-static` is never dropped for another's flags.)
        .envs(crate::private::flags(&crate::private::Places::here(target)?, &["-Ctarget-feature=+crt-static".into(), "-Ccontrol-flow-guard".into()]))
        .env(crate::symbols::ASKED, "1");
    with_cmake(&mut build);
    run(&mut build)?;
    Ok(target.join(SETUP_TRIPLE).join("release").join(SETUP_EXE))
}

/// The setup people download: `program` with `payload` appended after it as Windows installers carry theirs, then its
/// length and a mark (`orbiters-setup`'s `overlay.rs` reads them; a signature added after covers all of it).
pub(crate) fn append_payload(program: &Path, payload: &Path, out: &Path) -> anyhow::Result<()> {
    use std::io::Write as _;
    copy(program, out)?;
    let mut file = std::fs::OpenOptions::new().append(true).open(out).with_context(|| format!("{} cannot be written", out.display()))?;
    let mut source = std::fs::File::open(payload).with_context(|| format!("{} cannot be read", payload.display()))?;
    let len = std::io::copy(&mut source, &mut file)?;
    file.write_all(&len.to_le_bytes())?;
    file.write_all(crate::overlay::MAGIC)?;
    file.sync_all()?;
    Ok(())
}

/// Refuses a file of ours whose version resource does not say who made it, what it is, its own name and `version`
/// (`crates/build_resources.rs`): antivirus engines and Windows' file properties read it.
fn check_resources(path: &Path, version: &str) -> anyhow::Result<()> {
    let bytes = std::fs::read(path).with_context(|| format!("{} cannot be read", path.display()))?;
    let wrong = resource_problems(&bytes, path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default().as_str(), version);
    anyhow::ensure!(wrong.is_empty(), "{}: its version resource {}", path.display(), wrong.join(", "));
    Ok(())
}

/// What is missing or wrong in a file's version resource, its name being `file` (the setup's is the program's own).
fn resource_problems(bytes: &[u8], file: &str, version: &str) -> Vec<String> {
    use crate::build_resources::{COMPANY, COPYRIGHT, PRODUCT};
    let own_name = if file.starts_with("OrbitersSetup-") { SETUP_EXE } else { file };
    let mut wrong = Vec::new();
    for (key, want) in [("CompanyName", Some(COMPANY)), ("ProductName", Some(PRODUCT)), ("LegalCopyright", Some(COPYRIGHT)), ("ProductVersion", Some(version)), ("FileVersion", Some(version)), ("OriginalFilename", Some(own_name)), ("FileDescription", None)] {
        match (resource_string(bytes, key), want) {
            (None, _) => wrong.push(format!("has no {key}")),
            (Some(got), Some(want)) if got != want => wrong.push(format!("says {key} {got:?}, not {want:?}")),
            _ => {}
        }
    }
    wrong
}

fn copy(from: &Path, to: &Path) -> anyhow::Result<()> {
    std::fs::copy(from, to).with_context(|| format!("{} cannot be copied", from.display()))?;
    Ok(())
}

/// Visual C++'s `vcruntime140.dll`: the configured one, Visual Studio's redistributable, or System32's.
fn vcruntime(config: &Config) -> anyhow::Result<PathBuf> {
    if let Some(path) = &config.vcruntime {
        anyhow::ensure!(path.is_file(), "no {VCRUNTIME} at {}", path.display());
        return Ok(path.clone());
    }
    let vswhere = PathBuf::from(r"C:\Program Files (x86)\Microsoft Visual Studio\Installer\vswhere.exe");
    if let Ok(found) = crate::output(Command::new(&vswhere).args(["-latest", "-products", "*", "-property", "installationPath"])) {
        let redist = PathBuf::from(found.trim()).join("VC").join("Redist").join("MSVC");
        let mut versions: Vec<PathBuf> = std::fs::read_dir(&redist).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
        versions.sort_by_key(|p| version_key(&p.file_name().unwrap_or_default().to_string_lossy()));
        for dir in versions.iter().rev() {
            let crts = std::fs::read_dir(dir.join("x64")).into_iter().flatten().flatten().map(|e| e.path());
            if let Some(dll) =
                crts.filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().ends_with(".CRT"))).map(|p| p.join(VCRUNTIME)).find(|p| p.is_file())
            {
                return Ok(dll);
            }
        }
    }
    let system = std::env::var_os("SystemRoot").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(r"C:\Windows")).join("System32").join(VCRUNTIME);
    anyhow::ensure!(system.is_file(), "no {VCRUNTIME} found: install Visual Studio's C++ tools, or set ORBITERS_VCRUNTIME");
    Ok(system)
}

/// A dotted version as numbers, to sort folders named after versions.
fn version_key(name: &str) -> Vec<u32> {
    name.split('.').map(|p| p.parse().unwrap_or(0)).collect()
}

const SIGNING_HELP: &str = "Signing is not set up (Azure Artifact Signing): set signing_dlib and signing_metadata in \
~/.orbiters-release/config.json (or ORBITERS_SIGNING_DLIB and ORBITERS_SIGNING_METADATA), sign in with `az login`, \
and see docs/releasing.md. `--unsigned` builds without Authenticode signatures (SmartScreen warns about a setup \
downloaded by hand).";

/// Authenticode signatures through Azure Artifact Signing (signtool with its plug-in; the account signed in with
/// `az login` or another Azure credential).
struct Signer {
    signtool: PathBuf,
    dlib: PathBuf,
    metadata: PathBuf,
    timestamp: String,
}

impl Signer {
    /// The signer the settings describe; `None` when they describe none.
    fn new(config: &Config) -> anyhow::Result<Option<Self>> {
        let (Some(dlib), Some(metadata)) = (&config.signing_dlib, &config.signing_metadata) else { return Ok(None) };
        anyhow::ensure!(dlib.is_file(), "no signing plug-in at {}", dlib.display());
        anyhow::ensure!(metadata.is_file(), "no signing account file at {}", metadata.display());
        let signtool = match &config.signtool {
            Some(path) => path.clone(),
            None => find_signtool().context("no signtool.exe: install the Windows SDK, or set ORBITERS_SIGNTOOL")?,
        };
        Ok(Some(Self { signtool, dlib: dlib.clone(), metadata: metadata.clone(), timestamp: config.timestamp_url.clone().unwrap_or_else(|| TIMESTAMP.into()) }))
    }

    fn sign(&self, files: &[PathBuf]) -> anyhow::Result<()> {
        let mut cmd = Command::new(&self.signtool);
        cmd.args(["sign", "/v", "/fd", "SHA256", "/tr", &self.timestamp, "/td", "SHA256", "/dlib"])
            .arg(&self.dlib)
            .arg("/dmdf")
            .arg(&self.metadata)
            .args(files);
        run(&mut cmd)?;
        for file in files {
            run(Command::new(&self.signtool).args(["verify", "/pa", "/q"]).arg(file)).with_context(|| format!("{} is not signed after all", file.display()))?;
        }
        Ok(())
    }
}

/// Refuses programs from before this version: each built after the workspace's version last changed in Cargo.toml (a
/// stable bump rebuilds them all), and the window's program saying this version in its Windows version resource. A
/// program the running app holds open cannot be replaced, and cargo then leaves the old one in place: 0.2.1's setup
/// shipped a window labelled 0.2.0 that way. A development bump writes only `.cargo/config.toml`, so the dates say
/// nothing then: [`check_staged`] reads what each staged file says.
fn check_programs(bin: &Path, version: &str) -> anyhow::Result<()> {
    let bumped = std::fs::metadata(crate::root().join("Cargo.toml"))?.modified()?;
    for program in PROGRAMS {
        let path = bin.join(format!("{program}.exe"));
        let built = std::fs::metadata(&path).with_context(|| format!("{} is missing", path.display()))?.modified()?;
        anyhow::ensure!(built >= bumped, "{} is older than the version in Cargo.toml: it was not rebuilt (is the app running from there?)", path.display());
    }
    let window = bin.join("orbiters-desktop.exe");
    let embedded = product_version(&std::fs::read(&window)?);
    anyhow::ensure!(embedded.as_deref() == Some(version), "{} says version {:?}, not {version}", window.display(), embedded);
    Ok(())
}

/// Refuses a staged program or driver that was not built for `version`, from the bytes that are packed: each is built
/// with `env!("ORBITERS_VERSION")` (`orbiters_version::set` in each program's `main`, `DRIVER_VERSION` in the driver),
/// so the version's text is in it. Before a development bump stopped touching Cargo.toml, a worker cargo could not
/// replace passed the date check unseen (BUILD-16).
fn check_staged(stage: &Path, version: &str) -> anyhow::Result<()> {
    let files = PROGRAMS.iter().map(|p| format!("{p}.exe")).chain([DRIVER.to_string()]);
    for name in files {
        let path = stage.join(&name);
        let bytes = std::fs::read(&path).with_context(|| format!("{} cannot be read", path.display()))?;
        if name == "orbiters-desktop.exe" {
            ensure_no_eye_patch_writer(&bytes)?;
        }
        ensure_says_version(&path, &bytes, version)?;
    }
    Ok(())
}

/// Whether `needle` is somewhere in `bytes`. A release's files (some 250 MB) are read ten times over by the checks here, by a tool compiled without
/// optimisation: one place after the other took it some 2 s a search, 20 s of every release.
fn holds(bytes: &[u8], needle: &[u8]) -> bool {
    !needle.is_empty() && memchr::memmem::find(bytes, needle).is_some()
}

/// The recording writer opens this lock for every PNG. Check the actual executable that
/// will be packed, including when a previously built file survived a failed replacement.
fn ensure_no_eye_patch_writer(bytes: &[u8]) -> anyhow::Result<()> {
    const WRITER_LOCK: &[u8] = b"source-checks.limit.lock";
    anyhow::ensure!(!holds(bytes, WRITER_LOCK),
        "the staged desktop executable contains the sandbox eye-patch writer");
    Ok(())
}

/// Refuses a program that was not built for `version`, from its bytes. A literal that starts with a digit may be packed right
/// after the version (the driver's `0.3.17` `2%`, 2026-12-24) and reads as a longer one: the program's version resource then
/// decides, which stands alone and has to be this very version.
pub(crate) fn ensure_says_version(path: &Path, bytes: &[u8], version: &str) -> anyhow::Result<()> {
    let packed = || holds(bytes, version.as_bytes()) && product_version(bytes).as_deref() == Some(version);
    anyhow::ensure!(says_version(bytes, version) || packed(), "{} does not say version {version}: it was not rebuilt (is a program from there running?)", path.display());
    Ok(())
}

/// Whether a version right after `before` would be the end of a longer one: its first number goes on from digits there, or it follows a dot.
fn longer_before(before: &[u8]) -> bool {
    let digits = before.iter().rev().take_while(|b| b.is_ascii_digit()).count();
    match before[before.len() - digits..].first() {
        Some(first) => *first != b'0',
        None => before.last() == Some(&b'.'),
    }
}

/// Whether what comes right after a version makes it a longer one: a digit, a dot, or a dash with a letter or a digit
/// (`-dev.3`). A dash with anything else is the next literal, packed there: the Mac's call program reads
/// `0.3.17-nightly.61--play`.
fn longer_after(after: &[u8]) -> bool {
    match after.first() {
        Some(b'0'..=b'9' | b'.') => true,
        Some(b'-') => after.get(1).is_some_and(u8::is_ascii_alphanumeric),
        _ => false,
    }
}

/// Whether `bytes` hold `version` as a whole version: not as the start of a longer one (0.3.6-dev.1 in 0.3.6-dev.16,
/// 0.3.7 in 0.3.7-dev.3) nor as the end of one (0.3.6 in 10.3.6). A letter may touch it: the compiler packs string
/// literals end to end (the capture worker's reads `0.3.6-dev.16o…`). So may a number that no version's could be the start of: `127.0.0.1:0` packed before 0.3.11-dev.10 in
/// the call's, as no number of a version starts with a zero. A `+` after it is no build metadata (Orbiters' versions
/// have none): the driver packs a literal that starts with `+` there.
fn says_version(bytes: &[u8], version: &str) -> bool {
    let needle = version.as_bytes();
    if needle.is_empty() {
        return false;
    }
    memchr::memmem::find_iter(bytes, needle).any(|at| !longer_before(&bytes[..at]) && !longer_after(&bytes[at + needle.len()..]))
}

/// The ProductVersion string of a Windows version resource.
fn product_version(bytes: &[u8]) -> Option<String> {
    resource_string(bytes, "ProductVersion")
}

/// A string of a Windows version resource (UTF-16: the key, its padding to 4 bytes, the value).
fn resource_string(bytes: &[u8], key: &str) -> Option<String> {
    let key: Vec<u8> = format!("{key}\0").encode_utf16().flat_map(u16::to_le_bytes).collect();
    let at = memchr::memmem::find(bytes, &key)?;
    let start = (at + key.len() + 3) & !3;
    let units: Vec<u16> = bytes.get(start..)?.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|&u| u != 0).take(64).collect();
    String::from_utf16(&units).ok().filter(|v| !v.is_empty())
}

/// The newest x64 signtool of the Windows SDK.
fn find_signtool() -> Option<PathBuf> {
    let kits = PathBuf::from(r"C:\Program Files (x86)\Windows Kits\10\bin");
    let mut versions: Vec<PathBuf> =
        std::fs::read_dir(&kits).ok()?.flatten().map(|e| e.path()).filter(|p| p.join("x64").join("signtool.exe").is_file()).collect();
    versions.sort_by_key(|p| version_key(&p.file_name().unwrap_or_default().to_string_lossy()));
    versions.last().map(|p| p.join("x64").join("signtool.exe"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shipping_rejects_an_executable_with_the_sandbox_eye_patch_writer() {
        assert!(super::ensure_no_eye_patch_writer(b"MZ default desktop").is_ok());
        assert!(super::ensure_no_eye_patch_writer(b"MZ...source-checks.limit.lock...").is_err());
    }

    /// A version resource's strings as Windows lays them out (each key, NUL, padding to 4 bytes, the value, NUL).
    fn resource(pairs: &[(&str, &str)]) -> Vec<u8> {
        let mut bytes = vec![0u8; 6];
        for (key, value) in pairs {
            while !bytes.len().is_multiple_of(4) {
                bytes.push(0);
            }
            bytes.extend(format!("{key}\0").encode_utf16().flat_map(u16::to_le_bytes));
            while !bytes.len().is_multiple_of(4) {
                bytes.push(0);
            }
            bytes.extend(format!("{value}\0").encode_utf16().flat_map(u16::to_le_bytes));
        }
        bytes
    }

    /// Batch 1203 "trust": every file of ours names its publisher, product, copyright, its own name and this version;
    /// one that lacks any, or says another version (0.3.12 in a 0.3.13-dev.65 setup), stops the release.
    #[test]
    fn every_shipped_file_must_say_who_made_it_and_which_release_it_is() {
        use crate::build_resources::fields;
        let version = "0.3.13-dev.66";
        let whole: Vec<(&str, String)> = fields("orbiters-capture.exe", "Orbiters - N4N0 capture worker", version);
        fn as_pairs<'a>(f: &'a [(&'static str, String)]) -> Vec<(&'static str, &'a str)> {
            f.iter().map(|(k, v)| (*k, v.as_str())).collect()
        }
        assert!(resource_problems(&resource(&as_pairs(&whole)), "orbiters-capture.exe", version).is_empty());
        // The setup people download is the setup program: its resource names that program.
        let setup = fields("orbiters-setup.exe", "Orbiters - N4N0 setup", version);
        assert!(resource_problems(&resource(&as_pairs(&setup)), "OrbitersSetup-0.3.13-dev.66.exe", version).is_empty());
        let wrong = resource_problems(&resource(&as_pairs(&whole)), "orbiters-capture.exe", "0.3.13-dev.67");
        assert!(wrong.iter().any(|w| w.contains("ProductVersion")) && wrong.iter().any(|w| w.contains("FileVersion")), "{wrong:?}");
        let renamed = resource_problems(&resource(&as_pairs(&whole)), "orbiters-voice.exe", version);
        assert!(renamed.iter().any(|w| w.contains("OriginalFilename")), "{renamed:?}");
        // What the 0.3.13-dev.65 setup had: no OriginalFilename, the crate's version.
        let old = resource(&[("CompanyName", "Orbiters"), ("ProductName", "Orbiters - N4N0"), ("FileDescription", "Orbiters - N4N0 setup"), ("LegalCopyright", crate::build_resources::COPYRIGHT), ("ProductVersion", "0.3.12"), ("FileVersion", "0.3.12")]);
        let problems = resource_problems(&old, "OrbitersSetup-0.3.13-dev.65.exe", "0.3.13-dev.65");
        assert_eq!(problems.len(), 3, "{problems:?}");
        // A worker that carried none.
        assert_eq!(resource_problems(b"no resource", "orbiters-call.exe", version).len(), 7);
    }

    /// The driver of 0.3.17: `2%` is packed after its version. Its version resource says which it is; an older or longer one is refused.
    #[test]
    fn a_digit_packed_after_the_version_is_settled_by_the_version_resource() {
        let program = |text: &[u8], resource: &str| -> Vec<u8> {
            let mut bytes = text.to_vec();
            bytes.resize(bytes.len().next_multiple_of(4), 0);
            bytes.extend("ProductVersion\0".encode_utf16().flat_map(u16::to_le_bytes));
            bytes.resize(bytes.len().next_multiple_of(4), 0);
            bytes.extend(format!("{resource}\0").encode_utf16().flat_map(u16::to_le_bytes));
            bytes
        };
        let says = |text: &[u8], resource: &str| ensure_says_version(Path::new("driver.dll"), &program(text, resource), "0.3.17").is_ok();
        assert!(says(b"IVRDriverLog_001\x000.3.172%\x02", "0.3.17"));
        assert!(!says(b"IVRDriverLog_001\x000.3.172%\x02", "0.3.172"), "a longer version");
        assert!(!says(b"IVRDriverLog_001\x000.3.172%\x02", "0.3.17-nightly.63"), "the nightly it was made from");
        assert!(!says(b"IVRDriverLog_001\x000.3.162%\x02", "0.3.17"), "code of an older version beside a new resource");
        assert!(ensure_says_version(Path::new("driver.dll"), b"\x000.3.172%\x02", "0.3.17").is_err(), "no resource to settle it");
    }

    /// The reader on a real program's resource: Windows' own Notepad says who made it.
    #[test]
    fn a_real_version_resource_reads() {
        let notepad = std::env::var_os("SystemRoot").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(r"C:\Windows")).join("System32").join("notepad.exe");
        let Ok(bytes) = std::fs::read(&notepad) else { return };
        assert_eq!(resource_string(&bytes, "CompanyName").as_deref(), Some("Microsoft Corporation"));
        assert!(resource_string(&bytes, "OriginalFilename").is_some_and(|n| n.to_ascii_uppercase().starts_with("NOTEPAD.EXE")));
    }

    /// `0.3.13-dev.65` is 0.3.13.65 in the resource's numbers; a stable version ends in 0.
    #[test]
    fn a_version_packs_into_four_numbers() {
        use crate::build_resources::{numbers, packed};
        assert_eq!(numbers("0.3.13-dev.65"), [0, 3, 13, 65]);
        assert_eq!(numbers("1.2.3"), [1, 2, 3, 0]);
        assert_eq!(packed("0.3.13-dev.65"), 3 << 32 | 13 << 16 | 65);
    }

    /// The setup is the program, the payload, its length and the mark, in that order (what `overlay.rs` reads).
    #[test]
    fn the_payload_is_appended_after_the_program() {
        let dir = std::env::temp_dir().join(format!("xtask-append-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (program, payload, out) = (dir.join("p.exe"), dir.join("payload.tar.zst"), dir.join("setup.exe"));
        std::fs::write(&program, b"MZ program").unwrap();
        std::fs::write(&payload, b"archive").unwrap();
        append_payload(&program, &payload, &out).unwrap();
        let bytes = std::fs::read(&out).unwrap();
        assert_eq!(&bytes[..10], b"MZ program");
        assert_eq!(&bytes[10..17], b"archive");
        assert_eq!(u64::from_le_bytes(bytes[17..25].try_into().unwrap()), 7);
        assert_eq!(&bytes[25..], crate::overlay::MAGIC);
        assert_eq!(std::fs::read(&program).unwrap(), b"MZ program", "the program itself is left as it was");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The release's shell had no CMake: the newest kept one comes first, and one that is there already stays the one used.
    #[test]
    fn a_kept_cmake_is_put_on_a_path_without_one() {
        let root = std::env::temp_dir().join(format!("orbiters-cmake-{}", std::process::id()));
        let (tools, other) = (root.join("tools"), root.join("other"));
        let program = format!("cmake{}", std::env::consts::EXE_SUFFIX);
        let kept = |name: &str, whole: bool| {
            let bin = tools.join(name).join("bin");
            std::fs::create_dir_all(&bin).unwrap();
            if whole {
                std::fs::write(bin.join(&program), "").unwrap();
            }
            bin
        };
        std::fs::create_dir_all(&other).unwrap();
        let path = std::env::join_paths([&other]).unwrap();
        assert_eq!(path_with_cmake(&path, &tools), None, "no tools folder");
        kept("cmake-3.9.2-windows-x86_64", true);
        let newest = kept("cmake-3.31.6-windows-x86_64", true);
        kept("cmake-4.1.0-windows-x86_64", false);
        kept("ninja-1.12", true);
        let made = path_with_cmake(&path, &tools).unwrap();
        assert_eq!(std::env::split_paths(&made).collect::<Vec<_>>(), [newest, other.clone()]);
        std::fs::write(other.join(&program), "").unwrap();
        assert_eq!(path_with_cmake(&path, &tools), None, "the PATH's own");
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// BUILD-16: a worker of another version is refused whatever its date, a version is never taken for a longer or
    /// shorter one, and the text the compiler packs beside it does not hide it.
    #[test]
    fn a_staged_program_must_say_this_very_version() {
        assert!(says_version(b"\x00\x000.3.6-dev.16\x00\n", "0.3.6-dev.16"));
        assert!(says_version(b"\x000.3.6-dev.16oneshot", "0.3.6-dev.16"), "a packed literal beside it");
        assert!(says_version(b"e0.3.6-dev.16\xc1", "0.3.6-dev.16"));
        assert!(says_version(b"IVRDriverLog_001\x000.3.11-dev.11+d\x02", "0.3.11-dev.11"), "a literal that starts with + packed after it (the driver's, 2026-11-25)");
        assert!(says_version(b"\x000.3.17-nightly.61--play\x00", "0.3.17-nightly.61"), "a literal that starts with dashes packed after it (the Mac's call program, 2026-12-24)");
        assert!(!says_version(b"\x000.3.6-dev.15\x00", "0.3.6-dev.16"), "the version before");
        assert!(!says_version(b"\x000.3.6-dev.16\x00", "0.3.6-dev.1"), "a prefix of a longer one");
        assert!(!says_version(b"\x000.3.6-dev.1\x00", "0.3.6-dev.10"));
        assert!(!says_version(b"\x000.3.7-dev.3\x00", "0.3.7"), "a development build of a stable version");
        assert!(!says_version(b"\x0010.3.6\x00", "0.3.6"));
        assert!(!says_version(b"\x00120.3.6\x00", "0.3.6"));
        assert!(!says_version(b"\x001.0.3.6\x00", "0.3.6"));
        assert!(says_version(b"127.0.0.1:00.3.11-dev.10\x00", "0.3.11-dev.10"), "an address packed before it: no version's number starts with a zero");
        assert!(!says_version(b"orbiters-core-0.3.6.1\x00", "0.3.6"));
        assert!(!says_version(b"", "0.3.6"));
        assert!(!says_version(b"0.3.6", ""));
        assert!(says_version(b"0.3.6", "0.3.6"), "at both ends of the file");

        let stage = std::env::temp_dir().join(format!("xtask-check-staged-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&stage);
        std::fs::create_dir_all(&stage).unwrap();
        let write = |name: &str, version: &str| std::fs::write(stage.join(name), [b"MZ\x00".as_slice(), version.as_bytes(), b"\x00"].concat()).unwrap();
        for program in PROGRAMS {
            write(&format!("{program}.exe"), "0.3.6-dev.16");
        }
        write(DRIVER, "0.3.6-dev.16");
        check_staged(&stage, "0.3.6-dev.16").expect("all of this version");
        write("orbiters-voice.exe", "0.3.6-dev.15");
        let refused = check_staged(&stage, "0.3.6-dev.16").expect_err("a stale worker").to_string();
        assert!(refused.contains("orbiters-voice.exe"), "{refused}");
        write("orbiters-voice.exe", "0.3.6-dev.16");
        write(DRIVER, "0.3.6-dev.1");
        assert!(check_staged(&stage, "0.3.6-dev.16").is_err(), "a stale driver");
        std::fs::remove_file(stage.join(DRIVER)).unwrap();
        assert!(check_staged(&stage, "0.3.6-dev.16").is_err(), "a missing driver");
        let _ = std::fs::remove_dir_all(&stage);
    }

    #[test]
    fn version_folders_sort_as_numbers() {
        let mut names = vec!["14.9.1", "14.40.33807", "14.38.33130"];
        names.sort_by_key(|n| version_key(n));
        assert_eq!(names, ["14.9.1", "14.38.33130", "14.40.33807"]);
    }
}
