//! Where a program that starts with VRChat came from, and so who can take it off this computer again (batch 1233).
//!
//! N4N0 deletes only what it downloaded itself. Steam's applications are removed by Steam, and any other program by the
//! uninstaller it registered with Windows; a program with neither is the person's own file, and N4N0 says so.

use std::path::{Component, Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Origin {
    /// Downloaded by N4N0 into its own folder.
    Ours,
    /// Steam's application of this number.
    Steam(u32),
    /// Windows lists an uninstaller for it.
    Uninstaller(Listed),
    /// None of these: nobody but the person can remove it.
    Unknown,
}

/// A program as Windows' list of installed programs has it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Listed {
    pub name: String,
    pub location: Option<PathBuf>,
    pub icon: Option<PathBuf>,
    pub command: String,
}

/// Where the program at `path` (none for one only Steam can start) came from. `ours`: N4N0's own copy; `steam_app`: the
/// Steam application SteamVR names it as; `libraries`: Steam's library folders.
pub fn origin(path: Option<&Path>, ours: &Path, steam_app: Option<u32>, libraries: &[PathBuf], listed: &[Listed]) -> Origin {
    if path.is_some_and(|p| same(p, ours)) {
        return Origin::Ours;
    }
    if let Some(folder) = path.and_then(steam_folder) {
        // In a Steam library, only Steam: never the uninstaller of a folder that holds it (Steam's own, for one).
        return libraries.iter().find_map(|l| app_in_folder(l, &folder)).map_or(Origin::Unknown, Origin::Steam);
    }
    if let Some(app) = steam_app.filter(|app| steam_has(libraries, *app)) {
        return Origin::Steam(app);
    }
    let Some(path) = path else { return Origin::Unknown };
    listed.iter().filter_map(|l| Some((belongs(path, l)?, l))).max_by_key(|(depth, _)| *depth).map_or(Origin::Unknown, |(_, l)| Origin::Uninstaller(l.clone()))
}

fn lower(p: &Path) -> Vec<String> {
    p.components().filter(|c| !matches!(c, Component::CurDir)).map(|c| c.as_os_str().to_string_lossy().trim_start_matches(r"\\?\").to_lowercase()).collect()
}

pub fn same(a: &Path, b: &Path) -> bool {
    lower(a) == lower(b)
}

/// The folder right under `steamapps/common` that holds `path`.
fn steam_folder(path: &Path) -> Option<String> {
    let parts = lower(path);
    let at = parts.windows(2).position(|w| w[0] == "steamapps" && w[1] == "common")?;
    parts.get(at + 2).filter(|_| parts.len() > at + 3).cloned()
}

/// Steam's manifests of the applications in `library`: their number and text.
fn manifests(library: &Path) -> Vec<(u32, String)> {
    let Ok(dir) = std::fs::read_dir(library.join("steamapps")) else { return Vec::new() };
    dir.flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().to_lowercase();
            let app = name.strip_prefix("appmanifest_")?.strip_suffix(".acf")?.parse().ok()?;
            Some((app, std::fs::read_to_string(e.path()).ok()?))
        })
        .collect()
}

