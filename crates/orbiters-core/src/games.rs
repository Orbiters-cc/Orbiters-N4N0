//! Whether a game runs on this computer, told by the names of the programs alone: no program is opened, no window looked at. For what
//! has to keep out of a game's way before its anti-cheat looks round (the avatar on the desktop). Pure but for [`Library::read`].
//!
//! Seeing a game where there is none costs little, missing one may cost somebody their account: in doubt it is a game. Only what sits
//! in the tray all day is none: the shops' own programs, and the services an anti-cheat leaves running from the computer's start.

use crate::tool_origin::Listed;
use std::collections::{HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// A program's name as it is compared: lower case, without `.exe`.
pub fn stem(name: &str) -> String {
    let low = name.trim().to_lowercase();
    low.strip_suffix(".exe").map_or_else(|| low.clone(), str::to_string)
}

/// Anti-cheats that run while their game does, and what starts a game with one: by the beginning of the name.
const GUARDS: [&str; 13] = [
    "easyanticheat", "start_protected_game", "beservice", "belauncher", "eaanticheat", "eaacefserver", "gamemon", "npgamemon", "gameguard", "npggnt", "xigncode", "xxd-", "battleye",
];
/// And by its end: the games' own launchers for them, and every game made with the Unreal Engine.
const GUARDED: [&str; 7] = ["_be", "_eac", "_eac_eos", "battleye", "_protected_game", "-shipping", ".xem"];

/// Known games, most of them played against others: by their whole name. (Any other from Steam or Epic is found in its library.)
const GAMES: [&str; 168] = [
    "vrchat", "chilloutvr", "resonite", "neosvr", "rec room", "recroom", "recroom_oculus", // i18n: not shown (names of programs)
    // Riot. (The client's window: what stays in the tray is `RiotClientServices`, which is none.)
    "valorant", "leagueclient", "leagueclientux", "leagueclientuxrender", "league of legends", "lor", "2xko", "lion", "riotclientux", "riotclientuxrender", "riot client", // i18n: not shown (names of programs)
    // Valve, and what is played with FACEIT's or ESEA's anti-cheat.
    "cs2", "csgo", "dota2", "hl2", "tf", "tf_win64", "left4dead2", "deadlock", "project8", "faceitclient", "faceit", "eseaclient", "esea",
    // Epic, Krafton, Ubisoft.
    "fortnitelauncher", "fortnite", "tslgame", "rainbowsix", "rainbowsix_vulkan", "rainbowsix_dx11", "rainbowsixgame", "thedivision2", "xdefiant", "forhonor",
    // Activision: Ricochet.
    "cod", "cod_hq", "codhq", "modernwarfare", "blackops4", "blackops3", "blackopscoldwar", "vanguard", "mw2cr", "iw4x",
    // Electronic Arts, and Battlefield.
    "r5apex", "r5apex_dx12", "bf1", "bf3", "bf4", "bf6", "bfv", "bfh", "bf2042", "battlefield6", "starwarsbattlefront", "starwarsbattlefrontii", "titanfall2",
    // Blizzard.
    "overwatch", "wow", "wowt", "wowb", "wowclassic", "diablo iii", "diablo iii64", "diablo iv", "sc2", "sc2_x64", "starcraft", "hearthstone", "heroesofthestorm", "heroesofthestorm_x64", "warcraft iii", // i18n: not shown (names of programs)
    // HoYoverse, and others of its kind.
    "genshinimpact", "yuanshen", "starrail", "zenlesszonezero", "bh3", "nap", "wuthering waves", "nikke", "snowbreak", "towerfall", "qrsl", "arknights", "endfield", // i18n: not shown (names of programs)
    // Rockstar.
    "gta5", "gta5_enhanced", "playgtav", "playgtaviv", "gtaiv", "rdr2", "fivem", "redm", "ragemp_v",
    // Survival, extraction, and war.
    "rust", "rustclient", "escapefromtarkov", "escapefromtarkovarena", "dayz", "dayz_x64", "arma3", "arma3_x64", "armareforger", "armareforgersteam", "arma3battleye", "huntgame", "scum", "squadgame", "enlisted", "aces", "war thunder", "crossout", // i18n: not shown (names of programs)
    // Others against others.
    "rocketleague", "destiny2", "discovery", "discovery-d", "warframe", "warframe.x64", "smite", "smite2", "paladins", "brawlhalla", "fallguys_client_game", "helldivers2", "naraka", "narakabladepoint", "splitgate", "worldoftanks", "worldofwarships", "worldofwarships64",
    "streetfighter6", "roblox", "robloxplayerbeta", "minecraft.windows", "osu!", "sotgame", "haloinfinite", "mcc", "trackmania", "iracingsim64dx11", "forzahorizon5", "forzahorizon6", "acc", "ac2",
    // Played with many.
    "lostark", "blackdesert64", "ffxiv_dx11", "ffxiv", "newworld", "maplestory", "gw2-64", "gw2", "eso64", "runescape", "rs2client", "aion", "aion2", "tl", "pathofexile", "pathofexilesteam",
    "pathofexile_x64",
];

/// `fc25.exe`, `fifa23.exe`, `nba2k26.exe`, `cod22-cod.exe`: the year is in the name.
fn of_a_year(stem: &str) -> bool {
    let year = |rest: &str| rest.len() >= 2 && rest.bytes().take(2).all(|c| c.is_ascii_digit());
    ["fc", "fifa", "nba2k", "wwe2k", "madden", "f1_"].into_iter().any(|g| stem.strip_prefix(g).is_some_and(|rest| year(rest) && rest.len() <= 9))
        || stem.strip_prefix("cod").is_some_and(|rest| year(rest) && rest.contains("-cod"))
}

/// Whether a program of this name ([`stem`]) is a game, or runs only while one does.
pub fn is_game(stem: &str) -> bool {
    GAMES.contains(&stem) || GUARDS.iter().any(|g| stem.starts_with(g)) || GUARDED.iter().any(|g| stem.ends_with(g)) || of_a_year(stem)
}

/// The first of these programs that is a game: known here, or one of the person's own.
pub fn first<'a>(programs: impl IntoIterator<Item = &'a str>, library: &Library) -> Option<&'a str> {
    programs.into_iter().find(|name| {
        let stem = stem(name);
        is_game(&stem) || library.names.contains(&stem)
    })
}

