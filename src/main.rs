#![windows_subsystem = "windows"]

use anyhow::Result;
use clap::{Parser, Subcommand};
use std::cell::Cell;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::{env, path::PathBuf};
use winreg::enums::*;
use winreg::RegKey;

const ENV_VALUE_NAME: &str = "FAV_TRAY_APPS";
const RUN_VALUE_NAME: &str = "FavTray";

// Icon is embedded into the exe via build script `build.rs` (winres) when available.

#[derive(Parser)]
#[command(name = "FavTray")]
struct Cli {
    #[command(subcommand)]
    cmd: Option<Commands>,
    /// Run in tray mode (default GUI loop)
    #[arg(long)]
    tray: bool,
}

#[derive(Subcommand)]
enum Commands {
    /// Add an application path to the shortcuts list
    Add { path: PathBuf },
    /// Remove an application by index (0-based) or exact path
    Remove { which: String },
    /// List saved shortcuts
    List,
    /// Install to AppData, create Start Menu shortcut, enable autorun
    Install,
    /// Remove installed files, Start Menu shortcut, and autorun
    Uninstall,
    /// Called by the UninstallString (Windows Add/Remove Programs)
    SelfUninstall,
    /// Create a local code-signing cert, trust it, and sign the EXE + signing script
    SelfSign,
    /// Run a saved shortcut by index
    Run { index: usize },
}

fn main() -> Result<()> {
    let cli = Cli::parse();

    if let Some(cmd) = cli.cmd {
        match cmd {
            Commands::Add { path } => {
                add_shortcut(path)?;
            }
            Commands::Remove { which } => {
                remove_shortcut(&which)?;
            }
            Commands::List => {
                for (i, p) in read_shortcuts()?.iter().enumerate() {
                    println!("{}: {}", i, p);
                }
            }
            Commands::Install => {
                install_self()?;
            }
            Commands::Uninstall => {
                uninstall_self()?;
            }
            Commands::SelfUninstall => {
                uninstall_self()?;
            }
            Commands::SelfSign => {
                run_selfsign()?;
            }
            Commands::Run { index } => {
                let list = read_shortcuts()?;
                if index < list.len() {
                    run_path(&list[index]);
                } else {
                    eprintln!("index out of range");
                }
            }
        }

        return Ok(());
    }

    if cli.tray || cli.cmd.is_none() {
        run_tray()?;
    } else {
        println!("Use subcommands: add/remove/list/autorun-install/autorun-uninstall/install-self/uninstall-self/run");
    }

    Ok(())
}

fn read_shortcuts() -> Result<Vec<String>> {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let env = hkcu.open_subkey_with_flags("Environment", KEY_READ)?;
    match env.get_value::<String, _>(ENV_VALUE_NAME) {
        Ok(s) => {
            let v: Vec<String> = serde_json::from_str(&s).unwrap_or_default();
            Ok(v)
        }
        Err(_) => Ok(Vec::new()),
    }
}

fn write_shortcuts(list: &[String]) -> Result<()> {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let (env, _disp) = hkcu.create_subkey("Environment")?;
    let s = serde_json::to_string(list)?;
    env.set_value(ENV_VALUE_NAME, &s)?;
    // Notify system about environment change so new processes pick it up immediately
    #[cfg(target_os = "windows")]
    {
        let _ = broadcast_env_change();
    }
    Ok(())
}

#[cfg(target_os = "windows")]
fn broadcast_env_change() -> Result<()> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use winapi::shared::minwindef::LPARAM;
    use winapi::shared::minwindef::UINT;
    use winapi::um::winuser::{
        SendMessageTimeoutW, HWND_BROADCAST, SMTO_ABORTIFHUNG, WM_SETTINGCHANGE,
    };

    // lparam should point to the wide string "Environment"
    let s: Vec<u16> = OsStr::new("Environment")
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let lparam = s.as_ptr() as LPARAM;

    unsafe {
        let mut _result: usize = 0;
        let _ = SendMessageTimeoutW(
            HWND_BROADCAST,
            WM_SETTINGCHANGE,
            0 as usize,
            lparam as isize,
            SMTO_ABORTIFHUNG,
            5000 as UINT,
            &mut _result as *mut _ as *mut usize,
        );
    }

    Ok(())
}

fn add_shortcut(path: PathBuf) -> Result<()> {
    let mut list = read_shortcuts()?;
    let p = path.to_string_lossy().into_owned();
    if !list.contains(&p) {
        list.push(p);
        write_shortcuts(&list)?;
        println!("Added shortcut");
    } else {
        println!("Path already present");
    }
    Ok(())
}

