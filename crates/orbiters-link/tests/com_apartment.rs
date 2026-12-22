//! Windows: COM's multithreaded apartment (MTA) under the link, whatever the program's other threads do.
//!
//! iroh asks Windows for the default route through WMI (`netwatch`, on a thread of tokio's blocking pool that joins no
//! apartment). While another thread of the program is in the MTA, that thread uses it without having asked for it; when
//! the other one leaves last, COM ends the apartment and unloads WMI's DLLs under the calls still running (the desktop
//! tests' access violations of 2026-12-21, on threads named `orbiters-link`). The link holds the MTA itself.
#![cfg(windows)]

mod common;

use common::*;
use orbiters_link::memory::MemoryBoard;
use orbiters_link::Handlers;
use std::sync::mpsc;
use std::time::{Duration, Instant};
use windows::core::w;
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;

const CHILD: &str = "ORBITERS_LINK_COM_CHILD";

/// In a process of its own: a fault there fails this test instead of ending the run, and no other test's apartment is in it.
#[test]
fn wmi_stays_loaded_under_the_link_when_another_thread_leaves_the_apartment() {
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--ignored", "--exact", "the_apartment_s_other_thread_leaves", "--test-threads=1", "--nocapture"])
        .env(CHILD, "1")
        .output()
        .unwrap();
    let text = format!("{}\n{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));
    assert!(output.status.success(), "the child ended with {:?}:\n{text}", output.status.code().map(|c| format!("{:#x}", c as u32)));
    assert!(text.contains("WMI is still loaded"), "{text}");
}

fn wmi_loaded() -> bool {
    // SAFETY: a plain question about this process's modules.
    unsafe { GetModuleHandleW(w!("fastprox.dll")) }.is_ok()
}

#[test]
#[ignore = "run in a child process by wmi_stays_loaded_under_the_link_when_another_thread_leaves_the_apartment"]
fn the_apartment_s_other_thread_leaves() {
    if std::env::var_os(CHILD).is_none() {
        return;
    }
    let (joined_tx, joined) = mpsc::channel();
    let (leave_tx, leave) = mpsc::channel::<()>();
    let other = std::thread::spawn(move || {
        // SAFETY: joins the MTA and leaves it, as a video's player or a sound's thread does.
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.ok().unwrap();
        joined_tx.send(()).unwrap();
        let _ = leave.recv();
        // SAFETY: balances the call above, on its thread.
        unsafe { CoUninitialize() };
    });
    joined.recv().unwrap();

    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(1).enable_all().build().unwrap();
    let device = runtime.block_on(device(1, &MemoryBoard::new(), &[], Handlers::new(), Setup::default()));
    let start = Instant::now();
    while !wmi_loaded() {
        assert!(start.elapsed() < Duration::from_secs(20), "the link did not ask WMI for the default route: this test has nothing to look at");
        std::thread::sleep(Duration::from_millis(1));
    }
    leave_tx.send(()).unwrap();
    other.join().unwrap();
    std::thread::sleep(Duration::from_millis(500));
    assert!(wmi_loaded(), "WMI's code was unloaded under the link when the other thread left the apartment");
    println!("WMI is still loaded");
    runtime.block_on(device.link.shutdown());
}