/// What Steam and Epic sell that is no game, and may run all day: by the beginning of its folder's letters and digits.
const NO_GAMES: [&str; 66] = [
    // (The shops' own programs, where they are listed as the games are.)
    "battlenet", "ubisoftconnect", "ubisoftgamelauncher", "eadesktop",
    "steamvr", "steamworks", "steamcontroller", "steamlinuxruntime", "proton", "wallpaperengine", "ovrtoolkit", "ovradvancedsettings", "xsoverlay", "fpsvr", "desktopplus", "desktopportal", "liv", "vrcfacetracking", "vrcvideocacher", "vrcx",
    "standable", "slimevr", "driver4vr", "naturallocomotion", "openvr", "virtualdesktop", "animaze", "facerig", "vtubestudio", "vseeface", "vnyan", "warudo", "live2d", "hitem3d", "losslessscaling", "displayfusion", "soundpad", "voicemod", "voicemeeter", "obsstudio", "streamlabs", "sharex",
    "blender", "aseprite", "krita", "gimp", "substance", "adobesubstance", "godot", "unrealengine", "ue5", "ue4", "gamemaker", "rpgmaker", "tiled", "marmoset", "3dcoat", "zbrush", "sourcefilmmaker", "sourcesdk", "mateengine", "desktopmate", "livelywallpaper", "bongocat", "borderlessgaming", "playnite",
];
/// Programs that lie beside a game and have a name many others have too.
const NOT_BY_NAME: [&str; 30] = [
    "launcher", "setup", "install", "installer", "uninstall", "uninstaller", "update", "updater", "config", "configuration", "settings", "server", "node", "python", "pythonw", "java", "javaw", "ffmpeg", "ffprobe", "7z", "7za", "curl", "git", "dotnet", "steam", "crashpad_handler", "crashreporter", "crashreportclient", "cefsharp.browsersubprocess", "browser",
];
const NOT_BEGINNING: [&str; 11] = ["unins", "vc_redist", "vcredist", "dxsetup", "dotnetfx", "ndp", "unitycrashhandler", "qtwebengine", "crashhandler", "epicwebhelper", "oalinst"];

fn letters(name: &str) -> String {
    name.chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>().to_lowercase()
}
fn no_game(folder: &str) -> bool {
    let folder = letters(folder);
    NO_GAMES.iter().any(|n| folder.starts_with(n))
}

/// The person's own games, by the names of their programs: from the folders Steam and Epic say they are in.
#[derive(Clone, Debug, Default)]
pub struct Library {
    names: HashSet<String>,
    /// The folders they are from, when the lists of those were last written, and when that was looked at.
    folders: Vec<PathBuf>,
    from: Vec<Option<SystemTime>>,
    others: Vec<PathBuf>,
    looked: Option<SystemTime>,
}