fn remove_shortcut(which: &str) -> Result<()> {
    let mut list = read_shortcuts()?;
    if let Ok(idx) = which.parse::<usize>() {
        if idx < list.len() {
            list.remove(idx);
            write_shortcuts(&list)?;
            println!("Removed index {}", idx);
        } else {
            eprintln!("index out of range");
        }
        return Ok(());
    }

    // try remove by exact path
    if let Some(pos) = list.iter().position(|x| x == which) {
        list.remove(pos);
        write_shortcuts(&list)?;
        println!("Removed path");
    } else {
        eprintln!("not found");
    }

    Ok(())
}

fn run_path(path: &str) {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        // DETACHED_PROCESS (0x00000008) — no console window, fully detached from parent
        const DETACHED_PROCESS: u32 = 0x00000008;
        let _ = Command::new("cmd")
            .args(["/C", path])
            .creation_flags(DETACHED_PROCESS)
            .spawn();
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = Command::new(path).spawn();
    }
}

fn install_self() -> Result<()> {
    let exe = env::current_exe()?;
    let exe_name = exe
        .file_name()
        .ok_or_else(|| anyhow::anyhow!("invalid exe name"))?;
    let local = env::var("LOCALAPPDATA")?;
    let install_dir = PathBuf::from(local).join("FavTray");
    std::fs::create_dir_all(&install_dir)?;
    let dest = install_dir.join(exe_name);

    if dest.exists() {
        println!("Already installed at {}", dest.display());
    } else {
        std::fs::copy(&exe, &dest)?;
        println!("Copied to {}", dest.display());
    }

    // create Start Menu shortcut
    let appdata = env::var("APPDATA")?;
    let start_menu =
        PathBuf::from(appdata).join("Microsoft\\Windows\\Start Menu\\Programs\\FavTray");
    std::fs::create_dir_all(&start_menu)?;
    let lnk = start_menu.join("FavTray.lnk");

    let ps = format!(
        "$s=(New-Object -COM WScript.Shell).CreateShortcut('{}');$s.TargetPath='{}';$s.WorkingDirectory='{}';$s.Save()",
        lnk.display(),
        dest.display(),
        install_dir.display()
    );

    let status = Command::new("powershell")
        .args(["-NoProfile", "-Command", &ps])
        .status();

    match status {
        Ok(s) if s.success() => println!("Start Menu shortcut created"),
        _ => println!("Warning: shortcut creation may have failed; you can create it manually"),
    }

    // register uninstall entry in HKCU
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let (unkey, _disp) =
        hkcu.create_subkey("Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\FavTray")?;
    unkey.set_value("DisplayName", &"FavTray")?;
    let uninstall_string = format!("\"{}\" SelfUninstall", dest.display());
    unkey.set_value("UninstallString", &uninstall_string)?;
    unkey.set_value(
        "InstallLocation",
        &install_dir.to_string_lossy().to_string(),
    )?;
    unkey.set_value("DisplayIcon", &dest.to_string_lossy().to_string())?;

    // Enable autorun from the installed location
    let (run, _) = hkcu.create_subkey("Software\\Microsoft\\Windows\\CurrentVersion\\Run")?;
    run.set_value(RUN_VALUE_NAME, &dest.to_string_lossy().to_string())?;

    println!("Installed and autorun enabled");
    Ok(())
}

