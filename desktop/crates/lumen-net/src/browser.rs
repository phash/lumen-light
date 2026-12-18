//! System-Browser fuer die Anmeldung (RFC 8252: kein eingebetteter Browser).

use std::io;

/// Oeffnet die Anmeldeseite. Tests ersetzen das durch einen Browser-Ersatz, der dem Redirect folgt.
pub trait BrowserOpener: Send {
    fn open(&self, url: &str) -> io::Result<()>;
}

/// Standard-Browser des Systems: Linux `xdg-open`, Windows `ShellExecuteW`.
#[derive(Clone, Copy, Debug, Default)]
pub struct SystemBrowser;

/// Nur `http(s)://` ohne Leer- und Steuerzeichen, damit nie eine Datei oder ein Programm startet.
fn check_url(url: &str) -> io::Result<()> {
    let lower = url.get(..8).unwrap_or(url).to_ascii_lowercase();
    let ok = (lower.starts_with("https://") || lower.starts_with("http://"))
        && !url.chars().any(|c| c.is_whitespace() || c.is_control());
    if ok {
        Ok(())
    } else {
        Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "keine http(s)-Adresse",
        ))
    }
}

impl BrowserOpener for SystemBrowser {
    #[cfg(not(windows))]
    fn open(&self, url: &str) -> io::Result<()> {
        use std::process::{Command, Stdio};
        check_url(url)?;
        // Argument direkt, keine Shell.
        let mut kind = Command::new("xdg-open")
            .arg(url)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        // Kurzlaeufer gegen Zombie-Prozesse; xdg-open endet nach dem Start des Browsers.
        std::thread::Builder::new()
            .name("lumen-net-browser".into())
            .spawn(move || {
                let _ = kind.wait();
            })?;
        Ok(())
    }

    #[cfg(windows)]
    fn open(&self, url: &str) -> io::Result<()> {
        use windows_sys::Win32::UI::Shell::ShellExecuteW;
        use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
        check_url(url)?;
        let wide = |s: &str| {
            s.encode_utf16()
                .chain(std::iter::once(0))
                .collect::<Vec<u16>>()
        };
        let verb = wide("open");
        let ziel = wide(url);
        let r = unsafe {
            ShellExecuteW(
                std::ptr::null_mut(),
                verb.as_ptr(),
                ziel.as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                SW_SHOWNORMAL,
            )
        };
        // Rueckgabe > 32 = Erfolg (Win32-Vertrag).
        if r as isize > 32 {
            Ok(())
        } else {
            Err(io::Error::other("ShellExecuteW fehlgeschlagen"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::check_url;

    #[test]
    fn nur_http_adressen() {
        assert!(check_url("https://example.org/auth?x=1").is_ok());
        assert!(check_url("http://127.0.0.1:8000/auth").is_ok());
        assert!(check_url("HTTPS://example.org").is_ok());
        for schlecht in [
            "file:///etc/passwd",
            "/usr/bin/xterm",
            "--help",
            "https://exa mple.org",
            "https://x\n",
            "javascript:alert(1)",
        ] {
            assert!(check_url(schlecht).is_err(), "{schlecht}");
        }
    }
}