/// The lists are looked at again after so long: a game may have come.
const AGAIN: Duration = Duration::from_secs(60);
/// Of one game: how many of its folders are looked into, at most.
const FOLDERS: usize = 160;

impl Library {
    /// Whether there may be news of it.
    pub fn is_due(&self) -> bool {
        self.looked.is_none_or(|at| at.elapsed().is_ok_and(|e| e > AGAIN))
    }

    /// Reads it again where Steam or Epic installed or removed something: seconds with many games, so on a thread of its own. (Steam
    /// writes its lists each time something is played: the folders are left alone then.) `steam`: its libraries; `epic`: the folder of
    /// its manifests; `others`: the folders of games from elsewhere ([`from_other_shops`]).
    pub fn read(&mut self, steam: &[PathBuf], epic: Option<&Path>, others: Vec<PathBuf>) {
        let written = |p: &Path| std::fs::metadata(p).and_then(|m| m.modified()).ok();
        let from: Vec<_> = steam.iter().map(|l| written(&l.join("steamapps"))).chain(epic.map(written)).collect();
        let before = self.looked.replace(SystemTime::now());
        if from == self.from && others == self.others && before.is_some() {
            return;
        }
        (self.from, self.others) = (from, others);
        let mut folders: Vec<PathBuf> = steam.iter().flat_map(|l| crate::tool_origin::steam_folders(l)).filter(|f| f.file_name().is_some_and(|n| !no_game(&n.to_string_lossy()))).collect();
        let (epics, programs): (Vec<_>, Vec<_>) = epic.map(epic_games).unwrap_or_default().into_iter().unzip();
        folders.extend(epics);
        folders.extend(self.others.iter().cloned());
        if folders != self.folders {
            self.names = folders.iter().flat_map(|f| programs_in(f)).chain(programs).collect();
            self.folders = folders;
        }
    }

    pub fn len(&self) -> usize {
        self.names.len()
    }

    pub fn is_empty(&self) -> bool {
        self.names.is_empty()
    }
}

/// The names of the programs in a game's folder: near its top, and deeper only where programs are kept.
fn programs_in(folder: &Path) -> Vec<String> {
    const KEPT_IN: [&str; 11] = ["bin", "win64", "win32", "x64", "x86", "wingdk", "retail", "release", "game", "system", "client"];
    let (mut names, mut next, mut seen) = (vec![], VecDeque::from([(folder.to_path_buf(), 0)]), 0);
    while let Some((dir, deep)) = next.pop_front() {
        seen += 1;
        if seen > FOLDERS {
            break;
        }
        for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let name = e.file_name().to_string_lossy().to_lowercase();
            // (What only points elsewhere is neither.)
            let Ok(kind) = e.file_type() else { continue };
            if kind.is_dir() && (deep < 2 || deep < 5 && KEPT_IN.iter().any(|k| name.contains(k))) {
                next.push_back((e.path(), deep + 1));
            } else if kind.is_file() && name.ends_with(".exe") {
                let stem = stem(&name);
                if !NOT_BY_NAME.contains(&stem.as_str()) && !NOT_BEGINNING.iter().any(|b| stem.starts_with(b)) {
                    names.push(stem);
                }
            }
        }
    }
    names
}

/// Epic's games by its manifests: where each is, and the program it starts.
fn epic_games(manifests: &Path) -> Vec<(PathBuf, String)> {
    let read = |path: PathBuf| {
        let item: serde_json::Value = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
        let text = |key: &str| item.get(key).and_then(|v| v.as_str()).filter(|t| !t.is_empty());
        let kinds: Vec<&str> = item.get("AppCategories").and_then(|v| v.as_array()).into_iter().flatten().filter_map(|k| k.as_str()).collect();
        let game = (kinds.is_empty() || kinds.contains(&"games")) && !text("DisplayName").is_some_and(no_game);
        let program = text("LaunchExecutable")?.rsplit(['/', '\\']).next()?.to_string();
        game.then_some((PathBuf::from(text("InstallLocation")?), stem(&program)))
    };
    std::fs::read_dir(manifests).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "item")).filter_map(read).collect()
}