fn uninstall_self() -> Result<()> {
    let local = env::var("LOCALAPPDATA")?;
    let install_dir = PathBuf::from(local).join("FavTray");
    let exe = env::current_exe()?;
    let exe_name = exe
        .file_name()
        .ok_or_else(|| anyhow::anyhow!("invalid exe name"))?;
    let installed_exe = install_dir.join(exe_name);

    let hkcu = RegKey::predef(HKEY_CURRENT_USER);

    // Remove autorun
    if let Ok(run) = hkcu.open_subkey_with_flags(
        "Software\\Microsoft\\Windows\\CurrentVersion\\Run",
        KEY_WRITE,
    ) {
        let _ = run.delete_value(RUN_VALUE_NAME);
    }

    // Remove uninstall registry key
    if let Ok(un) = hkcu.open_subkey_with_flags(
        "Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall",
        KEY_WRITE,
    ) {
        let _ = un.delete_subkey("FavTray");
    }

    // remove Start Menu shortcut
    if let Ok(appdata) = env::var("APPDATA") {
        let base =
            PathBuf::from(&appdata).join("Microsoft\\Windows\\Start Menu\\Programs\\FavTray");
        let lnk = base.join("FavTray.lnk");
        let _ = std::fs::remove_file(&lnk);
        // try remove folder
        let folder = base;
        let _ = std::fs::remove_dir(&folder);
    }

    // If we're not running from the installed location, just delete the dir
    if exe != installed_exe {
        if install_dir.exists() {
            let _ = std::fs::remove_dir_all(&install_dir);
            println!("Removed installed files");
        }
        println!("Uninstall complete");
        return Ok(());
    }

    // If we are running from the installed exe, spawn a cmd script to remove after exit
    let tmp = env::var("TEMP").unwrap_or_else(|_| ".".to_string());
    let script = PathBuf::from(tmp).join("FavTray_uninstall.cmd");
    let cmd = format!(
        "@echo off\ntimeout /t 2 /nobreak >nul\nrd /s /q \"{}\"\nif exist \"{}\" del \"{}\"\nreg delete HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\FavTray /f\nif exist \"%~f0\" del \"%~f0\"\n",
        install_dir.display(),
        script.display(),
        script.display()
    );
    std::fs::write(&script, cmd)?;
    // spawn the script detached
    let _ = Command::new("cmd")
        .args(["/C", &script.to_string_lossy()])
        .spawn()?;
    println!("Uninstall will complete after the app exits");
    // exit current process to allow removal
    std::process::exit(0);
}

fn is_installed() -> Result<bool> {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    // check for uninstall registry key
    let un_exists = hkcu
        .open_subkey("Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\FavTray")
        .is_ok();

    // check for installed exe in LOCALAPPDATA\FavTray
    let local = env::var("LOCALAPPDATA").unwrap_or_default();
    let install_dir = PathBuf::from(local).join("FavTray");
    let exe = env::current_exe()?;
    let exe_name = exe
        .file_name()
        .ok_or_else(|| anyhow::anyhow!("invalid exe name"))?;
    let installed_exe = install_dir.join(exe_name);

    Ok(un_exists || installed_exe.exists())
}

fn run_tray() -> Result<()> {
    use tray_item::TrayItem;
    let mut tray = TrayItem::new("FavTray", tray_item::IconSource::Resource("tray-default"))?;

    // ── Shortcuts ─────────────────────────────────────
    let shortcuts = read_shortcuts().unwrap_or_default();
    if !shortcuts.is_empty() {
        tray.add_label("Shortcuts")?;
        for p in &shortcuts {
            let label = std::path::Path::new(p)
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| p.clone());
            let path = p.clone();
            tray.add_menu_item(&label, move || run_path(&path))?;
        }
        tray.inner_mut().add_separator()?;
    }

    // ── Manage ────────────────────────────────────────
    tray.add_label("Manage")?;
    tray.add_menu_item("Manage Shortcuts", || open_manage_window())?;
    tray.inner_mut().add_separator()?;

    // ── App ───────────────────────────────────────────
    tray.add_label("App")?;
    // Add Install/Uninstall which relaunch the app after action so the menu refreshes
    if is_installed().unwrap_or(false) {
        tray.add_menu_item("Uninstall", || {
            // perform uninstall; if it returns normally, relaunch to refresh menu
            let _ = (|| -> Result<()> {
                uninstall_self()?;
                // Relaunch current exe to refresh tray (if uninstall didn't exit the process)
                let exe = env::current_exe()?;
                let _ = Command::new(exe).spawn();
                std::process::exit(0);
            })();
        })?;
    } else {
        tray.add_menu_item("Install", || {
            // perform install then launch installed exe and exit current process
            let _ = (|| -> Result<()> {
                install_self()?;
                // determine installed exe path
                let exe = env::current_exe()?;
                let exe_name = exe
                    .file_name()
                    .ok_or_else(|| anyhow::anyhow!("invalid exe name"))?;
                let local = env::var("LOCALAPPDATA")?;
                let installed = PathBuf::from(local).join("FavTray").join(exe_name);
                if installed.exists() {
                    let _ = Command::new(installed).spawn();
                    std::process::exit(0);
                }
                Ok(())
            })();
        })?;
    }
    tray.inner_mut().add_separator()?;

    tray.add_menu_item("Exit", || std::process::exit(0))?;

    loop {
        std::thread::sleep(std::time::Duration::from_secs(60));
    }
}

// ════════════════════════════════════════════════════════════════════════════
// Manage Shortcuts window — native Win32 dialog
// ════════════════════════════════════════════════════════════════════════════

