//! Startup Windows (tahap 6): nilai Run per pengguna di
//! HKCU\Software\Microsoft\Windows\CurrentVersion\Run.
//! Nama nilai adalah identifier aplikasi. Isinya path exe
//! saat ini dalam tanda kutip, ditambah argumen --tray bila
//! mulai diam di tray dipilih. Sesudah tulis atau hapus,
//! keadaan dibaca ulang dan itulah yang dilaporkan, jadi
//! UI tidak pernah menampilkan tebakan.
//!
//! Modul Dev aslinya tidak ikut snapshot referensi; ini
//! rekonstruksi dari call site Dev (status/set dengan
//! identifier, argumen --tray).

use serde::Serialize;

#[derive(Clone, Copy, Serialize)]
pub struct Status {
    pub enabled: bool,
    pub tray: bool,
}

/// True bila proses dimulai dengan argumen --tray.
pub fn start_in_tray(args: &[String]) -> bool {
    args.iter().any(|a| a == "--tray")
}

#[cfg(target_os = "windows")]
mod imp {
    use super::Status;
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::ERROR_SUCCESS;
    use windows::Win32::System::Registry::{
        RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW,
        RegSetValueExW, HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE,
        REG_SZ,
    };

    const RUN_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn open_run(create: bool) -> Result<HKEY, String> {
        let sub = wide(RUN_KEY);
        let mut key = HKEY::default();
        let status = unsafe {
            if create {
                RegCreateKeyExW(
                    HKEY_CURRENT_USER,
                    PCWSTR(sub.as_ptr()),
                    None,
                    PCWSTR::null(),
                    REG_OPTION_NON_VOLATILE,
                    KEY_READ | KEY_SET_VALUE,
                    None,
                    &mut key,
                    None,
                )
            } else {
                RegOpenKeyExW(
                    HKEY_CURRENT_USER,
                    PCWSTR(sub.as_ptr()),
                    None,
                    KEY_READ | KEY_SET_VALUE,
                    &mut key,
                )
            }
        };
        if status != ERROR_SUCCESS {
            return Err(format!("registry open failed ({})", status.0));
        }
        Ok(key)
    }

    fn read_value(key: HKEY, name: &str) -> Result<Option<String>, String> {
        let name_w = wide(name);
        let mut kind = REG_SZ;
        let mut len: u32 = 0;
        let status = unsafe {
            RegQueryValueExW(
                key,
                PCWSTR(name_w.as_ptr()),
                None,
                Some(&mut kind),
                None,
                Some(&mut len),
            )
        };
        if status.0 == 2 {
            // ERROR_FILE_NOT_FOUND: nilai belum ada.
            return Ok(None);
        }
        if status != ERROR_SUCCESS {
            return Err(format!("registry read failed ({})", status.0));
        }
        if len == 0 {
            return Ok(Some(String::new()));
        }
        let mut buf = vec![0u8; len as usize];
        let status = unsafe {
            RegQueryValueExW(
                key,
                PCWSTR(name_w.as_ptr()),
                None,
                Some(&mut kind),
                Some(buf.as_mut_ptr()),
                Some(&mut len),
            )
        };
        if status != ERROR_SUCCESS {
            return Err(format!("registry read failed ({})", status.0));
        }
        let units: Vec<u16> = buf[..len as usize]
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .take_while(|u| *u != 0)
            .collect();
        Ok(Some(String::from_utf16_lossy(&units)))
    }

    fn exe_command(tray: bool) -> Result<String, String> {
        let exe = std::env::current_exe().map_err(|e| format!("current exe: {e}"))?;
        let mut cmd = format!("\"{}\"", exe.display());
        if tray {
            cmd.push_str(" --tray");
        }
        Ok(cmd)
    }

    pub fn status(identifier: &str) -> Result<Status, String> {
        let key = open_run(false)?;
        let value = read_value(key, identifier);
        unsafe {
            let _ = RegCloseKey(key);
        }
        let value = value?;
        Ok(match value {
            Some(cmd) if !cmd.trim().is_empty() => Status {
                enabled: true,
                tray: cmd.split_whitespace().any(|a| a == "--tray"),
            },
            _ => Status {
                enabled: false,
                tray: false,
            },
        })
    }

    pub fn set(identifier: &str, enabled: bool, tray: bool) -> Result<Status, String> {
        let key = open_run(true)?;
        let name_w = wide(identifier);
        let result = if enabled {
            let cmd = exe_command(tray)?;
            let bytes: Vec<u8> = cmd
                .encode_utf16()
                .chain(std::iter::once(0))
                .flat_map(|u| u.to_le_bytes())
                .collect();
            let status = unsafe {
                RegSetValueExW(key, PCWSTR(name_w.as_ptr()), None, REG_SZ, Some(&bytes))
            };
            if status != ERROR_SUCCESS {
                Err(format!("registry write failed ({})", status.0))
            } else {
                Ok(())
            }
        } else {
            let status = unsafe { RegDeleteValueW(key, PCWSTR(name_w.as_ptr())) };
            if status == ERROR_SUCCESS || status.0 == 2 {
                Ok(())
            } else {
                Err(format!("registry delete failed ({})", status.0))
            }
        };
        unsafe {
            let _ = RegCloseKey(key);
        }
        result?;
        // Baca ulang: yang dilaporkan adalah keadaan sebenarnya.
        status(identifier)
    }

    /// Perbaiki path exe lama (mis. sesudah pindah folder)
    /// tanpa mengubah pilihan tray pengguna.
    pub fn refresh_path(identifier: &str) {
        if let Ok(st) = status(identifier) {
            if st.enabled {
                let _ = set(identifier, true, st.tray);
            }
        }
    }

}

#[cfg(not(target_os = "windows"))]
mod imp {
    use super::Status;

    pub fn status(_identifier: &str) -> Result<Status, String> {
        Err("autostart status unavailable on this platform".to_string())
    }

    pub fn set(_identifier: &str, _enabled: bool, _tray: bool) -> Result<Status, String> {
        Err("autostart unavailable on this platform".to_string())
    }

    pub fn refresh_path(_identifier: &str) {}
}

pub fn status(identifier: &str) -> Result<Status, String> {
    imp::status(identifier)
}

pub fn set(identifier: &str, enabled: bool, tray: bool) -> Result<Status, String> {
    imp::set(identifier, enabled, tray)
}

pub fn refresh_path(identifier: &str) {
    imp::refresh_path(identifier)
}