/// The games of EA, Ubisoft, GOG and Battle.net, by what each put into Windows' list of installed programs, and Xbox's on these drives.
pub fn from_other_shops(listed: &[Listed], drives: &[PathBuf]) -> Vec<PathBuf> {
    let sold = |l: &Listed| {
        let command = l.command.to_lowercase();
        ["\\eainstaller\\", "uplay://", "blizzard uninstaller"].iter().any(|c| command.contains(c)) // i18n: not shown (names of programs)
    };
    // (GOG leaves a file of its own beside each of its games.)
    let gog = |l: &Listed, folder: &Path| {
        l.command.to_lowercase().contains("unins") && std::fs::read_dir(folder).is_ok_and(|d| d.flatten().any(|e| e.file_name().to_string_lossy().to_lowercase().starts_with("goggame-")))
    };
    let folders = |d: PathBuf| std::fs::read_dir(d).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect::<Vec<_>>();
    let mut all: Vec<PathBuf> = listed.iter().filter_map(|l| l.location.clone().filter(|f| f.parent().is_some() && (sold(l) || gog(l, f)))).collect();
    all.extend(drives.iter().flat_map(|d| folders(d.join("XboxGames"))));
    all.retain(|f| f.file_name().is_some_and(|n| !no_game(&n.to_string_lossy())));
    all
}