static MANAGE_OPEN: AtomicBool = AtomicBool::new(false);

thread_local! {
    // Stores the HWND of the listbox as usize (HWND is *mut T, not Send)
    static MANAGE_LIST_HW:    Cell<usize> = Cell::new(0);
    // GDI objects created per-window, cleaned up in WM_DESTROY
    static MANAGE_FONT:       Cell<usize> = Cell::new(0);
    static MANAGE_BLACK_BRUSH: Cell<usize> = Cell::new(0);
}

fn to_wide_nul(s: &str) -> Vec<u16> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    OsStr::new(s)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

const MGR_IDC_LIST: u16 = 100;
const MGR_IDC_ADD: u16 = 101;
const MGR_IDC_REMOVE: u16 = 102;
const MGR_IDC_SAVE: u16 = 103;
const MGR_IDC_CANCEL: u16 = 104;

unsafe extern "system" fn manage_wnd_proc(
    hwnd: winapi::shared::windef::HWND,
    msg: winapi::shared::minwindef::UINT,
    wp: winapi::shared::minwindef::WPARAM,
    lp: winapi::shared::minwindef::LPARAM,
) -> winapi::shared::minwindef::LRESULT {
    use winapi::shared::minwindef::LOWORD;
    use winapi::shared::windef::HMENU;
    use winapi::um::libloaderapi::GetModuleHandleW;
    use winapi::um::wingdi::*;
    use winapi::um::winuser::*;

    // Phosphor-green on black palette (COLORREF = 0x00BBGGRR)
    const BG: u32 = 0x00_00_00_00; // black
    const FG: u32 = 0x00_40_FF_00; // phosphor green  R=0 G=255 B=64

    match msg {
        WM_CREATE => {
            let hmod = GetModuleHandleW(std::ptr::null());

            // Consolas monospace font ~11pt
            let font = CreateFontW(
                -15, 0, 0, 0,
                FW_NORMAL,
                0, 0, 0,
                DEFAULT_CHARSET,
                OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS,
                CLEARTYPE_QUALITY,
                FIXED_PITCH | FF_MODERN,
                to_wide_nul("Consolas").as_ptr(),
            );
            MANAGE_FONT.with(|c| c.set(font as usize));

            let brush = CreateSolidBrush(BG);
            MANAGE_BLACK_BRUSH.with(|c| c.set(brush as usize));

            let fw = font as usize;

            // ─ SHORTCUTS header label
            let lbl = CreateWindowExW(
                0,
                to_wide_nul("STATIC").as_ptr(),
                to_wide_nul("─ SHORTCUTS ───────────────────────────────────").as_ptr(),
                WS_CHILD | WS_VISIBLE | SS_SIMPLE,
                10, 8, 384, 20,
                hwnd, 110usize as HMENU, hmod, std::ptr::null_mut(),
            );
            SendMessageW(lbl, WM_SETFONT, fw, 1);

            // Listbox (plain border — no sunken 3-D edge)
            let list = CreateWindowExW(
                0,
                to_wide_nul("LISTBOX").as_ptr(), to_wide_nul("").as_ptr(),
                WS_CHILD | WS_VISIBLE | LBS_NOTIFY | WS_VSCROLL
                    | LBS_NOINTEGRALHEIGHT | WS_BORDER,
                10, 32, 384, 210,
                hwnd, MGR_IDC_LIST as usize as HMENU, hmod, std::ptr::null_mut(),
            );
            SendMessageW(list, WM_SETFONT, fw, 1);
            MANAGE_LIST_HW.with(|c| c.set(list as usize));

            for s in read_shortcuts().unwrap_or_default() {
                let w = to_wide_nul(&s);
                SendMessageW(list, LB_ADDSTRING, 0, w.as_ptr() as isize);
            }

            // Separator line
            let sep = CreateWindowExW(
                0,
                to_wide_nul("STATIC").as_ptr(),
                to_wide_nul("────────────────────────────────────────────────").as_ptr(),
                WS_CHILD | WS_VISIBLE | SS_SIMPLE,
                10, 247, 384, 18,
                hwnd, 111usize as HMENU, hmod, std::ptr::null_mut(),
            );
            SendMessageW(sep, WM_SETFONT, fw, 1);

            // Buttons
            for &(label, id, x) in &[
                ("[ ADD  ]",  MGR_IDC_ADD,    10i32),
                ("[REMOVE]",  MGR_IDC_REMOVE, 108i32),
                ("[ SAVE ]",  MGR_IDC_SAVE,   226i32),
                ("[ CLOSE]",  MGR_IDC_CANCEL, 314i32),
            ] {
                let btn = CreateWindowExW(
                    0,
                    to_wide_nul("BUTTON").as_ptr(), to_wide_nul(label).as_ptr(),
                    WS_CHILD | WS_VISIBLE | BS_FLAT | BS_PUSHBUTTON,
                    x, 268, 88, 26,
                    hwnd, id as usize as HMENU, hmod, std::ptr::null_mut(),
                );
                SendMessageW(btn, WM_SETFONT, fw, 1);
            }
            0
        }

        // Paint all control backgrounds black with green text
        WM_CTLCOLORSTATIC | WM_CTLCOLORLISTBOX | WM_CTLCOLORBTN => {
            let hdc = wp as winapi::shared::windef::HDC;
            SetTextColor(hdc, FG);
            SetBkColor(hdc, BG);
            MANAGE_BLACK_BRUSH.with(|c| c.get() as isize)
        }

        // Resize child controls when the window is resized
        WM_SIZE => {
            use winapi::shared::windef::{RECT, HWND as WNDHWND};
            use winapi::um::winuser::{GetClientRect, GetDlgItem, MoveWindow};

            let mut rc: RECT = std::mem::zeroed();
            if GetClientRect(hwnd, &mut rc) == 0 {
                return 0;
            }
            let cw = rc.right - rc.left;
            let ch = rc.bottom - rc.top;

            let margin = 10;
            let header_h = 20;
            let list_y = 32;
            let btn_h = 26;
            let btn_spacing = 8;
            let btn_w = 88;

            // Compute positions
            let btn_y = ch - btn_h - 10;
            let sep_y = btn_y - 18;
            let list_h = sep_y - list_y - 8;
            let list_w = cw - (margin * 2);

            // Move header (id 110)
            let hdr = GetDlgItem(hwnd, 110);
            if !hdr.is_null() {
                MoveWindow(hdr, margin, 8, list_w, header_h, 1);
            }

            // Move listbox
            MANAGE_LIST_HW.with(|c| {
                let list = c.get() as WNDHWND;
                if !list.is_null() {
                    MoveWindow(list, margin, list_y, list_w, list_h, 1);
                }
            });

            // Move separator (id 111)
            let sep = GetDlgItem(hwnd, 111);
            if !sep.is_null() {
                MoveWindow(sep, margin, sep_y, list_w, 18, 1);
            }

            // Position buttons centered horizontally
            let total = (btn_w * 4) + (btn_spacing * 3);
            let start_x = (cw - total) / 2;
            let btn_ids = [MGR_IDC_ADD, MGR_IDC_REMOVE, MGR_IDC_SAVE, MGR_IDC_CANCEL];
            for (i, &id) in btn_ids.iter().enumerate() {
                let x = start_x + (i as i32) * (btn_w + btn_spacing);
                let b = GetDlgItem(hwnd, id as i32);
                if !b.is_null() {
                    MoveWindow(b, x, btn_y, btn_w, btn_h, 1);
                }
            }

            0
        }

        WM_COMMAND => {
            match LOWORD(wp as u32) {
                MGR_IDC_ADD => {
                    if let Ok(Some(path)) =
                        native_dialog::FileDialogBuilder::default().open_single_file().show()
                    {
                        MANAGE_LIST_HW.with(|c| {
                            let list = c.get() as winapi::shared::windef::HWND;
                            let w = to_wide_nul(&path.to_string_lossy());
                            SendMessageW(list, LB_ADDSTRING, 0, w.as_ptr() as isize);
                        });
                    }
                    0
                }
                MGR_IDC_REMOVE => {
                    MANAGE_LIST_HW.with(|c| {
                        let list = c.get() as winapi::shared::windef::HWND;
                        let sel = SendMessageW(list, LB_GETCURSEL, 0, 0);
                        if sel >= 0 {
                            SendMessageW(list, LB_DELETESTRING, sel as usize, 0);
                        }
                    });
                    0
                }
                MGR_IDC_SAVE => {
                    let items = MANAGE_LIST_HW.with(|c| {
                        let list = c.get() as winapi::shared::windef::HWND;
                        let count = SendMessageW(list, LB_GETCOUNT, 0, 0);
                        let mut v: Vec<String> = Vec::new();
                        for i in 0..count {
                            let len = SendMessageW(list, LB_GETTEXTLEN, i as usize, 0);
                            if len > 0 {
                                let mut buf: Vec<u16> = vec![0u16; (len + 1) as usize];
                                SendMessageW(list, LB_GETTEXT, i as usize, buf.as_mut_ptr() as isize);
                                buf.truncate(len as usize);
                                v.push(String::from_utf16_lossy(&buf));
                            }
                        }
                        v
                    });
                    let _ = write_shortcuts(&items);
                    DestroyWindow(hwnd);
                    0
                }
                MGR_IDC_CANCEL => {
                    DestroyWindow(hwnd);
                    0
                }
                _ => DefWindowProcW(hwnd, msg, wp, lp),
            }
        }

        WM_DESTROY => {
            // Clean up GDI objects
            MANAGE_FONT.with(|c| {
                let f = c.get() as winapi::shared::windef::HFONT;
                if !f.is_null() { DeleteObject(f as _); c.set(0); }
            });
            MANAGE_BLACK_BRUSH.with(|c| {
                let b = c.get() as winapi::shared::windef::HBRUSH;
                if !b.is_null() { DeleteObject(b as _); c.set(0); }
            });
            MANAGE_OPEN.store(false, Ordering::SeqCst);
            PostQuitMessage(0);
            0
        }

        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

fn open_manage_window() {
    if MANAGE_OPEN.swap(true, Ordering::SeqCst) {
        return; // already open — don't spawn a second window
    }
    std::thread::spawn(|| unsafe {
        use winapi::um::libloaderapi::GetModuleHandleW;
        use winapi::um::wingdi::CreateSolidBrush;
        use winapi::um::winuser::*;

        let hmod = GetModuleHandleW(std::ptr::null());
        let class_name = to_wide_nul("FavTray_Manage");
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(manage_wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hmod,
            hIcon: std::ptr::null_mut(),
            hCursor: LoadCursorW(std::ptr::null_mut(), IDC_ARROW),
            hbrBackground: CreateSolidBrush(0x00_00_00_00),
            lpszMenuName: std::ptr::null(),
            lpszClassName: class_name.as_ptr(),
            hIconSm: std::ptr::null_mut(),
        };
        RegisterClassExW(&wc);

        let title = to_wide_nul("FavTray - Manage Shortcuts");
        let hwnd = CreateWindowExW(
            WS_EX_APPWINDOW,
            class_name.as_ptr(),
            title.as_ptr(),
            // Make the manage window resizable with maximize box
            WS_OVERLAPPEDWINDOW,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            420,
            335,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            hmod,
            std::ptr::null_mut(),
        );

        if hwnd.is_null() {
            MANAGE_OPEN.store(false, Ordering::SeqCst);
            return;
        }

        ShowWindow(hwnd, SW_SHOW);
        UpdateWindow(hwnd);

        let mut msg_loop: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg_loop, std::ptr::null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg_loop);
            DispatchMessageW(&msg_loop);
        }
    });
}

