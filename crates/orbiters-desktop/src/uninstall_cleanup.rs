//! `--uninstall-cleanup` (batch 1203 A): what only the app knows how to undo, run by its uninstaller (`orbiters-setup`) once
//! the app has closed, before its files go. Today that is the VRChat bridge's entry in other tools' settings (Claude Code's
//! `claude mcp`, Codex's `config.toml`), taken away through the same commands Settings' Remove uses (`orbiters_addon::front_door::clients`):
//! only an entry under the bridge's name that leads to this computer (the bridge listens on its loopback), never one that
//! leads elsewhere, and nothing else of those tools. Each outcome is one line on standard output, which the uninstaller
//! keeps in its log and summary: `removed\t<what>` or `kept\t<what>\t<why>`.
//!
//! The uninstaller calls this only for an install whose record says its app has it (`InstallRecord::app_cleanup`): an
//! older app would take an unknown argument as an ordinary start.

use orbiters_addon::front_door::clients::{ClaudeCli, ClientCli, CodexCli, Entry};

/// The argument.
pub const ARGUMENT: &str = "--uninstall-cleanup";

/// One outcome.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Line {
    Removed(String),
    Kept(String, String),
}

impl Line {
    /// As the uninstaller reads it: tab-separated, one line (no tab or line break inside a part).
    pub fn text(&self) -> String {
        let clean = |s: &str| s.replace(['\t', '\r', '\n'], " ");
        match self {
            Line::Removed(what) => format!("removed\t{}", clean(what)), // i18n: not shown (the uninstaller reads it)
            Line::Kept(what, why) => format!("kept\t{}\t{}", clean(what), clean(why)), // i18n: not shown (the uninstaller reads it)
        }
    }
}

/// Whether `entry` is the app's own: it leads to this computer's loopback, where the bridge listens.
pub fn is_ours(entry: &Entry) -> bool {
    let Some(address) = entry.address.as_deref() else { return true };
    let rest = address.strip_prefix("http://").or_else(|| address.strip_prefix("https://")).unwrap_or(address);
    let host = rest.split(['/', '?']).next().unwrap_or("");
    let host = host.rsplit_once(':').map_or(host, |(h, _)| h);
    matches!(host, "127.0.0.1" | "localhost" | "[::1]")
}

/// Takes the bridge's entries out of `clients`.
pub fn clean(clients: &[&dyn ClientCli]) -> Vec<Line> {
    let mut lines = Vec::new();
    for cli in clients {
        let name = cli.client().name();
        let what = format!("the VRChat bridge in {name}"); // i18n: not shown (the uninstaller's log, in English)
        if !cli.installed() {
            continue;
        }
        match cli.read() {
            Ok(None) => {}
            Ok(Some(entry)) if !is_ours(&entry) => lines.push(Line::Kept(what, "it leads to another computer: not the app's".into())), // i18n: not shown (the uninstaller's log)
            Ok(Some(_)) => match cli.remove() {
                Ok(()) => lines.push(Line::Removed(what)),
                Err(why) => lines.push(Line::Kept(what, why)),
            },
            Err(why) => lines.push(Line::Kept(what, why)),
        }
    }
    lines
}

/// The command: Claude Code's and Codex's entries, for real.
pub fn run(_args: &[String]) -> anyhow::Result<()> {
    let (claude, codex) = (ClaudeCli { config_dir: None }, CodexCli { home: None });
    for line in clean(&[&claude, &codex]) {
        println!("{}", line.text());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbiters_addon::front_door::clients::Client;
    use std::sync::Mutex;

    struct Fake {
        client: Client,
        installed: bool,
        entry: Mutex<Option<Entry>>,
        removes: Mutex<u32>,
    }

    impl Fake {
        fn new(client: Client, installed: bool, address: Option<&str>) -> Self {
            let entry = address.map(|a| Entry { address: Some(a.to_string()), ..Default::default() });
            Self { client, installed, entry: Mutex::new(entry), removes: Mutex::new(0) }
        }
    }

    impl ClientCli for Fake {
        fn client(&self) -> Client {
            self.client
        }
        fn installed(&self) -> bool {
            self.installed
        }
        fn read(&self) -> Result<Option<Entry>, String> {
            Ok(self.entry.lock().unwrap().clone())
        }
        fn add(&self, _: &str, _: &str) -> Result<(), String> {
            unreachable!("an uninstall adds nothing")
        }
        fn remove(&self) -> Result<(), String> {
            *self.removes.lock().unwrap() += 1;
            *self.entry.lock().unwrap() = None;
            Ok(())
        }
    }

    /// The app's own entries go; one leading to another computer, a client not installed, or no entry, are left alone.
    #[test]
    fn only_the_apps_own_bridge_entries_go() {
        let claude = Fake::new(Client::ClaudeCode, true, Some("http://127.0.0.1:47615/mcp"));
        let codex = Fake::new(Client::Codex, true, Some("http://192.168.1.20:47615/mcp"));
        let lines = clean(&[&claude, &codex]);
        assert_eq!(lines, vec![Line::Removed("the VRChat bridge in Claude Code".into()), Line::Kept("the VRChat bridge in Codex".into(), "it leads to another computer: not the app's".into())]);
        assert_eq!((*claude.removes.lock().unwrap(), *codex.removes.lock().unwrap()), (1, 0));
        // A second run: nothing left to do, nothing said.
        assert!(clean(&[&claude]).is_empty());
        let absent = Fake::new(Client::Codex, false, Some("http://127.0.0.1:1/"));
        assert!(clean(&[&absent]).is_empty() && *absent.removes.lock().unwrap() == 0, "not installed: not touched");
    }

    #[test]
    fn loopback_is_the_apps_and_lines_stay_one_line() {
        for ours in ["http://127.0.0.1:47616/mcp", "http://localhost:47615", "http://[::1]:47615/x"] {
            assert!(is_ours(&Entry { address: Some(ours.into()), ..Default::default() }), "{ours}");
        }
        for theirs in ["https://example.com/mcp", "http://10.0.0.2:47615/"] {
            assert!(!is_ours(&Entry { address: Some(theirs.into()), ..Default::default() }), "{theirs}");
        }
        assert_eq!(Line::Kept("a\tb".into(), "x\ny".into()).text(), "kept\ta b\tx y");
    }
}
