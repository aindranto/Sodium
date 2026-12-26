//! Auto startup tray (Windows): HKCU Run, no admin, no plugin.
//! Status is read from Windows each time, including the Task
//! Manager StartupApproved state, so the switch never lies.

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

#[cfg(target_os = "windows")]
mod win {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::ERROR_SUCCESS;
    use windows::Win32::System::Registry::{
        RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW,
        RegSetValueExW, HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE,
        REG_SZ,
    };

    const RUN_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
    const APPROVED_KEY: &str =
        "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved\\Run";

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

    fn open(path: &str, create: bool) -> Result<Option<Key>, String> {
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
                    KEY_READ | KEY_SET_VALUE,
                    None,
                    &mut key,
                    None,
                )
            } else {
                RegOpenKeyExW(
                    HKEY_CURRENT_USER,
                    PCWSTR(w.as_ptr()),
                    None,
                    KEY_READ | KEY_SET_VALUE,
                    &mut key,
                )
            }
        };
        if rc == ERROR_SUCCESS {
            Ok(Some(Key(key)))
        } else if !create {
            Ok(None)
        } else {
            Err(format!("registry open failed: {}", rc.0))
        }
    }

    fn query(key: &Key, name: &str) -> Option<Vec<u8>> {
        let w = wide(name);
        let mut len: u32 = 0;
        let rc = unsafe {
            RegQueryValueExW(key.0, PCWSTR(w.as_ptr()), None, None, None, Some(&mut len))
        };
        if rc != ERROR_SUCCESS || len == 0 {
            return None;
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
            Some(buf)
        } else {
            None
        }
    }

    fn set_sz(key: &Key, name: &str, value: &str) -> Result<(), String> {
        let wn = wide(name);
        let wv = wide(value);
        let bytes =
            unsafe { std::slice::from_raw_parts(wv.as_ptr() as *const u8, wv.len() * 2) };
        let rc = unsafe { RegSetValueExW(key.0, PCWSTR(wn.as_ptr()), None, REG_SZ, Some(bytes)) };
        if rc == ERROR_SUCCESS {
            Ok(())
        } else {
            Err(format!("registry write failed: {}", rc.0))
        }
    }

    fn delete(key: &Key, name: &str) {
        let w = wide(name);
        unsafe {
            let _ = RegDeleteValueW(key.0, PCWSTR(w.as_ptr()));
        }
    }

    pub fn status(identifier: &str) -> Result<super::Status, String> {
        let Some(run) = open(RUN_KEY, false)? else {
            return Ok(super::Status { enabled: false, tray: false });
        };
        let Some(bytes) = query(&run, identifier) else {
            return Ok(super::Status { enabled: false, tray: false });
        };
        let approved = open(APPROVED_KEY, false)?.and_then(|k| query(&k, identifier));
        let units: Vec<u16> = bytes.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        let command = String::from_utf16_lossy(&units);
        Ok(super::Status {
            enabled: super::approved_enabled(approved.as_deref()),
            tray: super::tray_from_command(&command),
        })
    }

    pub fn set(identifier: &str, enabled: bool, tray: bool) -> Result<super::Status, String> {
        if enabled {
            let exe = std::env::current_exe().map_err(|e| e.to_string())?;
            let run = open(RUN_KEY, true)?.ok_or("registry unavailable")?;
            set_sz(&run, identifier, &super::command_for_mode(&exe, tray))?;
            if let Some(k) = open(APPROVED_KEY, false)? {
                delete(&k, identifier);
            }
        } else {
            if let Some(run) = open(RUN_KEY, false)? {
                delete(&run, identifier);
            }
            if let Some(k) = open(APPROVED_KEY, false)? {
                delete(&k, identifier);
            }
        }
        status(identifier)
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
}