fn run_selfsign() -> Result<()> {
    // Run the helper PowerShell script to create a cert and sign the EXE
    let exe = env::current_exe()?;
    let exe_path = exe.to_string_lossy().into_owned();

    // call scripts/selfsign.ps1 with ExecutionPolicy bypass
    let script = "scripts\\selfsign.ps1";
    if !std::path::Path::new(script).exists() {
        println!("selfsign script not found: {}", script);
        return Ok(());
    }

    let status = Command::new("powershell")
        .args([
            "-NoProfile",
            "-ExecutionPolicy",
            "Bypass",
            "-File",
            script,
            "-ExePath",
            &exe_path,
        ])
        .status()?;

    if !status.success() {
        println!("Self-sign helper failed (exit {})", status);
        return Ok(());
    }

    // Sign the script itself using the created cert (subject CN=FavTray (dev))
    let sign_cmd = r#"$cert = Get-ChildItem Cert:\CurrentUser\My | Where-Object { $_.Subject -like 'CN=FavTray (dev)*' } | Select-Object -First 1; if ($cert) { Set-AuthenticodeSignature -FilePath 'scripts\selfsign.ps1' -Certificate $cert } else { Write-Error 'Cert not found' }"#;

    let status2 = Command::new("powershell")
        .args([
            "-NoProfile",
            "-ExecutionPolicy",
            "Bypass",
            "-Command",
            sign_cmd,
        ])
        .status()?;

    if status2.success() {
        println!("Signed scripts/selfsign.ps1");
    } else {
        println!("Failed to sign script (exit {})", status2);
    }

    Ok(())
}
