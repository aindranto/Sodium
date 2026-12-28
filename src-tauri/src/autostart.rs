//! Auto startup tray (Windows): HKCU Run, no admin, no plugin.
//! Status is read from Windows each time, including the Task
//! Manager StartupApproved state, so the switch never lies.
//! Reads ask for KEY_READ only and writes for KEY_SET_VALUE
//! only: asking for both made status fail on ACLs that grant
//! one right but not the other, and the old code swallowed
//! that failure as "no entry", so a written Run value could
//! still read back disabled and the UI reverted a change
//! that had partly landed.

pub const TRAY_ARG: &str = "--tray";

pub fn start_in_tray(args: &[String]) -> bool {
    args.iter().any(|a| a == TRAY_ARG)
}

pub fn command_for(exe: &std::path::Path) -> String {
    command_for_mode(exe, true)
}

pub fn command_for_mode(exe: &std::path::Path, tray: bool) -> String {
    if tray {
        format!("\"{}\" {}", exe.display(), TRAY_ARG)
    } else {
        format!("\"{}\"", exe.display())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
pub struct Status {
    pub enabled: bool,
    pub tray: bool,
}

pub fn tray_from_command(command: &str) -> bool {
    command.split_whitespace().any(|part| part.trim_matches('"') == TRAY_ARG)
}

/// StartupApproved first byte: 2 = enabled, 3 = disabled by the
/// user in Task Manager / Windows Settings. Missing = enabled.
pub fn approved_enabled(bytes: Option<&[u8]>) -> bool {
    !matches!(bytes, Some([3, ..]))
}

/// A Run command only counts when it names a program: a quoted
/// path or a first token ending in .exe. Anything else is a
/// broken entry, reported as unreadable instead of "off".
pub fn command_looks_valid(command: &str) -> bool {
    let c = command.trim().trim_matches('\0').trim();
    if c.is_empty() {
        return false;
    }
    let first = if let Some(rest) = c.strip_prefix('"') {
        match rest.find('"') {
            Some(end) => &rest[..end],
            None => return false,
        }
    } else {
        c.split_whitespace().next().unwrap_or("")
    };
    first.to_ascii_lowercase().ends_with(".exe")
}

/// Pure readback check for the four switch combinations.
/// `command` is the raw Run value after the write (None when
/// the value is gone), `approved` the StartupApproved bytes.
pub fn verify_set(
    enabled: bool,
    tray: bool,
    command: Option<&str>,
    expected: Option<&str>,
    approved: Option<&[u8]>,
) -> Result<Status, String> {
    if !enabled {
        if command.is_some() {
            return Err("autostart readback mismatch: Run entry still present".into());
        }
        return Ok(Status { enabled: false, tray: false });
    }
    let Some(cmd) = command else {
        return Err("autostart readback mismatch: Run entry missing".into());
    };
    if let Some(want) = expected {
        if cmd.trim().trim_matches('\0').trim() != want {
            return Err("autostart readback mismatch: Run command differs".into());
        }
    }
    if !approved_enabled(approved) {
        return Err("autostart readback mismatch: Windows still disables it".into());
    }
    if tray_from_command(cmd) != tray {
        return Err("autostart readback mismatch: tray mode differs".into());
    }
    Ok(Status { enabled: true, tray })
}

#[cfg(target_os = "windows")]
mod win {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::ERROR_SUCCESS;
    use windows::Win32::System::Registry::{
        RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW,
        RegSetValueExW, HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE,
        REG_OPTION_NON_VOLATILE, REG_SAM_FLAGS, REG_SZ,
    };

    const RUN_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
    const APPROVED_KEY: &str =
        "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved\\Run";
    // Win32 codes that simply mean "not there".
    const NOT_FOUND: [u32; 2] = [2, 3]; // ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND
    const MORE_DATA: u32 = 234; // ERROR_MORE_DATA

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    struct Key(HKEY);
    impl Drop for Key {
        fn drop(&mut self) {
            unsafe {
                let _ = RegCloseKey(self.0);
            }
        }
    }

    /// Open with exactly the rights the caller needs. A missing
    /// key is Ok(None); any other failure is an error carrying
    /// the stage and Win32 code, never silently "absent".
    fn open(path: &str, access: REG_SAM_FLAGS, create: bool, stage: &str) -> Result<Option<Key>, String> {
        let w = wide(path);
        let mut key = HKEY::default();
        let rc = unsafe {
            if create {
                RegCreateKeyExW(
                    HKEY_CURRENT_USER,
                    PCWSTR(w.as_ptr()),
                    None,
                    None,
                    REG_OPTION_NON_VOLATILE,
                    access,
                    None,
                    &mut key,
                    None,
                )
            } else {
                RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(w.as_ptr()), None, access, &mut key)
            }
        };
        if rc == ERROR_SUCCESS {
            Ok(Some(Key(key)))
        } else if !create && NOT_FOUND.contains(&rc.0) {
            Ok(None)
        } else {
            Err(format!("{stage} failed (Win32 {})", rc.0))
        }
    }

    fn query(key: &Key, name: &str, stage: &str) -> Result<Option<Vec<u8>>, String> {
        let w = wide(name);
        for _ in 0..3 {
            let mut len: u32 = 0;
            let rc = unsafe {
                RegQueryValueExW(key.0, PCWSTR(w.as_ptr()), None, None, None, Some(&mut len))
            };
            if NOT_FOUND.contains(&rc.0) {
                return Ok(None);
            }
            if rc != ERROR_SUCCESS {
                return Err(format!("{stage} failed (Win32 {})", rc.0));
            }
            if len == 0 {
                return Ok(Some(Vec::new()));
            }
            let mut buf = vec![0u8; len as usize];
            let rc = unsafe {
                RegQueryValueExW(
                    key.0,
                    PCWSTR(w.as_ptr()),
                    None,
                    None,
                    Some(buf.as_mut_ptr()),
                    Some(&mut len),
                )
            };
            if rc == ERROR_SUCCESS {
                buf.truncate(len as usize);
                return Ok(Some(buf));
            }
            if rc.0 != MORE_DATA {
                return Err(format!("{stage} failed (Win32 {})", rc.0));
            }
        }
        Err(format!("{stage} failed (Win32 {MORE_DATA})"))
    }

    fn set_sz(key: &Key, name: &str, value: &str, stage: &str) -> Result<(), String> {
        let wn = wide(name);
        let wv = wide(value);
        let bytes =
            unsafe { std::slice::from_raw_parts(wv.as_ptr() as *const u8, wv.len() * 2) };
        let rc = unsafe { RegSetValueExW(key.0, PCWSTR(wn.as_ptr()), None, REG_SZ, Some(bytes)) };
        if rc == ERROR_SUCCESS {
            Ok(())
        } else {
            Err(format!("{stage} failed (Win32 {})", rc.0))
        }
    }

    /// Checked delete: already gone is fine, anything else is
    /// reported so a half-applied change cannot look complete.
    fn delete(key: &Key, name: &str, stage: &str) -> Result<(), String> {
        let w = wide(name);
        let rc = unsafe { RegDeleteValueW(key.0, PCWSTR(w.as_ptr())) };
        if rc == ERROR_SUCCESS || NOT_FOUND.contains(&rc.0) {
            Ok(())
        } else {
            Err(format!("{stage} failed (Win32 {})", rc.0))
        }
    }

    fn decode_command(bytes: &[u8]) -> String {
        let units: Vec<u16> = bytes
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        String::from_utf16_lossy(&units)
            .trim_matches('\0')
            .trim()
            .to_string()
    }

    /// Raw Run command, None when the entry is absent. Read
    /// failures are errors, not "off".
    fn read_command(identifier: &str) -> Result<Option<String>, String> {
        let Some(run) = open(RUN_KEY, KEY_READ, false, "registry open Run")? else {
            return Ok(None);
        };
        match query(&run, identifier, "registry read Run")? {
            Some(bytes) => Ok(Some(decode_command(&bytes))),
            None => Ok(None),
        }
    }

    fn read_approved(identifier: &str) -> Result<Option<Vec<u8>>, String> {
        let Some(key) = open(APPROVED_KEY, KEY_READ, false, "registry open StartupApproved")?
        else {
            return Ok(None);
        };
        query(&key, identifier, "registry read StartupApproved")
    }

    pub fn status(identifier: &str) -> Result<super::Status, String> {
        let Some(command) = read_command(identifier)? else {
            return Ok(super::Status { enabled: false, tray: false });
        };
        if !super::command_looks_valid(&command) {
            return Err("autostart Run entry is not a program path".into());
        }
        let approved = read_approved(identifier)?;
        Ok(super::Status {
            enabled: super::approved_enabled(approved.as_deref()),
            tray: super::tray_from_command(&command),
        })
    }

    /// Restore the Run entry captured before a failed enable,
    /// so a partial write never leaves a mode nobody chose.
    fn rollback_run(identifier: &str, previous: Option<&str>) -> Result<(), String> {
        match previous {
            Some(command) => {
                let run = open(RUN_KEY, KEY_SET_VALUE, true, "registry open Run")?
                    .ok_or("registry open Run failed")?;
                set_sz(&run, identifier, command, "registry restore Run")
            }
            None => match open(RUN_KEY, KEY_SET_VALUE, false, "registry open Run")? {
                Some(run) => delete(&run, identifier, "registry delete Run"),
                None => Ok(()),
            },
        }
    }

    pub fn set(identifier: &str, enabled: bool, tray: bool) -> Result<super::Status, String> {
        if enabled {
            let exe = std::env::current_exe()
                .map_err(|_| "current program path unavailable".to_string())?;
            let expected = super::command_for_mode(&exe, tray);
            let previous = read_command(identifier).ok().flatten();
            let run = open(RUN_KEY, KEY_SET_VALUE, true, "registry open Run")?
                .ok_or("registry open Run failed")?;
            set_sz(&run, identifier, &expected, "registry write Run")?;
            drop(run);
            // Clear a Task Manager disable. Missing key or value
            // already means enabled; a refused delete is real,
            // because byte 3 would keep the entry disabled.
            let approved = open(
                APPROVED_KEY,
                KEY_SET_VALUE,
                false,
                "registry open StartupApproved",
            )
            .and_then(|key| match key {
                Some(key) => delete(&key, identifier, "registry delete StartupApproved"),
                None => Ok(()),
            });
            if let Err(e) = approved {
                return Err(match rollback_run(identifier, previous.as_deref()) {
                    Ok(()) => e,
                    Err(rb) => format!("{e}; rollback also failed: {rb}"),
                });
            }
            let command = read_command(identifier)?;
            let approved = read_approved(identifier)?;
            match super::verify_set(true, tray, command.as_deref(), Some(&expected), approved.as_deref()) {
                Ok(st) => Ok(st),
                Err(e) => Err(match rollback_run(identifier, previous.as_deref()) {
                    Ok(()) => e,
                    Err(rb) => format!("{e}; rollback also failed: {rb}"),
                }),
            }
        } else {
            // Run first: once it is gone startup is off even if
            // the StartupApproved cleanup is refused, and that
            // refusal is still reported to the caller.
            if let Some(run) = open(RUN_KEY, KEY_SET_VALUE, false, "registry open Run")? {
                delete(&run, identifier, "registry delete Run")?;
            }
            let mut cleanup_err: Option<String> = None;
            match open(APPROVED_KEY, KEY_SET_VALUE, false, "registry open StartupApproved") {
                Ok(Some(key)) => {
                    if let Err(e) = delete(&key, identifier, "registry delete StartupApproved") {
                        cleanup_err = Some(e);
                    }
                }
                Ok(None) => {}
                Err(e) => cleanup_err = Some(e),
            }
            let command = read_command(identifier)?;
            let st = super::verify_set(false, false, command.as_deref(), None, None)?;
            match cleanup_err {
                Some(e) => Err(e),
                None => Ok(st),
            }
        }
    }

    /// After an update moved the exe, refresh the Run path. Only
    /// when the entry exists and Windows has not disabled it.
    pub fn refresh_path(identifier: &str) {
        if let Ok(current) = status(identifier) {
            if current.enabled {
                let _ = set(identifier, true, current.tray);
            }
        }
    }
}

#[cfg(target_os = "windows")]
pub fn status(identifier: &str) -> Result<Status, String> {
    win::status(identifier)
}
#[cfg(not(target_os = "windows"))]
pub fn status(_identifier: &str) -> Result<Status, String> {
    Err("auto startup is Windows only".into())
}
#[cfg(target_os = "windows")]
pub fn set(identifier: &str, enabled: bool, tray: bool) -> Result<Status, String> {
    win::set(identifier, enabled, tray)
}
#[cfg(not(target_os = "windows"))]
pub fn set(_identifier: &str, _enabled: bool, _tray: bool) -> Result<Status, String> {
    Err("auto startup is Windows only".into())
}
#[cfg(target_os = "windows")]
pub fn refresh_path(identifier: &str) {
    win::refresh_path(identifier)
}
#[cfg(not(target_os = "windows"))]
pub fn refresh_path(_identifier: &str) {}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tray_arg_and_command() {
        assert!(start_in_tray(&["sodium.exe".into(), "--tray".into()]));
        assert!(!start_in_tray(&["sodium.exe".into()]));
        assert_eq!(
            command_for(std::path::Path::new("C:\\Program Files\\Sodium Dev\\sodium.exe")),
            "\"C:\\Program Files\\Sodium Dev\\sodium.exe\" --tray"
        );
        assert_eq!(
            command_for_mode(std::path::Path::new("C:\\Sodium\\sodium.exe"), false),
            "\"C:\\Sodium\\sodium.exe\""
        );
        assert!(tray_from_command("\"C:\\Sodium\\sodium.exe\" --tray"));
        assert!(!tray_from_command("\"C:\\Sodium\\sodium.exe\""));
    }
    #[test]
    fn approved_states() {
        assert!(approved_enabled(None));
        assert!(approved_enabled(Some(&[2, 0, 0])));
        assert!(!approved_enabled(Some(&[3, 0, 0])));
    }
    #[test]
    fn command_validity() {
        assert!(command_looks_valid("\"C:\\Sodium Dev\\sodium.exe\" --tray"));
        assert!(command_looks_valid("C:\\Sodium\\sodium.exe"));
        assert!(!command_looks_valid(""));
        assert!(!command_looks_valid("   "));
        assert!(!command_looks_valid("not-a-program"));
        assert!(!command_looks_valid("\"C:\\Sodium\\sodium.exe"));
    }
    #[test]
    fn four_combinations_readback() {
        let window = "\"C:\\Sodium\\sodium.exe\"";
        let tray = "\"C:\\Sodium\\sodium.exe\" --tray";
        // on + window, on + tray, off (tray choice irrelevant)
        assert_eq!(
            verify_set(true, false, Some(window), Some(window), None).unwrap(),
            Status { enabled: true, tray: false }
        );
        assert_eq!(
            verify_set(true, true, Some(tray), Some(tray), Some(&[2, 0])).unwrap(),
            Status { enabled: true, tray: true }
        );
        assert_eq!(
            verify_set(false, false, None, None, Some(&[3, 0])).unwrap(),
            Status { enabled: false, tray: false }
        );
        assert_eq!(
            verify_set(false, true, None, None, None).unwrap(),
            Status { enabled: false, tray: false }
        );
        // The reported bug shape: Run written, StartupApproved
        // byte 3 left behind, so Windows keeps it disabled.
        assert!(verify_set(true, true, Some(tray), Some(tray), Some(&[3, 0])).is_err());
        assert!(verify_set(true, false, Some(tray), Some(window), None).is_err());
        assert!(verify_set(true, true, None, Some(tray), None).is_err());
        assert!(verify_set(false, false, Some(window), None, None).is_err());
    }
}
