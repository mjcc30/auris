//! Easy desktop launch: single-instance probe, browser open, Windows shortcut.

use anyhow::{Context, Result};

/// Local URL reachable from the host machine (0.0.0.0 -> 127.0.0.1).
pub fn local_url(host: &str, port: u16) -> String {
    let h = match host {
        "" | "0.0.0.0" | "::" | "[::]" => "127.0.0.1",
        other => other,
    };
    format!("http://{h}:{port}/")
}

/// `true` if an Auris server already answers on 127.0.0.1:port.
pub fn already_running(port: u16) -> bool {
    crate::control::is_auris((std::net::Ipv4Addr::LOCALHOST, port).into())
}

/// (program, arguments) to open a URL in the default browser.
pub fn browser_cmd(url: &str) -> (String, Vec<String>) {
    if cfg!(target_os = "windows") {
        (
            "cmd".into(),
            vec!["/C".into(), "start".into(), "".into(), url.into()],
        )
    } else if cfg!(target_os = "macos") {
        ("open".into(), vec![url.into()])
    } else {
        ("xdg-open".into(), vec![url.into()])
    }
}

/// Opens the web UI in the default browser (non-blocking).
pub fn open_browser(url: &str) {
    let (prog, args) = browser_cmd(url);
    let _ = std::process::Command::new(prog).args(args).spawn();
}

/// Contents of the autostart .vbs: no window, and no page at each sign-in.
pub fn vbs_content(exe: &str) -> String {
    format!("CreateObject(\"Wscript.Shell\").Run \"\"\"{exe}\"\" start\", 0, False\r\n")
}

/// PowerShell script creating the Desktop shortcut (.lnk).
pub fn ps_lnk_script(exe: &str, lnk: &str) -> String {
    format!(
        "$s = New-Object -ComObject WScript.Shell; \
         $l = $s.CreateShortcut('{lnk}'); \
         $l.TargetPath = '{exe}'; \
         $l.Arguments = 'serve'; \
         $l.WorkingDirectory = '{work}'; \
         $l.Save()",
        work = std::path::Path::new(exe)
            .parent()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default()
    )
}

/// Installs a Desktop shortcut + a Windows startup launch.
/// On other OSes, prints the manual procedure.
pub fn install_shortcut() -> Result<()> {
    let exe = std::env::current_exe().context("chemin du binaire courant")?;
    let exe_s = exe.to_string_lossy().into_owned();
    if cfg!(target_os = "windows") {
        let appdata = std::env::var("APPDATA").context("variable APPDATA introuvable")?;
        let startup = std::path::Path::new(&appdata)
            .join("Microsoft/Windows/Start Menu/Programs/Startup/Auris.vbs");
        std::fs::write(&startup, vbs_content(&exe_s)).context("ecriture du .vbs de demarrage")?;
        let lnk = std::env::var("USERPROFILE")
            .map(|p| format!("{p}/Desktop/Auris.lnk"))
            .unwrap_or_else(|_| "Auris.lnk".to_string());
        let ps = ps_lnk_script(&exe_s, &lnk);
        let status = std::process::Command::new("powershell")
            .args(["-NoProfile", "-Command", &ps])
            .status()
            .context("lancement de PowerShell")?;
        if status.success() {
            println!("Raccourci Bureau cree: {lnk}");
        } else {
            println!("Raccourci Bureau non cree (PowerShell a echoue) — script:\n{ps}");
        }
        println!(
            "Lancement au demarrage de Windows installe: {}",
            startup.display()
        );
        println!("Double-cliquez sur le raccourci Bureau : le navigateur s'ouvre automatiquement.");
    } else {
        println!("Raccourci automatique non supporte sur cet OS. Procedure manuelle:");
        println!("  - lancez `{exe_s} serve` (le navigateur s'ouvre tout seul),");
        println!(
            "  - creez un raccourci vers ce binaire dans votre session (systemd, .desktop, etc.)."
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    #[test]
    fn local_url_remplace_wildcard_par_loopback() {
        assert_eq!(local_url("0.0.0.0", 3000), "http://127.0.0.1:3000/");
        assert_eq!(local_url("::", 8080), "http://127.0.0.1:8080/");
        assert_eq!(local_url("192.168.1.10", 3000), "http://192.168.1.10:3000/");
    }

    /// Port of a server on 127.0.0.1 whose reply depends on the request head.
    fn server(reply: impl Fn(&str) -> &'static str + Send + 'static) -> u16 {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for mut s in listener.incoming().flatten() {
                let mut buf = [0u8; 2048];
                let n = s.read(&mut buf).unwrap_or(0);
                let reply = reply(&String::from_utf8_lossy(&buf[..n]));
                let _ = write!(s, "HTTP/1.0 {reply}");
            }
        });
        port
    }

    #[test]
    fn already_running_detecte_auris_ou_pas() {
        let auris = server(|_| "200 OK\r\n\r\n{\"name\":\"Auris\"}");
        assert!(already_running(auris));
        // closed port
        assert!(!already_running(1));
    }

    #[test]
    fn an_auris_that_wants_a_token_is_already_running_931() {
        // the replies of auris-web/src/auth.rs
        let auris = server(|head| {
            // nothing secret goes to what may be another program
            assert!(!head.contains("Authorization"), "{head}");
            if head.starts_with("GET /api/auth/status") {
                "200 OK\r\n\r\n{\"required\":true,\"authenticated\":false}"
            } else {
                "401 Unauthorized\r\n\r\n{\"error\":\"auth required\"}"
            }
        });
        assert!(already_running(auris));
    }

    #[test]
    fn another_program_on_the_port_is_not_auris_931() {
        for reply in [
            // wants a login on every route, even with the words of Auris
            "401 Unauthorized\r\n\r\n{\"error\":\"auth required\"}",
            "401 Unauthorized\r\nWWW-Authenticate: Basic realm=\"Auris\"\r\n\r\n",
            "200 OK\r\n\r\n{\"name\":\"autre\"}",
            // a page that only mentions Auris
            "200 OK\r\n\r\n<title>Auris</title>",
        ] {
            assert!(!already_running(server(move |_| reply)), "{reply}");
        }
    }

    #[test]
    fn browser_cmd_contient_l_url() {
        let (prog, args) = browser_cmd("http://127.0.0.1:3000/");
        assert!(!prog.is_empty());
        assert!(args.contains(&"http://127.0.0.1:3000/".to_string()));
    }

    #[test]
    fn vbs_et_lnk_contiennent_le_chemin_exe() {
        let vbs = vbs_content("C:\\apps\\auris.exe");
        assert!(vbs.contains("C:\\apps\\auris.exe"));
        assert!(vbs.contains("start\", 0,"));
        let ps = ps_lnk_script("C:\\apps\\auris.exe", "C:\\Users\\x\\Desktop\\Auris.lnk");
        assert!(ps.contains("TargetPath = 'C:\\apps\\auris.exe'"));
        assert!(ps.contains("Auris.lnk"));
        assert!(ps.contains("serve"));
    }
}
