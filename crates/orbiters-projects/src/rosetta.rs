//! Apple silicon Unity can ship an Intel-only package manager. Check the actual bundle,
//! since different releases (even of the same editor architecture) ship different helpers.
use crate::unity6::editors::{head_of, macho_arch, Arch};
use orbiters_i18n::tr;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NeedsRosetta {
    pub version: String,
    pub program: PathBuf,
}

impl std::fmt::Display for NeedsRosetta {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&tr!("Unity {version} needs Apple’s Rosetta to run {program}.", version = self.version, program = self.program.file_name().unwrap_or_default().to_string_lossy()))
    }
}

impl std::error::Error for NeedsRosetta {}

pub(crate) fn available() -> bool {
    // On macOS 27 the oah directory can contain just RosettaLinux. proc_translated
    // describes our own (native) process. Ask macOS to actually run an Intel slice.
    Command::new("/usr/bin/arch").args(["-x86_64", "/usr/bin/true"]).output().is_ok_and(|o| o.status.success())
}

pub(crate) fn check(editor: &Path, version: &str, can_run_intel: &dyn Fn() -> bool) -> Result<(), NeedsRosetta> {
    if Arch::here() != Arch::Arm64 {
        return Ok(());
    }
    let manager = crate::mac::enclosing_app(editor).map(|app| app.join("Contents/Resources/PackageManager/Server/UnityPackageManager"));
    for program in std::iter::once(editor).chain(manager.as_deref()) {
        let arch = macho_arch(&head_of(program));
        if arch.contains(&Arch::X86_64) && !arch.contains(&Arch::Arm64) {
            return if can_run_intel() { Ok(()) } else { Err(NeedsRosetta { version: version.into(), program: program.into() }) };
        }
    }
    Ok(())
}

pub fn install() -> Result<(), String> {
    install_with(&available, &software_update)
}

pub(crate) fn install_with(can_run_intel: &dyn Fn() -> bool, installer: &dyn Fn() -> Result<(), String>) -> Result<(), String> {
    if !can_run_intel() {
        installer()?;
        if !can_run_intel() {
            return Err(tr("The installer finished, but this Mac still can’t run Intel apps.").into());
        }
    }
    Ok(())
}

pub(crate) fn software_update() -> Result<(), String> {
    let output = Command::new("/usr/sbin/softwareupdate").args(["--install-rosetta", "--agree-to-license"]).output().map_err(|e| e.to_string())?;
    if output.status.success() {
        return Ok(());
    }
    let detail = format!("{}\n{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));
    Err(if detail.trim().is_empty() { output.status.to_string() } else { detail.trim().into() })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn only_a_program_without_an_arm_slice_requires_rosetta() {
        let tmp = tempfile::tempdir().unwrap();
        let contents = tmp.path().join("Unity.app/Contents");
        let editor = contents.join("MacOS/Unity");
        let server = contents.join("Resources/PackageManager/Server/UnityPackageManager");
        let arm = [0xcf, 0xfa, 0xed, 0xfe, 12, 0, 0, 1];
        let intel = [0xcf, 0xfa, 0xed, 0xfe, 7, 0, 0, 1];
        let mut fat = [0; 48];
        fat[..12].copy_from_slice(&[0xca, 0xfe, 0xba, 0xbe, 0, 0, 0, 2, 1, 0, 0, 7]);
        fat[28..32].copy_from_slice(&[1, 0, 0, 12]);
        assert_eq!(macho_arch(&arm), [Arch::Arm64]);
        assert_eq!(macho_arch(&intel), [Arch::X86_64]);
        assert_eq!(macho_arch(&fat), [Arch::X86_64, Arch::Arm64]);
        for path in [&editor, &server] {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, arm).unwrap();
        }
        let native = || check(&editor, "6000.7.1f1", &|| panic!("no probe needed")).unwrap();
        native();
        std::fs::write(&server, fat).unwrap();
        native();
        std::fs::write(&server, intel).unwrap();
        let blocked = check(&editor, "2022.3.22f1", &|| false).unwrap_err();
        assert_eq!(blocked.program, server);
        assert!(blocked.to_string().contains("UnityPackageManager"));
        check(&editor, "2022.3.22f1", &|| true).unwrap();
    }

    #[test]
    fn rosetta_is_checked_again_after_installing() {
        let ready = Cell::new(false);
        let probe = || ready.get();
        assert_eq!(install_with(&probe, &|| Err("offline".into())), Err("offline".into()));
        assert!(install_with(&probe, &|| Ok(())).is_err());
        install_with(&probe, &|| { ready.set(true); Ok(()) }).unwrap();
        install_with(&probe, &|| panic!("already installed")).unwrap();
    }
}