/// The value of `key` in a Steam manifest's flat part (`"key"  "value"`).
fn manifest_value(text: &str, key: &str) -> Option<String> {
    text.lines().find_map(|line| {
        let mut parts = line.split('"').skip(1).step_by(2);
        (parts.next()?.eq_ignore_ascii_case(key)).then(|| parts.next().map(|v| v.replace(r"\\", r"\")))?
    })
}

fn app_in_folder(library: &Path, folder: &str) -> Option<u32> {
    manifests(library).into_iter().find(|(_, text)| manifest_value(text, "installdir").is_some_and(|d| d.to_lowercase() == folder)).map(|(app, _)| app)
}

/// The folders of the applications fully installed in Steam's `library`.
pub fn steam_folders(library: &Path) -> Vec<PathBuf> {
    let common = library.join("steamapps").join("common");
    manifests(library).into_iter().filter(|(_, text)| installed(text)).filter_map(|(_, text)| manifest_value(&text, "installdir")).map(|d| common.join(d)).collect()
}

/// Whether Steam has application `app` in one of its libraries, installed or on its way.
pub fn steam_has(libraries: &[PathBuf], app: u32) -> bool {
    libraries.iter().any(|l| l.join("steamapps").join(format!("appmanifest_{app}.acf")).is_file())
}

/// Whether a manifest is of an application that is fully installed (`StateFlags` 4).
fn installed(manifest: &str) -> bool {
    manifest_value(manifest, "StateFlags").and_then(|f| f.parse::<u32>().ok()).is_some_and(|f| f & 4 != 0)
}

/// The folder of Steam's application `app` once it is fully installed.
pub fn steam_installed(libraries: &[PathBuf], app: u32) -> Option<PathBuf> {
    libraries.iter().find_map(|l| {
        let apps = l.join("steamapps");
        let text = std::fs::read_to_string(apps.join(format!("appmanifest_{app}.acf"))).ok()?;
        installed(&text).then(|| manifest_value(&text, "installdir")).flatten().map(|d| apps.join("common").join(d))
    })
}

/// Steam's library folders, the Steam folder's own included.
pub fn steam_libraries(steam: &Path) -> Vec<PathBuf> {
    let vdf = std::fs::read_to_string(steam.join("steamapps").join("libraryfolders.vdf")).unwrap_or_default();
    let mut out = crate::vrchat_launch::libraries(&vdf);
    if !out.iter().any(|l| same(l, steam)) {
        out.push(steam.to_path_buf());
    }
    out
}

/// Folders that hold many programs: an entry that names one of them says nothing about a program in it.
const SHARED: [&str; 17] = [
    "program files", "program files (x86)", "programs", "common files", "programdata", "windows", "system32", "syswow64", "users", "appdata", "local", "roaming", "desktop", "downloads", // i18n: not shown (folder names)
    "documents", "steamapps", "common",
];

/// How closely `l` is `path`'s own entry: the depth of the folder both share; `None` when it is another program's.
fn belongs(path: &Path, l: &Listed) -> Option<usize> {
    let (program, _) = command(&l.command)?;
    let file = lower(path);
    if l.icon.as_deref().is_some_and(|i| same(i, path)) {
        return Some(file.len());
    }
    // Drive, root, a folder of its own, and the program at most three folders below it.
    let holds = |dir: Vec<String>| (dir.len() >= 3 && !SHARED.contains(&dir[dir.len() - 1].as_str()) && file.len() > dir.len() && file.len() <= dir.len() + 4 && file[..dir.len()] == dir[..]).then_some(dir.len());
    let by_location = l.location.as_deref().filter(|p| !p.as_os_str().is_empty()).and_then(|p| holds(lower(p)));
    by_location.or_else(|| program.parent().and_then(|p| holds(lower(p))))
}

/// An uninstall command as its program and arguments. Windows Installer's "change" is asked to remove.
pub fn command(text: &str) -> Option<(PathBuf, String)> {
    let text = text.trim();
    let (program, rest) = match text.strip_prefix('"') {
        Some(quoted) => quoted.split_once('"')?,
        None => {
            // Unquoted, with spaces in its folders: up to the first ".exe" that ends a word.
            let low = text.to_ascii_lowercase();
            let end = low.match_indices(".exe").map(|(i, _)| i + 4).find(|e| low[*e..].is_empty() || low[*e..].starts_with(' '))?;
            text.split_at(end)
        }
    };
    let mut rest = rest.trim().to_string();
    let program = PathBuf::from(program);
    if program.file_stem().is_some_and(|s| s.eq_ignore_ascii_case("msiexec")) {
        rest = rest.replace("/I{", "/X{").replace("/i{", "/X{");
    }
    (!program.as_os_str().is_empty()).then_some((program, rest))
}

/// Windows' list of installed programs, everyone's and this person's. Empty in a test.
pub fn installed_programs() -> Vec<Listed> {
    #[cfg(all(windows, not(test)))]
    {
        imp::installed_programs()
    }
    #[cfg(not(all(windows, not(test))))]
    {
        Vec::new()
    }
}

#[cfg(all(windows, not(test)))]
mod imp {
    use super::Listed;
    use std::path::PathBuf;
    use windows::core::{HSTRING, PWSTR};
    use windows::Win32::System::Registry::{
        RegCloseKey, RegEnumKeyExW, RegGetValueW, RegOpenKeyExW, HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_32KEY, KEY_WOW64_64KEY, RRF_RT_REG_DWORD, RRF_RT_REG_SZ,
    };

    fn text(key: HKEY, sub: &str, value: &str) -> Option<String> {
        let mut buffer = [0u16; 2048];
        let mut size = std::mem::size_of_val(&buffer) as u32;
        // SAFETY: the buffer and its size are passed; the names live for the call.
        let status = unsafe { RegGetValueW(key, &HSTRING::from(sub), &HSTRING::from(value), RRF_RT_REG_SZ, None, Some(buffer.as_mut_ptr().cast()), Some(&mut size)) };
        status.is_ok().then(|| String::from_utf16_lossy(&buffer[..(size as usize / 2).saturating_sub(1)])).filter(|t| !t.trim().is_empty())
    }

    fn number(key: HKEY, sub: &str, value: &str) -> u32 {
        let (mut out, mut size) = (0u32, 4u32);
        // SAFETY: one DWORD and its size are passed.
        let status = unsafe { RegGetValueW(key, &HSTRING::from(sub), &HSTRING::from(value), RRF_RT_REG_DWORD, None, Some(std::ptr::addr_of_mut!(out).cast()), Some(&mut size)) };
        if status.is_ok() { out } else { 0 }
    }

    pub fn installed_programs() -> Vec<Listed> {
        let path = HSTRING::from(r"Software\Microsoft\Windows\CurrentVersion\Uninstall");
        let mut out: Vec<Listed> = Vec::new();
        for (root, view) in [(HKEY_CURRENT_USER, KEY_WOW64_64KEY), (HKEY_LOCAL_MACHINE, KEY_WOW64_64KEY), (HKEY_LOCAL_MACHINE, KEY_WOW64_32KEY)] {
            let mut key = HKEY::default();
            // SAFETY: a key opened to read, its names listed into a buffer of the size passed, closed.
            unsafe {
                if RegOpenKeyExW(root, &path, None, KEY_READ | view, &mut key).is_err() {
                    continue;
                }
                for i in 0.. {
                    let mut name = [0u16; 256];
                    let mut len = name.len() as u32;
                    if RegEnumKeyExW(key, i, Some(PWSTR(name.as_mut_ptr())), &mut len, None, None, None, None).is_err() {
                        break;
                    }
                    let sub = String::from_utf16_lossy(&name[..len as usize]);
                    if number(key, &sub, "SystemComponent") == 1 {
                        continue;
                    }
                    let (Some(name), Some(command)) = (text(key, &sub, "DisplayName"), text(key, &sub, "UninstallString")) else { continue };
                    let path = |value: &str| text(key, &sub, value).map(|t| PathBuf::from(t.trim().trim_matches('"')));
                    // "C:\Folder\Program.exe,0": the icon's number is not the file's.
                    let icon = text(key, &sub, "DisplayIcon").map(|t| PathBuf::from(t.rsplit_once(',').filter(|(_, n)| n.trim().parse::<i32>().is_ok()).map_or(t.as_str(), |(p, _)| p).trim().trim_matches('"')));
                    out.push(Listed { name, location: path("InstallLocation"), icon, command });
                }
                let _ = RegCloseKey(key);
            }
        }
        out
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    fn listed(name: &str, location: &str, command: &str) -> Listed {
        Listed { name: name.into(), location: (!location.is_empty()).then(|| PathBuf::from(location)), icon: None, command: command.into() }
    }

    fn from(path: &str, listed: &[Listed]) -> Origin {
        origin(Some(Path::new(path)), Path::new(r"C:\N4N0\Cacher\C.exe"), None, &[], listed)
    }

    #[test]
    fn a_program_is_removed_only_by_an_uninstaller_of_its_own() {
        let tool = listed("Face", r"C:\Program Files\Face\", r#""C:\Program Files\Face\unins000.exe" /x"#);
        let shared = listed("Everything", r"C:\Program Files", r"C:\Program Files\All\u.exe");
        let near = listed("Face 2", r"C:\Program Files\Face 2", r"C:\Program Files\Face 2\u.exe");
        let all = [shared, near, tool.clone()];
        assert_eq!(from(r"c:\program files\face\bin\Face.exe", &all), Origin::Uninstaller(tool.clone()));
        assert_eq!(from(r"C:\Program Files\Other\Other.exe", &all), Origin::Unknown);
        assert_eq!(from(r"C:\Program Files\Loose.exe", &all), Origin::Unknown);
        let by_command = listed("Face", "", r"C:\Program Files\Face\unins000.exe");
        assert_eq!(from(r"C:\Program Files\Face\Face.exe", &[by_command.clone()]), Origin::Uninstaller(by_command));
        let msi = listed("Face", "", "MsiExec.exe /I{1-2}");
        assert_eq!(from(r"C:\Program Files\Face\Face.exe", &[msi.clone()]), Origin::Unknown, "it does not say where it is");
        let icon = Listed { icon: Some(PathBuf::from(r"C:\Program Files\Face\Face.exe")), ..msi };
        assert_eq!(from(r"C:\Program Files\Face\Face.exe", &[icon.clone()]), Origin::Uninstaller(icon));
        let suite = listed("Suite", r"C:\Apps", r"C:\Apps\u.exe");
        let inner = listed("Inner", r"C:\Apps\Inner", r"C:\Apps\Inner\u.exe");
        assert_eq!(from(r"C:\Apps\Inner\I.exe", &[inner.clone(), suite]), Origin::Uninstaller(inner), "the closest one");
        assert_eq!(from(r"C:\N4N0\Cacher\c.EXE", &all), Origin::Ours);
    }

    #[test]
    fn a_steam_program_is_steams_alone_and_never_removes_steam() {
        let steam = std::env::temp_dir().join(format!("tool-origin-{}", uuid::Uuid::new_v4()));
        let apps = steam.join("steamapps");
        std::fs::create_dir_all(apps.join("common")).unwrap();
        std::fs::write(apps.join("appmanifest_77.acf"), "\"AppState\"\n{\n\t\"appid\"\t\t\"77\"\n\t\"StateFlags\"\t\t\"4\"\n\t\"installdir\"\t\t\"Face Tool\"\n}\n").unwrap();
        std::fs::write(apps.join("appmanifest_78.acf"), "\"AppState\"\n{\n\t\"StateFlags\"\t\t\"1026\"\n\t\"installdir\"\t\t\"Soon\"\n}\n").unwrap();
        let itself = [listed("Steam", &steam.to_string_lossy(), &format!("{}\\uninstall.exe", steam.display()))];
        let libraries = steam_libraries(&steam);
        let of = |path: Option<PathBuf>, app| origin(path.as_deref(), Path::new("C:/x.exe"), app, &libraries, &itself);
        assert_eq!(of(Some(apps.join("common/face tool/bin/Face.exe")), None), Origin::Steam(77));
        assert_eq!(of(Some(apps.join("common/Left/Left.exe")), None), Origin::Unknown);
        assert_eq!((of(None, Some(77)), of(None, Some(5))), (Origin::Steam(77), Origin::Unknown));
        assert_eq!(steam_installed(&libraries, 77), Some(apps.join("common").join("Face Tool")));
        assert_eq!((steam_installed(&libraries, 78), steam_has(&libraries, 78)), (None, true), "still downloading");
        std::fs::remove_dir_all(&steam).unwrap();
    }

    #[test]
    fn uninstall_commands_are_read_as_written() {
        let of = |t: &str| command(t).map(|(p, a)| (p.to_string_lossy().into_owned(), a));
        assert_eq!(of(r#""C:\A b\u.exe" /S "x""#), Some((r"C:\A b\u.exe".into(), r#"/S "x""#.into())));
        assert_eq!(of(r"C:\A b\u.exe --uninstall -s"), Some((r"C:\A b\u.exe".into(), "--uninstall -s".into())));
        assert_eq!(of("MsiExec.exe /I{AB-1}"), Some(("MsiExec.exe".into(), "/X{AB-1}".into())));
        assert_eq!((of(""), of("rundll32 x")), (None, None));
    }
}