/// A game runs, as it is acted on: from the moment one is seen until ten seconds after the last one is gone.
#[derive(Debug, Default)]
pub struct Runs {
    last: Option<std::time::Instant>,
}
/// (Between a game's launcher and the game there may be none for a moment.)
pub const OVER_AFTER: Duration = Duration::from_secs(10);
impl Runs {
    pub fn now(&mut self, seen: bool, now: std::time::Instant) -> bool {
        if seen {
            self.last = Some(now);
        }
        if self.last.is_some_and(|l| now.saturating_duration_since(l) >= OVER_AFTER) {
            self.last = None;
        }
        self.last.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    /// A computer on which nobody plays: the shops, their helpers, and the services anti-cheats leave running.
    const AT_REST: [&str; 26] = [
        "System", "svchost.exe", "explorer.exe", "Code.exe", "codium.exe", "steam.exe", "steamwebhelper.exe", "SteamService.exe", "EpicGamesLauncher.exe", "EpicWebHelper.exe", "RiotClientServices.exe", "RiotClientCrashHandler.exe",
        "vgtray.exe", "vgc.exe", "FACEITService.exe", "Discord.exe", "Battle.net.exe", "Agent.exe", "EADesktop.exe", "EABackgroundService.exe", "GameBar.exe", "gamingservices.exe", "wallpaper64.exe", "launcher.exe", "Unity.exe", "orbiters-desktop.exe",
    ];

    fn first_of(more: &[&'static str], library: &Library) -> Option<&'static str> {
        first(AT_REST.into_iter().chain(more.iter().copied()), library)
    }

    #[test]
    fn a_game_is_known_by_its_name_and_a_tray_is_none() {
        let none = Library::default();
        assert_eq!(first_of(&[], &none), None);
        for game in [
            "VRChat.exe", "start_protected_game.exe", "EasyAntiCheat_EOS.exe", "VALORANT-Win64-Shipping.exe", "VALORANT.exe", "RiotClientUx.exe", "Riot Client.exe", "LeagueClientUxRender.exe", "League of Legends.exe", "BEService_x64.exe",
            "FortniteClient-Win64-Shipping_BE.exe", "EAAntiCheat.GameService.exe", "bf2042.exe", "cod.exe", "cod24-cod.exe", "cs2.exe", "FACEITClient.exe", "GameMon.des", "xxd-0.xem", "GenshinImpact.exe", "StarRail.exe", "FC26.exe", "fifa23.exe",
            "SomethingNobodyKnows-Win64-Shipping.exe", "RainbowSix_BE.exe",
        ] {
            assert_eq!(first_of(&[game], &none), Some(game));
        }
        // Names that only begin as one does.
        for no in ["fc.exe", "fcitx5.exe", "codex.exe", "acrobat.exe", "rustc.exe", "rust-analyzer.exe", "tlauncher.exe", "wowsrv.exe"] {
            assert_eq!(first_of(&[no], &none), None, "{no}");
        }
    }

    /// The person's own games, from Steam's and Epic's folders; what else is sold there is none, nor is what many programs are called.
    #[test]
    fn the_persons_own_games_are_games() {
        let home = std::env::temp_dir().join(format!("n4n0-games-{}", uuid::Uuid::new_v4()));
        let file = |path: &str, text: &str| {
            let path = home.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        };
        let app = |id: u32, folder: &str| file(&format!("steam/steamapps/appmanifest_{id}.acf"), &format!("\"AppState\"\n{{\n\t\"appid\"\t\t\"{id}\"\n\t\"StateFlags\"\t\t\"4\"\n\t\"installdir\"\t\t\"{folder}\"\n}}\n"));
        app(1, "Small Farm");
        app(2, "wallpaper_engine");
        app(3, "Deep One");
        file("steam/steamapps/common/Small Farm/SmallFarm.exe", "");
        file("steam/steamapps/common/Small Farm/UnityCrashHandler64.exe", "");
        file("steam/steamapps/common/Small Farm/launcher.exe", "");
        file("steam/steamapps/common/wallpaper_engine/wallpaper64.exe", "");
        file("steam/steamapps/common/Deep One/Deep/Project/Binaries/Win64/DeepOne.exe", "");
        file("steam/steamapps/common/Deep One/Deep/Content/Films/Tool.exe", "");
        file("steam/steamapps/common/Removed/Removed.exe", "");
        let found = home.join("epic-games").join("Kart");
        file("epic-games/Kart/bin/KartGame.exe", "");
        file("epic/a.item", &serde_json::json!({ "DisplayName": "Kart", "InstallLocation": found, "LaunchExecutable": "bin/Kart.exe", "AppCategories": ["public", "games", "applications"] }).to_string());
        file("epic/b.item", &serde_json::json!({ "DisplayName": "Unreal Engine", "InstallLocation": found, "LaunchExecutable": "UnrealEditor.exe", "AppCategories": ["engines"] }).to_string());
        file("epic/c.item", "not a manifest");
        // From elsewhere: as each of them lists its games. A shop's own program, and what is no game, are none.
        file("ea/Shooter/Shooter.exe", "");
        file("ubi/Tower/Tower.exe", "");
        file("bnet/Orcs/Orcs.exe", "");
        file("bnet/Battle.net/Battle.net.exe", "");
        file("gog/Old One/goggame-1207658924.info", "");
        file("gog/Old One/OldOne.exe", "");
        file("tool/Editor/Editor.exe", "");
        file("drive/XboxGames/Box/Content/Box.exe", "");
        let listed = |folder: &str, command: &str| Listed { name: folder.into(), location: Some(home.join(folder)), icon: None, command: command.into() };
        let all = [
            listed("ea/Shooter", r#""C:\Program Files\Common Files\EAInstaller\Shooter\Cleanup.exe" uninstall_game"#),
            listed("ubi/Tower", r#""C:\Ubisoft\upc.exe" uplay://uninstall/635"#),
            listed("bnet/Orcs", r#""C:\ProgramData\Battle.net\Agent\Blizzard Uninstaller.exe" --uid=orcs"#),
            listed("bnet/Battle.net", r#""C:\ProgramData\Battle.net\Agent\Blizzard Uninstaller.exe" --uid=battle.net"#),
            listed("gog/Old One", r#""D:\Old One\unins000.exe""#),
            listed("tool/Editor", r#""C:\Editor\unins000.exe""#),
        ];
        let others = || from_other_shops(&all, &[home.join("drive"), home.join("no drive")]);
        let mut library = Library::default();
        assert!(library.is_due());
        library.read(&[home.join("steam")], Some(&home.join("epic")), others());
        assert!(!library.is_due());
        let mut names: Vec<_> = library.names.iter().map(String::as_str).collect();
        names.sort_unstable();
        assert_eq!(names, ["box", "deepone", "kart", "kartgame", "oldone", "orcs", "shooter", "smallfarm", "tower"]);
        assert_eq!(first_of(&["SmallFarm.exe"], &library), Some("SmallFarm.exe"));
        assert_eq!(first_of(&[], &library), None);
        // One is put there: known at the next look.
        file("steam/steamapps/common/New/NewGame.exe", "");
        app(4, "New");
        library.read(&[home.join("steam")], Some(&home.join("epic")), others());
        assert!(library.names.contains("newgame"));
        let _ = std::fs::remove_dir_all(&home);
    }

    /// At once, and not over before ten seconds without any.
    #[test]
    fn a_game_is_over_ten_seconds_after_the_last() {
        let (mut runs, t) = (Runs::default(), Instant::now());
        let at = |s: u64| t + Duration::from_secs(s);
        assert!(!runs.now(false, at(0)));
        assert!(runs.now(true, at(2)));
        assert!(runs.now(false, at(11)), "its launcher is gone, the game has yet to be there");
        assert!(runs.now(true, at(12)));
        assert!(runs.now(false, at(21)));
        assert!(!runs.now(false, at(22)));
        assert!(!runs.now(false, at(40)));
    }
}
